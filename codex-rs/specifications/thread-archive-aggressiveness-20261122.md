# Thread archive aggressiveness: user specification

## Confirmed requirements

- Support the newer built-in `[thread_context_archive] aggressiveness = "high"` setting for proactive archiving and retrieval. Source: user request, 2026-11-22.
- Continue the separate whole-tool-output selector work; installing the high setting separately does not replace that task. Source: user request, 2026-11-22.
- The user approved installing the separately tested high-setting update. Preserve a rollback release and do not restart existing sessions. Source: user approvals, 2026-11-20 to 2026-11-22.

The earlier archive requirements remain in `thread-context-archive.md`.

## Implementation and verification notes (not additional user requirements)

- This independent source branch is based on the installed resume-fix revision `a5ecdebd7224020d0d6f18551131852b6dbf3142`; it does not contain the in-progress whole-output selector.
- The port also accepts `low` and `balanced`; omitted settings default to the unchanged balanced guidance. The setting changes model-facing guidance only and does not enable the archive feature.
- The tracked config schema was regenerated with the project generator on 2026-11-22. Four focused core tests passed: two guidance/exposure tests, config loading/default and invalid values, and schema fixture matching. Mock-provider integration is running; installation and user configuration are still pending, and installed-binary testing remains required.
- The baseline archive has an existing publication/history-change crash window; more proactive use does not fix that risk. The selector and its safety work remain separate and uninstalled.
- A separate active build uses an unrelated newer routing branch without this archive feature or the resume fix. Recheck installed revision and coordinate before any switch; do not silently replace newer work. The scheduled updater's source-branch guard rejects a mismatched release rather than integrating these branches.
