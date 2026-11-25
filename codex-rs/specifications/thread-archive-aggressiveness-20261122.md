# Thread archive aggressiveness: user specification

## Confirmed requirements

- Support the newer built-in `[thread_context_archive] aggressiveness = "high"` setting for proactive archiving and retrieval. Source: user request, 2026-11-22.
- Continue the separate whole-tool-output selector work; installing the high setting separately does not replace that task. Source: user request, 2026-11-22.
- The user approved installing the separately tested high-setting update. Preserve a rollback release and do not restart existing sessions. Source: user approvals, 2026-11-20 to 2026-11-22.

The earlier archive requirements remain in `thread-context-archive.md`.

## Implementation and verification notes (not additional user requirements)

- This independent source branch is based on the installed resume-fix revision `a5ecdebd7224020d0d6f18551131852b6dbf3142`; it does not contain the in-progress whole-output selector.
- The port also accepts `low` and `balanced`; omitted settings default to the unchanged balanced guidance. The setting changes model-facing guidance only and does not enable the archive feature.
- The tracked config schema was regenerated with the project generator on 2026-11-22. Four focused core tests passed: two guidance/exposure tests, config loading/default and invalid values, and schema fixture matching. The mock-provider integration test passed with `RUST_MIN_STACK=16777216` after overflowing the default test-thread stack.
- Release revision `6abb2c65096d1e7f130777e0163f2bd51fae2b26` was built, pushed, and installed on 2026-11-22. The actual candidate and installed binary both passed a loopback-only mock-provider archive/read and transcript-preservation smoke test; the real candidate app-server passed isolated config write/reload and backup checks. Config was version-checked and set to high, with a private backup; existing sessions were not restarted. The previous installed release remains available via the managed `previous` pointer. Build/test evidence is under `/home/torstein.sornes/.local/state/codex-archive-high-20261122/`.
- The baseline archive has an existing publication/history-change crash window; more proactive use does not fix that risk. The selector and its safety work remain separate and uninstalled.
- A separate build used an unrelated newer routing branch without this archive feature or the resume fix. Do not silently replace either set of features. The scheduled updater's source-branch guard rejects this high-setting branch rather than integrating these branches, so scheduled source updates are currently blocked until they are explicitly integrated.
- 2026-11-25 live review of thread `01a21454-5750-79a1-b504-e2865abefaac` proved that the original durable/user transcript was preserved and provider projection replaced the 467-byte source with a summary placeholder, but it exposed two context-accounting defects: the model archived its active 117-token request at 11.5% context use, and full read results remained in later model requests. Follow-up policy now excludes current-turn content and `thread_memory` outputs, rejects spans saving fewer than 128 estimated tokens, and makes restored read output transient after its requesting turn. Source: user-observed failure and rollout evidence, 2026-11-25.
- Focused verification of the follow-up: `cargo check -p codex-core --lib --tests` passed; 8 context-archive tests, 3 thread-memory handler tests, 2 aggressiveness-guidance tests, and 1 config test passed. No release build or installation has been performed for this follow-up. These are implementation notes, not additional user requirements.
