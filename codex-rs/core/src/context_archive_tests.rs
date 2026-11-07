use super::*;
use codex_protocol::ResponseItemId;
use codex_thread_context_archive::text_sha256;

fn message(role: &str, text: &str) -> ResponseItem {
    ResponseItem::Message {
        id: Some(ResponseItemId::with_suffix("msg", "archive-test")),
        role: role.to_string(),
        content: vec![ContentItem::InputText {
            text: text.to_string(),
        }],
        encrypted_content: None,
        status: None,
        phase: None,
        internal_chat_message_metadata_passthrough: None,
    }
}

fn record(text: &str) -> ArchiveRecord {
    ArchiveRecord {
        handle: "08c8762c-2a54-48e9-b09b-8151c5dfb095".to_string(),
        item_id: "msg_archive-test".to_string(),
        role: "user".to_string(),
        position: 0,
        content_index: 0,
        start_byte: 0,
        end_byte: text.len(),
        source_sha256: text_sha256(text),
        text_sha256: text_sha256(text),
        summary: "previous detail".to_string(),
        text: text.to_string(),
        estimated_original_tokens: 100,
        estimated_placeholder_tokens: 10,
    }
}

#[test]
fn ignores_system_developer_and_context_messages() {
    assert!(!eligible(&[message("system", "system instruction")], 0));
    assert!(!eligible(
        &[message("developer", "developer instruction")],
        0
    ));
    assert!(!eligible(
        &[message("user", "<context_window>stuff</context_window>")],
        0
    ));
    assert!(eligible(&[message("user", "actual user content")], 0));
}

#[test]
fn changes_only_projected_copy_and_matches_role_id_and_digest() -> io::Result<()> {
    let original = message("user", "original message");
    let mut developer = message("developer", "original message");
    developer.set_id(Some(ResponseItemId::with_suffix("msg", "developer-test")));
    let mut input = vec![original.clone(), developer.clone()];
    let mut entry = record("original message");
    entry.item_id = original.id().unwrap().as_str().to_string();
    let result = project(&mut input, &[entry.clone()])?;
    assert_eq!(result.spans, 1);
    assert_eq!(result.saved_tokens(), 90);
    assert_ne!(input[0], original);
    assert_eq!(input[1], developer);
    let mut stale = vec![message("user", "changed message")];
    assert_eq!(project(&mut stale, &[entry])?.spans, 0);
    Ok(())
}

#[test]
fn completed_tool_output_is_projected_without_rewriting_call_or_incomplete_pairs() -> io::Result<()>
{
    use serde_json::json;
    let call: ResponseItem = serde_json::from_value(json!({
        "type": "function_call", "id": "fc_test", "call_id": "call-1",
        "name": "exec_command", "arguments": "{}", "status": "completed"
    }))
    .unwrap();
    let output: ResponseItem = serde_json::from_value(json!({
        "type": "function_call_output", "id": "fco_test", "call_id": "call-1", "output": "long result"
    })).unwrap();
    assert!(!eligible(std::slice::from_ref(&output), 0));
    let mut items = vec![call.clone(), output.clone()];
    assert!(eligible(&items, 1));
    assert!(!eligible(
        &[call.clone(), output.clone(), output.clone()],
        1
    ));
    let mut entry = record("long result");
    entry.role = "tool".into();
    entry.item_id = output.id().unwrap().as_str().into();
    let savings = project(&mut items, &[entry])?;
    assert_eq!(savings.spans, 1);
    assert_eq!(items[0], call);
    assert_ne!(items[1], output);
    Ok(())
}

#[test]
fn annotated_output_text_is_not_eligible_for_partial_substitution() {
    let item: ResponseItem = serde_json::from_value(serde_json::json!({
        "type": "message", "id": "msg_annotated", "role": "assistant",
        "content": [{"type": "output_text", "text": "important", "annotations": [{"url": "https://example.test"}]}]
    })).unwrap();
    assert!(text_parts(&item).is_empty());
}

#[test]
fn duplicate_item_ids_are_never_archived() {
    let item = message("user", "duplicate");
    let items = vec![item.clone(), item];
    assert_eq!(eligibility(&items), vec![false, false]);
}
