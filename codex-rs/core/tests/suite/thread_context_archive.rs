use anyhow::Result;
use codex_features::Feature;
use codex_protocol::protocol::{EventMsg, Op};
use codex_thread_context_archive::ArchiveStore;
use core_test_support::responses::{
    ev_assistant_message, ev_completed, ev_function_call, ev_response_created, mount_sse_sequence,
    sse, start_mock_server,
};
use core_test_support::skip_if_no_network;
use core_test_support::test_codex::test_codex;
use core_test_support::wait_for_event;
use serde_json::json;

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn archive_changes_model_input_without_destroying_transcript() -> Result<()> {
    skip_if_no_network!(Ok(()));
    let server = start_mock_server().await;
    let original = "A historical detail that may later be retrieved. ".repeat(80);
    let arguments = json!({"action": "archive", "item_id": "msg_archive_source",
        "content_index": 0, "summary": "Historical details."})
    .to_string();
    let responses = mount_sse_sequence(
        &server,
        vec![
            sse(vec![
                ev_response_created("r1"),
                ev_assistant_message("msg_archive_source", &original),
                ev_completed("r1"),
            ]),
            sse(vec![
                ev_response_created("r2"),
                ev_function_call("archive-call", "thread_memory", &arguments),
                ev_completed("r2"),
            ]),
            sse(vec![
                ev_response_created("r3"),
                ev_assistant_message("msg_done", "done"),
                ev_completed("r3"),
            ]),
        ],
    )
    .await;
    let test = test_codex()
        .with_config(|config| {
            config.model_provider.name = "Archive test provider".to_string();
            config.compact_prompt = Some("Summarize the conversation".to_string());
            config
                .features
                .enable(Feature::ThreadContextArchive)
                .expect("enable archive");
        })
        .build(&server)
        .await?;
    test.submit_turn("Produce historical content").await?;
    test.submit_turn("Archive historical content").await?;
    let requests = responses.requests();
    assert_eq!(requests.len(), 3);
    let input = serde_json::to_string(&requests[2].input())?;
    assert!(
        !input.contains(&original),
        "original text should leave model context"
    );
    assert!(
        input.contains("Archived context"),
        "placeholder should be model visible: {input}"
    );
    let store = ArchiveStore::new(
        test.codex_home_path(),
        &test.session_configured.thread_id.to_string(),
    )?;
    let entries = store.list()?;
    assert_eq!(entries.len(), 1);
    assert_eq!(entries[0].text, original);
    assert!(input.contains(&entries[0].handle));
    assert!(entries[0].saved_tokens() > 0);
    test.codex.flush_rollout().await?;
    let rollout = std::fs::read_to_string(test.codex.rollout_path().expect("rollout path"))?;
    assert!(
        rollout.contains(&original),
        "original transcript must be retained"
    );
    assert!(
        rollout.contains(&entries[0].handle),
        "archive notice should be recorded"
    );
    let rollout_path = test.codex.rollout_path().expect("rollout path");
    let fork = test
        .thread_manager
        .fork_legacy_thread(
            codex_core::ForkSnapshot::Interrupted,
            codex_core::StartThreadOptions::new(test.config.clone()),
            rollout_path.clone(),
        )
        .await?;
    let fork_store = ArchiveStore::new(test.codex_home_path(), &fork.thread_id.to_string())?;
    assert_eq!(fork_store.read(&entries[0].handle)?.text, original);
    let earlier_fork = test
        .thread_manager
        .fork_legacy_thread(
            codex_core::ForkSnapshot::TruncateBeforeNthUserMessage(1),
            codex_core::StartThreadOptions::new(test.config.clone()),
            rollout_path,
        )
        .await?;
    let earlier_store =
        ArchiveStore::new(test.codex_home_path(), &earlier_fork.thread_id.to_string())?;
    assert!(
        earlier_store.list()?.is_empty(),
        "a fork must not inherit archives created after its boundary"
    );
    let read_args = json!({"action": "read", "handle": entries[0].handle}).to_string();
    let read_responses = mount_sse_sequence(
        &server,
        vec![
            sse(vec![
                ev_response_created("r4"),
                ev_function_call(
                    "list-call",
                    "thread_memory",
                    &json!({"action": "list"}).to_string(),
                ),
                ev_completed("r4"),
            ]),
            sse(vec![
                ev_response_created("r5"),
                ev_function_call("read-call", "thread_memory", &read_args),
                ev_completed("r5"),
            ]),
            sse(vec![
                ev_response_created("r6"),
                ev_assistant_message("msg_read_done", "retrieved"),
                ev_completed("r6"),
            ]),
        ],
    )
    .await;
    let mut resume_builder = test_codex().with_config(|config| {
        config.model_provider.name = "Archive test provider".to_string();
        config.compact_prompt = Some("Summarize the conversation".to_string());
        config
            .features
            .enable(Feature::ThreadContextArchive)
            .expect("enable archive");
    });
    let resumed = resume_builder.restart(&server, &test).await?;
    resumed.submit_turn("Read the memory").await?;
    let resumed_input = serde_json::to_string(&read_responses.requests()[0].input())?;
    assert!(resumed_input.contains("Archived context"));
    assert!(
        !resumed_input.contains(&original),
        "resume must preserve the projected model context"
    );
    let list_text = read_responses.requests()[1]
        .function_call_output_content_and_success("list-call")
        .and_then(|(text, _)| text)
        .expect("list output");
    let listed: serde_json::Value = serde_json::from_str(&list_text)?;
    assert_eq!(listed["memories"][0]["handle"], entries[0].handle);
    assert!(listed["active_estimated_tokens_saved"].as_u64().unwrap() > 0);
    let output = read_responses.requests()[2]
        .function_call_output_content_and_success("read-call")
        .and_then(|(text, _)| text)
        .expect("read output");
    assert!(
        output.contains(&original),
        "the default read must return the entire archived text"
    );
    let compact_responses = mount_sse_sequence(
        &server,
        vec![
            sse(vec![
                ev_response_created("r7"),
                ev_assistant_message("compact_summary", "Compact summary"),
                ev_completed("r7"),
            ]),
            sse(vec![
                ev_response_created("r8"),
                ev_function_call(
                    "post-compact-list",
                    "thread_memory",
                    &json!({"action": "list"}).to_string(),
                ),
                ev_completed("r8"),
            ]),
            sse(vec![
                ev_response_created("r9"),
                ev_assistant_message("after_compact", "done"),
                ev_completed("r9"),
            ]),
        ],
    )
    .await;
    resumed.codex.submit(Op::Compact).await?;
    wait_for_event(&resumed.codex, |event| {
        matches!(event, EventMsg::TurnComplete(_))
    })
    .await;
    let compact_input = serde_json::to_string(&compact_responses.requests()[0].input())?;
    assert!(
        compact_input.contains("Archived context"),
        "compaction must use the archived projection"
    );
    resumed
        .submit_turn("List the memories after compaction")
        .await?;
    let post_compact_list = compact_responses.requests()[2]
        .function_call_output_content_and_success("post-compact-list")
        .and_then(|(text, _)| text)
        .expect("post-compaction list");
    assert!(
        post_compact_list.contains(&entries[0].handle),
        "archived memory must survive compaction"
    );
    resumed.codex.flush_rollout().await?;
    let stored = resumed
        .thread_store
        .read_thread(codex_thread_store::ReadThreadParams {
            thread_id: resumed.session_configured.thread_id,
            include_archived: true,
            include_history: true,
        })
        .await?;
    let history = stored.history.expect("persisted thread history");
    let turns = codex_app_server_protocol::build_turns_from_rollout_items(&history.items);
    assert!(turns.iter().flat_map(|turn| turn.item_payloads()).any(|item|
        matches!(item, codex_app_server_protocol::ThreadItemPayload::AgentMessage { text, .. } if text == &original)),
        "the full original message must remain in the user-visible transcript after compaction");
    assert!(turns.iter().flat_map(|turn| turn.item_payloads()).any(|item|
        matches!(item, codex_app_server_protocol::ThreadItemPayload::ContextArchive(archive) if archive.handle == entries[0].handle)),
        "the archive notice must remain in the user-visible transcript after compaction");
    Ok(())
}
