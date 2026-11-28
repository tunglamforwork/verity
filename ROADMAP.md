# Roadmap

Verity is built **vertically**: every phase ends with something a person can use, not just compiled crates. The target is one complete workflow:

```text
Register Project → Create Task → Capture Changes → Run Verification → Generate Proof Report
```

The design lives in [verity-technical-architecture.md](verity-technical-architecture.md). The task-level checklist, which is updated as work lands, lives in [docs/implementation-plan.md](docs/implementation-plan.md). This file is the high-level view.

**Status as of 2026-11-28.**

| Phase | Theme | Status |
|---|---|---|
| 1 | Desktop foundation | Implemented, being finalized |
| 2 | Tasks and acceptance criteria | Started (domain model) |
| 3 | Git and agent observation | Planned |
| 4 | Verification engine | Planned |
| 5 | Proof reports | Planned |
| 6 | Product hardening | Planned |

## Phase 1: Desktop foundation

**Outcome:** a Windows app that registers and inspects local Git projects.

- Tauri 2 + React + TypeScript shell, Cargo workspace with core crates kept independent of Tauri
- SQLite with embedded migrations, WAL mode and foreign keys
- Project registration: the path is canonicalized, non-repositories and duplicates are rejected
- Git inspection through the Git CLI: repository root, current and default branch, HEAD commit, dirty state
- Typed IPC commands with structured errors, plus project list, add and detail screens
- CI on Windows (format, lint, tests, frontend build)

**Remaining:** run the commands end to end in the native app, and the first CI run on GitHub.

## Phase 2: Tasks and acceptance criteria

**Outcome:** developers can register the work before asking an agent to do it.

- Tasks with a lifecycle (draft, active, completed, archived) and acceptance criteria
- Each criterion has a verification method: automated, manual, or evidence required
- A dashboard, a create-task form with dynamic criteria, and a task detail screen
- Everything persists locally and survives a restart

## Phase 3: Git and agent observation

**Outcome:** a task has a traceable working session and change set.

- Capture a Git baseline when a task starts; compute changed files and the final diff (committed, staged, unstaged and untracked)
- File watcher with ignore-aware filtering and debouncing
- Detect Claude Code and OpenCode sessions and associate them with tasks
- Per-task Git worktrees (create, list, remove) so changes can be attributed with confidence. Attribution in the current directory is labelled lower-confidence.

## Phase 4: Verification engine

**Outcome:** project checks run independently and their output is collected as evidence.

- Verification profiles of approved commands: typecheck, lint, test, build, custom
- A safe process runner: argument arrays only (never shell strings), timeouts, cancellation, separate stdout and stderr, bounded output
- Live progress and logs streamed to the UI
- Explicit approval before any new command runs; repository scripts are never executed silently

## Phase 5: Proof reports

**Outcome:** an evidence-backed report of what passed, failed, or remains unverified.

- Map checks to acceptance criteria, with manual review for what automation cannot prove
- Final verdicts: `Verified`, `PartiallyVerified`, `NotVerified`
- Evidence stored with SHA-256 hashes and provenance
- Export to Markdown and JSON, readable offline, with past reports available after a restart

## Phase 6: Product hardening

**Outcome:** a stable Windows MVP ready for external users.

- Process permissions and safety controls; Windows Job Objects for child-process lifecycle
- Recovery of interrupted verification runs
- Windows path and process edge cases; large repositories and large logs
- Structured logging and diagnostics
- A restrictive Content Security Policy and a least-privilege review of Tauri capabilities
- Signed Windows installers and an update channel

## MVP definition of done

- [ ] Register a local Git repository
- [ ] Create a task with explicit acceptance criteria
- [ ] Associate a coding agent session with the task
- [ ] Track the changes made during that session
- [ ] Start independent verification
- [ ] Execute configured checks safely
- [ ] See live verification progress and logs
- [ ] See which criteria passed, failed, or remain unverified
- [ ] Inspect the evidence behind each result
- [ ] Export a proof report without internet access
- [ ] Reopen the app and inspect previous reports

## Priorities

| Priority | Capability | Target |
|---|---|---|
| P0 | Project and task management, acceptance criteria | MVP |
| P0 | Git change tracking | MVP |
| P0 | Verification profiles and safe process execution | MVP |
| P0 | Evidence collection and proof reports | MVP |
| P1 | Claude Code integration | MVP |
| P1 | OpenCode integration | MVP |
| P1 | Git worktree isolation | MVP |
| P2 | Additional agent integrations | Later |
| P2 | AI-assisted requirement mapping | Later |
| P2 | Visual UI verification | Later |
| P3 | Cloud synchronization and collaboration | Later |

## Deliberately out of scope for the MVP

- **Sophisticated agent integrations and AI requirement analysis.** The strongest proof of value is a reliable report that catches an agent claiming success when the requirements were not met.
- **An LLM as the final authority on `Passed`.** Models may suggest tests or help read requirements later, but uncertain results are never `Passed`.
- **Activity or token analytics.** Verity is about outcomes.
- **Cloud features or accounts.** The app must work fully offline.
- **Claims of sandboxing.** Git worktrees reduce interference with active work but are not a security boundary. Container isolation is a possible later option.
- **Other platforms.** Windows 10/11 first.

## Open questions

These are tracked in detail in [docs/implementation-plan.md](docs/implementation-plan.md#open-decisions). The ones that shape the roadmap:

- How to detect each agent's sessions (process inspection or reading its session files); needs a spike on real Claude Code and OpenCode installs before Phase 3.
- Where worktrees live (app-data directory or beside the repository).
- Distribution and update channel, which affects signing and installer choice.
- Product name and trademark check before any public release.
