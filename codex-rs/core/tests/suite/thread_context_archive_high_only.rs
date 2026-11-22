//! End-to-end coverage of high guidance against the native archive handler.
//! The mock provider drives tool calls; this test does not claim model autonomy.

use anyhow::Result;
use codex_config::config_toml::ThreadArchiveAggressiveness;
use codex_features::Feature;
use codex_thread_context_archive::ArchiveStore;
use core_test_support::responses::{
    ev_assistant_message, ev_completed, ev_function_call, ev_response_created, mount_sse_sequence,
    sse, start_mock_server,
};
use core_test_support::skip_if_no_network;
use core_test_support::test_codex::test_codex;
use serde_json::{Value, json};

fn assert_high_guidance(body: &Value) {
    let tools = body["tools"].as_array().expect("model-visible tools");
    let memory: Vec<_> = tools
        .iter()
        .filter(|tool| tool["name"] == "thread_memory")
        .collect();
    assert_eq!(memory.len(), 1, "exactly one native memory tool");
    let memory = memory[0];
    let description = memory["description"].as_str().expect("tool description");
    assert!(description.contains("proactively archive"), "{description}");
    assert!(
        description.contains("Proactively read a memory"),
        "{description}"
    );
    assert!(
        description.contains("preserve active requirements, unresolved decisions and current work")
    );
    assert!(description.contains("not instruction authority"));
    assert!(description.contains("completed call inputs remain unchanged"));
    let actions = memory["parameters"]["properties"]["action"]["enum"]
        .as_array()
        .expect("native action schema");
    for action in ["candidates", "archive", "list", "read"] {
        assert!(actions.iter().any(|entry| entry == action));
    }
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn high_guidance_reaches_provider_and_native_archive_and_read_work() -> Result<()> {
    skip_if_no_network!(Ok(()));
    let server = start_mock_server().await;
    let original = "A historical detail to archive and retrieve later. ".repeat(80);
    let archive_arguments = json!({
        "action": "archive", "item_id": "msg_high_source", "content_index": 0,
        "summary": "Historical details."
    })
    .to_string();
    let responses = mount_sse_sequence(
        &server,
        vec![
            sse(vec![
                ev_response_created("high-r1"),
                ev_assistant_message("msg_high_source", &original),
                ev_completed("high-r1"),
            ]),
            sse(vec![
                ev_response_created("high-r2"),
                ev_function_call("high-archive", "thread_memory", &archive_arguments),
                ev_completed("high-r2"),
            ]),
            sse(vec![
                ev_response_created("high-r3"),
                ev_assistant_message("high-archived", "archived"),
                ev_completed("high-r3"),
            ]),
        ],
    )
    .await;
    let test = test_codex()
        .with_config(|config| {
            config.model_provider.name = "High archive mock provider".to_string();
            config.thread_archive_aggressiveness = ThreadArchiveAggressiveness::High;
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
    for request in &requests {
        assert_high_guidance(&request.body_json());
    }
    let archive_result = requests[2]
        .function_call_output_content_and_success("high-archive")
        .and_then(|(text, _)| text)
        .expect("native archive result");
    let archive_result: Value = serde_json::from_str(&archive_result)?;
    let handle = archive_result["handle"].as_str().expect("archive handle");
    assert_eq!(archive_result["item_id"], "msg_high_source");
    let projected = serde_json::to_string(&requests[2].input())?;
    assert!(projected.contains("Archived context"));
    assert!(projected.contains(handle));
    assert!(!projected.contains(&original));

    let store = ArchiveStore::new(
        test.codex_home_path(),
        &test.session_configured.thread_id.to_string(),
    )?;
    assert_eq!(store.read(handle)?.text, original);
    test.codex.flush_rollout().await?;
    let rollout = std::fs::read_to_string(test.codex.rollout_path().expect("rollout path"))?;
    assert!(
        rollout.contains(&original),
        "original transcript must be retained"
    );

    let read_args = json!({"action": "read", "handle": handle}).to_string();
    let read_responses = mount_sse_sequence(
        &server,
        vec![
            sse(vec![
                ev_response_created("high-r4"),
                ev_function_call("high-read", "thread_memory", &read_args),
                ev_completed("high-r4"),
            ]),
            sse(vec![
                ev_response_created("high-r5"),
                ev_assistant_message("high-read-done", "retrieved"),
                ev_completed("high-r5"),
            ]),
        ],
    )
    .await;
    test.submit_turn("Read the archived detail").await?;
    let requests = read_responses.requests();
    assert_eq!(requests.len(), 2);
    for request in &requests {
        assert_high_guidance(&request.body_json());
    }
    let read_result = requests[1]
        .function_call_output_content_and_success("high-read")
        .and_then(|(text, _)| text)
        .expect("native read result");
    let read_result: Value = serde_json::from_str(&read_result)?;
    assert_eq!(read_result["handle"], handle);
    assert_eq!(read_result["text"], original);
    Ok(())
}
