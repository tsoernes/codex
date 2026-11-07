# Thread context archive: user specification

Status: implementation requested; source-built installation and verification requested. Source: user requests, 2026-11-07.

## Confirmed scope and requirements

- Target the codex-upstream repository and the codex-feature remote (git@github.com:tsoernes/codex.git). Work is on new branch feature/thread-context-archive, based on a fresh pull of origin/main; the user requested installation and verification.
- Reduce active model context by archiving whole messages or selected parts into memory storage, scoped per thread by default, and substituting a summary or description and a memory location or handle in the model-visible history.
- History rewriting for the model-visible context is allowed. The on-screen conversation must never remove content because of archiving; instead add an archive indication, a see-more affordance, a summary or description, and a memory handle or location.
- Codex should archive autonomously, without asking, when it considers a message or part no longer important for the thread going forward. User messages may also be archived.
- Codex must be able to retrieve archived content by handle. Return full archived text as a tool result by default, reporting when it exceeds available bounds.
- Provide a tool listing memories with their length, summary or description, position, and similar metadata.
- Consider a native internal tool and system/tool guidance about when and how to archive and retrieve.
- Consider informing the model of context-window usage, potentially as a percentage, to encourage archiving as context fills.
- Suggest features and ask clarifying questions before proceeding.

## Open questions

- How should archiving interact with compaction, forks, resume, and existing history-recovery mechanisms?
- What exact screen presentation and list position/length units are desired?

## Requirement history

- 2026-11-07: User selected codex-upstream/codex-feature; explicitly allowed model-visible history rewriting; required unchanged on-screen content with archive affordances; specified automatic archiving without asking, including user messages; specified per-thread default storage, full restoration by default, and a memory-listing tool. These clarify the initial exploratory request.

Implementation ideas and proposed safeguards have not been confirmed as user requirements.

## Clarifications: 2026-11-07

- Retrieval returns the complete archived content as a tool result by default, not by inserting it back into its original model-visible history position. Report when it exceeds available bounds.
- Thread archives are local-only; deleting a thread deletes its archives.
- Keep system/developer instructions and incomplete tool-call/result pairs intact.
- Proceed with implementation based on a fresh git pull in a new branch.
- Record how many tokens and what percentage of tokens the feature saves (user clarification, 2026-11-07).
- Commit work incrementally as it progresses (user clarification, 2026-11-07).
- If the feature works, create a feature request draft (user clarification, 2026-11-07); do not submit it without further authorization.
