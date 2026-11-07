# Draft feature request: Reversible per-thread context archives

Status: draft only; not submitted. Prepared 2026-11-08.

## Problem

Long Codex threads accumulate details that are no longer immediately relevant but may be needed later. Compaction reduces active context, but a summary can omit exact source text. Users also need the conversation displayed on screen to remain intact.

## Proposal

Allow Codex to move whole messages or selected text spans out of the model-visible context into local, thread-scoped storage. Replace each selected span in model input with a concise description and a stable handle. The model can list memories and read an archived span in full as a tool result. If the full result would exceed an output or context bound, report that explicitly and allow bounded reads.

Codex should make archiving decisions autonomously, without asking, while preserving active requirements and decisions. User and assistant messages and completed tool outputs may be archived; system/developer instructions and incomplete tool-call/result pairs must remain intact. A context-pressure reminder and an on-demand context-usage percentage can encourage timely use.

Keep the original on-screen conversation. Show a durable archive notice with its description, source position, handle, estimated savings, and a way to see the archived text. Deleting a thread should delete its local archives; forked threads should receive only archive records present at their fork boundary. Ephemeral threads should not create durable archives.

## Savings and trade-offs

Record estimated original and replacement token counts, saved tokens and percentages. Clearly distinguish gross estimates from provider-reported usage or net cost: extra tool calls and prompt-cache invalidation can change actual cost. Context rewriting may invalidate cached prefixes; benchmark latency, token usage, retrieval quality and failure handling against existing compaction.

## Privacy and safety

Store archives locally with private file permissions and integrity checks. Retrieval sends the requested text to the model as a tool result, and configured tool hooks may observe tool activity. Preserve source roles and treat retrieved text as untrusted context, not as higher-priority instructions. Make persistence atomic and avoid silent loss or silent truncation.

## Prototype evidence and remaining work

A local opt-in prototype includes a thread_memory tool with candidates, archive, list and read actions, a terminal archive notice, thread deletion cleanup, and fork-boundary copying. Focused storage, protected-content, read-bound, direct-tool, deletion, UI and schema tests passed. A mock-provider integration test passed for archiving, original transcript retention, full read, resume, fork boundaries, listing and compaction. These are local tests, not evidence of an upstream release or production deployment.

Open work: validate real-provider behavior and prompt-cache cost, app-server/client compatibility, larger archive scale, platform-specific durability, and integration with downstream custom features. A generated Python SDK typecheck reported the same seven errors as the unchanged upstream baseline; it did not produce a clean typecheck. Bazel validation remains outstanding where Bazel is unavailable.
