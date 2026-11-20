# Reported Codex resume failure

## User report (2026-11-20)

- `codex resume --all` failed while resuming session
  `01a1f897-85a9-7bd0-aa46-69484235326e` with
  `failed to load a bounded thread item page`.
- The user requested testing and committing the fix, pushing it, and replacing
  the binary after testing (2026-11-20).

## Work status

- Investigation and a candidate fix are isolated from the installed binary and
  original session. Pushing and installation have not yet been performed.
