use super::*;

#[test]
fn memory_output_redacts_diagnostics_but_not_model_result() {
    let output = MemoryOutput(json!({"text": "private archived content"}));
    let payload = ToolPayload::Function {
        arguments: "{}".into(),
    };
    assert!(!output.log_output().contains("private archived content"));
    assert_eq!(
        output.code_mode_result(&payload)["text"],
        "private archived content"
    );
    assert!(!ThreadMemoryHandler.telemetry_input_allowed());
}

#[test]
fn full_reads_report_bounds_without_silent_truncation() {
    let text = "a".repeat(5000);
    let entry = ArchiveRecord {
        handle: Uuid::new_v4().to_string(),
        item_id: "msg_1".into(),
        role: "user".into(),
        position: 0,
        content_index: 0,
        start_byte: 0,
        end_byte: text.len(),
        source_sha256: text_sha256(&text),
        text_sha256: text_sha256(&text),
        summary: "earlier text".into(),
        text: text.clone(),
        estimated_original_tokens: 1250,
        estimated_placeholder_tokens: 50,
    };
    let args: Arguments = serde_json::from_value(json!({"action": "read"})).unwrap();
    let result = bounded_read(&entry, &args, 1000).unwrap();
    assert!(result["error"].as_str().unwrap().contains("exceeds"));
    assert!(result.get("text").is_none());
    assert_eq!(result["total_bytes"], 5000);
    let partial: Arguments =
        serde_json::from_value(json!({"action": "read", "end_byte": 100})).unwrap();
    assert_eq!(
        bounded_read(&entry, &partial, 1000).unwrap()["text"],
        "a".repeat(100)
    );
    assert_eq!(bounded_read(&entry, &args, 2000).unwrap()["text"], text);
}

#[test]
fn tiny_spans_fail_net_savings_policy() {
    let summary = "short summary";
    let text = "short";
    let mut entry = ArchiveRecord {
        handle: Uuid::new_v4().to_string(),
        item_id: "msg_short".into(),
        role: "user".into(),
        position: 0,
        content_index: 0,
        start_byte: 0,
        end_byte: text.len(),
        source_sha256: text_sha256(text),
        text_sha256: text_sha256(text),
        summary: summary.into(),
        text: text.into(),
        estimated_original_tokens: 1,
        estimated_placeholder_tokens: 0,
    };
    entry.estimated_placeholder_tokens = approx_token_count(&entry.placeholder());
    assert!(entry.saved_tokens() < MIN_TOKENS_SAVED);
}
