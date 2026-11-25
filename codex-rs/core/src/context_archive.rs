//! Model-input projection for locally archived conversation spans.
//! The durable conversation and client transcript remain unchanged.

use crate::session::session::Session;
use crate::session::turn_context::TurnContext;
use codex_features::Feature;
use codex_protocol::models::{
    ContentItem, FunctionCallOutputBody, FunctionCallOutputContentItem, LocalShellStatus,
    ResponseItem,
};
use codex_thread_context_archive::{ArchiveRecord, ArchiveStore, ProjectionSavings, project_text};
use codex_utils_output_truncation::approx_token_count;
use std::io;

/// Avoid persistence in ephemeral or non-local thread stores.
pub(crate) fn enabled(session: &Session, turn: &TurnContext) -> bool {
    turn.config.features.enabled(Feature::ThreadContextArchive)
        && !turn.config.ephemeral
        && session
            .services
            .thread_store
            .as_any()
            .is::<codex_thread_store::LocalThreadStore>()
}

pub(crate) fn store(session: &Session, turn: &TurnContext) -> io::Result<ArchiveStore> {
    ArchiveStore::new(
        turn.config.codex_home.as_path(),
        &session.thread_id.to_string(),
    )
}

pub(crate) async fn project_for_session(
    session: &Session,
    turn: &TurnContext,
    items: &mut [ResponseItem],
) -> io::Result<ProjectionSavings> {
    if !enabled(session, turn) {
        return Ok(ProjectionSavings::default());
    }
    let store = store(session, turn)?;
    let records = tokio::task::spawn_blocking(move || store.list())
        .await
        .map_err(io::Error::other)??;
    project_with_transient_reads(items, &records, &turn.sub_id)
}

/// Rehydrate a memory only for the turn that requested it. Later provider
/// requests retain a pointer, while the durable transcript keeps the full tool
/// result for the user and for auditability.
pub(crate) fn project_with_transient_reads(
    items: &mut [ResponseItem],
    records: &[ArchiveRecord],
    current_turn_id: &str,
) -> io::Result<ProjectionSavings> {
    let mut result = project(items, records)?;
    use std::collections::HashMap;
    let reads: HashMap<String, String> = items
        .iter()
        .filter_map(|item| {
            let ResponseItem::FunctionCall {
                call_id,
                name,
                arguments,
                ..
            } = item
            else {
                return None;
            };
            if name != "thread_memory" {
                return None;
            }
            let arguments: serde_json::Value = serde_json::from_str(arguments).ok()?;
            if arguments.get("action").and_then(serde_json::Value::as_str) != Some("read") {
                return None;
            }
            Some((
                call_id.as_str().to_string(),
                arguments.get("handle")?.as_str()?.to_string(),
            ))
        })
        .collect();

    for item in items.iter_mut() {
        let is_current_turn = item.turn_id() == Some(current_turn_id);
        let ResponseItem::FunctionCallOutput {
            call_id: Some(call_id),
            output,
            ..
        } = item
        else {
            continue;
        };
        if is_current_turn {
            continue;
        }
        let Some(handle) = reads.get(call_id.as_str()) else {
            continue;
        };
        let replacement = format!(
            "Archived memory {handle} was read in an earlier turn; its full result was removed from model context. Re-read that handle only if its omitted details are needed now."
        );
        match &mut output.body {
            FunctionCallOutputBody::Text(text) => {
                if approx_token_count(text) <= approx_token_count(&replacement) {
                    continue;
                }
                result.spans = result.spans.saturating_add(1);
                result.original_tokens = result
                    .original_tokens
                    .saturating_add(approx_token_count(text));
                result.placeholder_tokens = result
                    .placeholder_tokens
                    .saturating_add(approx_token_count(&replacement));
                *text = replacement;
            }
            FunctionCallOutputBody::ContentItems(parts) => {
                for part in parts.iter_mut() {
                    if let FunctionCallOutputContentItem::InputText { text } = part {
                        if approx_token_count(text) <= approx_token_count(&replacement) {
                            continue;
                        }
                        result.spans = result.spans.saturating_add(1);
                        result.original_tokens = result
                            .original_tokens
                            .saturating_add(approx_token_count(text));
                        result.placeholder_tokens = result
                            .placeholder_tokens
                            .saturating_add(approx_token_count(&replacement));
                        *text = replacement.clone();
                    }
                }
            }
        }
    }
    Ok(result)
}

/// Compute eligibility in linear time. Tool outputs are eligible only when
/// their sole matching call occurs earlier and is complete.
pub(crate) fn eligibility(items: &[ResponseItem]) -> Vec<bool> {
    use std::collections::HashMap;
    let mut calls: HashMap<(u8, &str), (usize, usize, bool, bool)> = HashMap::new();
    let mut outputs: HashMap<(u8, &str), usize> = HashMap::new();
    let mut ids: HashMap<&str, usize> = HashMap::new();
    for (position, item) in items.iter().enumerate() {
        if let Some(id) = item.id() {
            *ids.entry(id.as_str()).or_default() += 1;
        }
        let call = match item {
            ResponseItem::FunctionCall {
                call_id,
                status,
                name,
                ..
            } => Some((
                0,
                call_id.as_str(),
                status.as_deref().is_none_or(|status| status == "completed"),
                name != "thread_memory",
            )),
            ResponseItem::LocalShellCall {
                call_id: Some(call_id),
                status,
                ..
            } => Some((
                0,
                call_id.as_str(),
                *status == LocalShellStatus::Completed,
                true,
            )),
            ResponseItem::CustomToolCall {
                call_id,
                status,
                name,
                ..
            } => Some((
                1,
                call_id.as_str(),
                status.as_deref().is_none_or(|status| status == "completed"),
                name != "thread_memory",
            )),
            _ => None,
        };
        if let Some((kind, call_id, complete, archiveable_output)) = call {
            let entry = calls
                .entry((kind, call_id))
                .or_insert((0, position, true, true));
            entry.0 += 1;
            entry.2 &= complete;
            entry.3 &= archiveable_output;
        }
        let output = match item {
            ResponseItem::FunctionCallOutput {
                call_id: Some(call_id),
                ..
            } => Some((0, call_id.as_str())),
            ResponseItem::CustomToolCallOutput { call_id, .. } => Some((1, call_id.as_str())),
            _ => None,
        };
        if let Some(key) = output {
            *outputs.entry(key).or_default() += 1;
        }
    }
    items
        .iter()
        .enumerate()
        .map(|(position, item)| {
            if item
                .id()
                .is_none_or(|id| id.is_empty() || ids.get(id.as_str()) != Some(&1))
            {
                return false;
            }
            match item {
                ResponseItem::Message {
                    role,
                    content,
                    encrypted_content: None,
                    ..
                } if role == "user" || role == "assistant" => {
                    role != "user"
                        || (!crate::context::is_guardian_context_message(item)
                            && !crate::event_mapping::is_contextual_user_message_content(content)
                            && !crate::event_mapping::contextual_dev_fragments(content, &[])
                                .any(|v| v))
                }
                ResponseItem::FunctionCallOutput {
                    call_id: Some(call_id),
                    ..
                } => valid_pair((0, call_id.as_str()), position, &calls, &outputs),
                ResponseItem::CustomToolCallOutput { call_id, .. } => {
                    valid_pair((1, call_id.as_str()), position, &calls, &outputs)
                }
                _ => false,
            }
        })
        .collect()
}

fn valid_pair(
    key: (u8, &str),
    position: usize,
    calls: &std::collections::HashMap<(u8, &str), (usize, usize, bool, bool)>,
    outputs: &std::collections::HashMap<(u8, &str), usize>,
) -> bool {
    calls
        .get(&key)
        .is_some_and(|(count, call_position, complete, archiveable_output)| {
            *count == 1 && *complete && *archiveable_output && *call_position < position
        })
        && outputs.get(&key) == Some(&1)
}

pub(crate) fn eligible(items: &[ResponseItem], position: usize) -> bool {
    eligibility(items).get(position).copied().unwrap_or(false)
}

pub(crate) fn role(item: &ResponseItem) -> &str {
    match item {
        ResponseItem::Message { role, .. } => role,
        ResponseItem::FunctionCallOutput { .. } | ResponseItem::CustomToolCallOutput { .. } => {
            "tool"
        }
        _ => "unsupported",
    }
}

/// Returns the original content indices and textual portions, preserving media.
pub(crate) fn text_parts(item: &ResponseItem) -> Vec<(usize, &str)> {
    match item {
        ResponseItem::Message { content, .. } => content
            .iter()
            .enumerate()
            .filter_map(|(index, part)| match part {
                ContentItem::InputText { text } => Some((index, text.as_str())),
                ContentItem::OutputText {
                    text,
                    annotations,
                    logprobs,
                } if annotations.as_ref().is_none_or(Vec::is_empty)
                    && logprobs.as_ref().is_none_or(Vec::is_empty) =>
                {
                    Some((index, text.as_str()))
                }
                _ => None,
            })
            .collect(),
        ResponseItem::FunctionCallOutput { output, .. }
        | ResponseItem::CustomToolCallOutput { output, .. } => match &output.body {
            FunctionCallOutputBody::Text(text) => vec![(0, text.as_str())],
            FunctionCallOutputBody::ContentItems(parts) => parts
                .iter()
                .enumerate()
                .filter_map(|(index, part)| match part {
                    FunctionCallOutputContentItem::InputText { text } => {
                        Some((index, text.as_str()))
                    }
                    _ => None,
                })
                .collect(),
        },
        _ => Vec::new(),
    }
}

/// Apply only validated records whose source is still present in the input.
pub(crate) fn project(
    items: &mut [ResponseItem],
    records: &[ArchiveRecord],
) -> io::Result<ProjectionSavings> {
    let mut total = ProjectionSavings::default();
    let eligible = eligibility(items);
    for position in 0..items.len() {
        if !eligible[position] {
            continue;
        }
        let item = &mut items[position];
        let item_id = item
            .id()
            .expect("eligible items have IDs")
            .as_str()
            .to_string();
        let role = role(item).to_string();
        let mut replace = |index: usize, text: &mut String| -> io::Result<()> {
            let (projected, savings) = project_text(text, &item_id, &role, index, records)?;
            *text = projected;
            total.original_tokens = total
                .original_tokens
                .saturating_add(savings.original_tokens);
            total.placeholder_tokens = total
                .placeholder_tokens
                .saturating_add(savings.placeholder_tokens);
            total.spans = total.spans.saturating_add(savings.spans);
            Ok(())
        };
        match item {
            ResponseItem::Message { content, .. } => {
                for (index, part) in content.iter_mut().enumerate() {
                    match part {
                        ContentItem::InputText { text } => replace(index, text)?,
                        ContentItem::OutputText {
                            text,
                            annotations,
                            logprobs,
                        } if annotations.as_ref().is_none_or(Vec::is_empty)
                            && logprobs.as_ref().is_none_or(Vec::is_empty) =>
                        {
                            replace(index, text)?
                        }
                        _ => {}
                    }
                }
            }
            ResponseItem::FunctionCallOutput { output, .. }
            | ResponseItem::CustomToolCallOutput { output, .. } => match &mut output.body {
                FunctionCallOutputBody::Text(text) => replace(0, text)?,
                FunctionCallOutputBody::ContentItems(parts) => {
                    for (index, part) in parts.iter_mut().enumerate() {
                        if let FunctionCallOutputContentItem::InputText { text } = part {
                            replace(index, text)?;
                        }
                    }
                }
            },
            _ => {}
        }
    }
    Ok(total)
}

#[cfg(test)]
#[path = "context_archive_tests.rs"]
mod tests;

/// Copy only archive notices already visible at the fork boundary.
pub(crate) async fn copy_fork_archives(
    home: &std::path::Path,
    source_thread: &str,
    destination_thread: &str,
    items: &[codex_history::RolloutItem],
) -> io::Result<()> {
    use codex_extension_items::ExtensionItem;
    use codex_history::RolloutItem;
    use codex_protocol::items::TurnItem;
    use codex_protocol::protocol::EventMsg;
    use std::collections::BTreeSet;
    let handles: Vec<_> = items
        .iter()
        .filter_map(|item| match item {
            RolloutItem::EventMsg(EventMsg::ItemCompleted(event)) => match &event.item {
                TurnItem::Extension(ExtensionItem::ContextArchive(archive)) => {
                    Some(archive.handle.clone())
                }
                _ => None,
            },
            _ => None,
        })
        .collect::<BTreeSet<_>>()
        .into_iter()
        .collect();
    if handles.is_empty() {
        return Ok(());
    }
    let source = ArchiveStore::new(home, source_thread)?;
    let destination = ArchiveStore::new(home, destination_thread)?;
    tokio::task::spawn_blocking(move || {
        codex_thread_context_archive::copy_selected(&source, &destination, &handles)
    })
    .await
    .map_err(io::Error::other)??;
    Ok(())
}
