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

#[test]
fn thread_memory_outputs_are_never_archived() {
    let call: ResponseItem = serde_json::from_value(serde_json::json!({
        "type": "function_call", "id": "fc_memory", "call_id": "memory-call",
        "name": "thread_memory", "arguments": "{\"action\":\"read\"}", "status": "completed"
    }))
    .unwrap();
    let output: ResponseItem = serde_json::from_value(serde_json::json!({
        "type": "function_call_output", "id": "fco_memory", "call_id": "memory-call",
        "output": "full archived source"
    }))
    .unwrap();
    assert_eq!(eligibility(&[call, output]), vec![false, false]);
}

#[test]
fn turn_identity_is_available_for_active_turn_policy() {
    let mut item = message("user", "current request");
    item.set_turn_id_if_missing("turn-current");
    assert_eq!(item.turn_id(), Some("turn-current"));
}

#[test]
fn earlier_memory_reads_are_transient_in_model_context() -> io::Result<()> {
    use serde_json::json;
    let mut call: ResponseItem = serde_json::from_value(json!({
        "type": "function_call", "id": "fc_read", "call_id": "read-call",
        "name": "thread_memory", "arguments": "{\"action\":\"read\",\"handle\":\"memory-1\"}",
        "status": "completed"
    }))
    .unwrap();
    call.set_turn_id_if_missing("earlier-turn");
    let mut output: ResponseItem = serde_json::from_value(json!({
        "type": "function_call_output", "id": "fco_read", "call_id": "read-call",
        "output": "large restored archived source; exact historical detail remains relevant only in the read turn. ".repeat(20)
    }))
    .unwrap();
    output.set_turn_id_if_missing("earlier-turn");

    let mut same_turn = vec![call.clone(), output.clone()];
    let no_replacement = project_with_transient_reads(&mut same_turn, &[], "earlier-turn")?;
    assert_eq!(no_replacement.spans, 0);
    let ResponseItem::FunctionCallOutput {
        output: same_turn_output,
        ..
    } = &same_turn[1]
    else {
        unreachable!()
    };
    assert!(
        matches!(&same_turn_output.body, FunctionCallOutputBody::Text(text) if text.contains("large restored archived source"))
    );

    let mut next_turn = vec![call, output];
    let savings = project_with_transient_reads(&mut next_turn, &[], "next-turn")?;
    assert!(savings.saved_tokens() > 0);
    let ResponseItem::FunctionCallOutput { output, .. } = &next_turn[1] else {
        unreachable!()
    };
    assert!(
        matches!(&output.body, FunctionCallOutputBody::Text(text) if text.contains("Re-read") && !text.contains("large restored archived source"))
    );
    Ok(())
}
