# Verity — Implementation Plan

Working checklist derived from [`verity-technical-architecture.md`](../verity-technical-architecture.md). The architecture doc is the source of truth for *what* and *why*. This file tracks *what to build next and in what order*.

**Target workflow (MVP):** Register Project → Create Task → Capture Changes → Run Verification → Generate Proof Report

**Rules for working from this plan**
- Build vertically. Each phase ends with something a person can use, not just compiled crates.
- Tick a box only when the code is merged **and** has tests (or, for UI, has been run in the app).
- Dependency rule: `domain` has no Tauri, SQLite, Tokio or OS dependencies. Core crates never import Tauri.
- If implementation contradicts the architecture doc, update the doc in the same PR.

---

## 0. Current state (as of 2026-11-28)

| Area | State |
|---|---|
| Cargo workspace, 10 core crates + `src-tauri` | Done (skeletons) |
| `domain`: `Project`, `DomainError` | Done |
| `storage`: connection, migration `0001`, `ProjectRepository` (implements `ProjectStore`) | Done |
| `git`: `GitInspector` trait + `GitCli` | Done |
| `application`: `ProjectService`, `TaskService`, `ApplicationError` | Done (Phase 1.4) |
| Tauri shell: `setup.rs`, `state.rs`, DTOs, error DTO with `details`, `project_*` commands | Done except UI-driven verification (Phase 1.5). The app starts cleanly with the trimmed capabilities |
| Phase 2 backend and UI (`Task`, criteria, `task_*` commands, task screens) | Merged in #4 and #5. Phase 2 below is not yet audited or ticked |
| Other crates | Empty `lib.rs` |
| Frontend | Phase 1.6 implemented: shadcn/ui, zustand navigation, `ipc.ts` with `IpcError`, project and task screens, 16 Vitest tests including the Add-project flow against a mocked backend. Not yet clicked through in the native app |
| CI + README | Phase 1.7 written (`.github/workflows/ci.yml`, every step passes locally); CI not yet run on GitHub |

### Layout decisions (deviations from the architecture doc)

- [x] Keep Tauri's default layout: `src-tauri/` instead of `apps/desktop/`, and `src/` instead of `frontend/src/`. Moving them costs churn and gains nothing. Update §2 of the architecture doc to match.
- [x] `migrations/` lives at the repo root (decided in Phase 1).
- [x] Add `tempfile` to `[workspace.dependencies]` (listed in the doc, missing from the manifest).

---

## Phase 1 — Desktop foundation

**Deliverable:** a Windows app that registers and inspects local Git projects.

### 1.1 Domain
- [x] Finish `Project` (id, name, root_path, default_branch, created_at) with validation: non-empty name, max length, absolute root path, no `..` segments. Errors map to `DomainError`.
- [x] Unit tests for every `DomainError` variant.
- [x] Commit the current `error.rs` / `lib.rs` work.

### 1.2 Storage
- [x] SQLite connection factory: WAL mode, `foreign_keys = ON`, busy timeout.
- [x] Migration `0001`: `projects` table (UUID PK, unique `root_path`, `created_at`).
- [x] `ProjectRepository` trait lives in `application` (or `domain`); SQLite impl lives in `storage`.
- [x] Repository tests against a temp-file database (use `tempfile`).

### 1.3 Git
- [x] `git` crate wraps the Git CLI behind a trait (so `git2` could replace it later).
- [x] Detect "is this a Git repo?", resolve repo root, read current branch, default branch, HEAD commit, dirty/clean status.
- [x] Tests against throwaway repos created with `tempfile`; cover Windows paths with spaces and non-ASCII.
- [x] Fail cleanly when `git` is not on `PATH`.

### 1.4 Application
- [x] `register_project`, `list_projects`, `get_project` use cases.
- [x] Canonicalize the path, reject non-repos, reject duplicates.
- [x] Single `AppError` type with stable error codes for IPC.

### 1.5 Tauri shell
- [x] `state.rs` (use-case handles built on the DB) and `setup.rs` (create `%LOCALAPPDATA%/Verity`, init tracing, run migrations). Early builds stored the database in the roaming app-data dir; `setup.rs` moves it over once, and never overwrites an existing database.
- [ ] Commands: `project_create`, `project_list`, `project_get` (returns the project plus live branch, HEAD and dirty status, so there is no separate `project_inspect`), `project_pick_folder`. Template `greet` removed. Implemented and registered; tick once the 1.6 UI has invoked them.
- [x] DTOs separate from domain entities, `camelCase` via Serde.
- [x] Structured error DTO `{ code, message, details? }`. `details` carries the path for `path_not_found` and `not_a_repository`.
- [x] Capabilities file locked to least privilege: only `core:default`. The `opener` plugin and the frontend's dialog permission are removed.
- [ ] Folder picker: opened from Rust (`project_pick_folder`), so the frontend has no dialog/fs permission. Implemented and wired into Add project; tick once exercised from the running app.

### 1.6 Frontend
- [ ] Set up shadcn/ui on Tailwind 4 with TanStack Query. Implemented (`components.json`, `src/components/ui/*`, QueryClient in `main.tsx`); `pnpm build` passes. No router: navigation is zustand state (`src/lib/navigation.ts`), which fits the single-window project-then-task flow. Revisit if deep links are needed. Tick once seen in the running app.
- [x] `src/lib/ipc.ts` typed wrapper over `invoke`. Errors normalize to `IpcError` (`toIpcError`); tested with `mockIPC`.
- [x] Decide TS type strategy and wire it up: hand-written `src/lib/types.ts` plus shared fixtures in `contract/` (projects, tasks, errors, command and error-code lists). `cargo test` proves the Rust DTOs match the fixtures; `tsc` (inside `pnpm build`) proves the TS types accept the same fixtures with no missing or extra keys; `src/lib/contract.test.ts` and `src-tauri/src/contract.rs` check the command, error-code and enum lists. Both halves were confirmed to fail when a fixture gains a stray field. Revisit `tauri-specta` in Phase 2 when the DTO count grows.
- [ ] Screens: project list, "Add project" flow, project detail (branch, HEAD, dirty status). Implemented; the Add project flow has component tests against a mocked backend (success, cancel, not-a-repository error). Tick once clicked through in the running app (see 1.5).
- [x] Project detail shows live branch, HEAD and dirty status through `project_get` (`ProjectService::status`), with a `statusError` when the folder has moved.

### 1.7 Tooling
- [ ] CI (GitHub Actions, `windows-latest`): `cargo fmt --check`, `cargo clippy -D warnings`, `cargo test --workspace`, `pnpm build`, `pnpm test`. Written in `.github/workflows/ci.yml`; every step passes locally. `pnpm test` is included because it holds the runtime half of the IPC contract check. Tick once the first run is green on GitHub.
- [x] Replace template `README.md` with setup instructions (see arch doc §11), including how the IPC contract check works.

**Phase 1 done when:** the app launches, you pick a folder, it appears in the list after restart, and a non-Git folder is rejected with a readable error.

---

## Phase 2 — Tasks and acceptance criteria

**Deliverable:** register work before asking an agent to do it.

- [ ] Domain: `Task`, `TaskStatus` (Draft, Active, Completed, Archived), `AcceptanceCriterion`, `VerificationMethod` (Automated, Manual, EvidenceRequired), `CriterionStatus` (Passed, Failed, Unverified, Inconclusive).
- [ ] Domain rules: valid status transitions, task needs a non-empty title, criteria belong to exactly one task, new criteria start `Unverified`.
- [ ] Migration `0002`: `tasks`, `acceptance_criteria` with FKs and indexes on `project_id`, `task_id`.
- [ ] Repositories + tests (create task with N criteria in one transaction).
- [ ] Use cases: create, list, get, update, start, complete.
- [ ] Commands: `task_create`, `task_list`, `task_get`, `task_update`, `task_start`, `task_complete`. Each confirms the task belongs to the given project.
- [ ] Frontend: dashboard (projects, recent tasks), create-task form with dynamic criteria rows, task detail with lifecycle actions.

**Done when:** you can create a task with criteria, restart the app, and see it with the right status.

---

## Phase 3 — Git and agent observation

**Deliverable:** a task has a traceable working session and change set.

### 3.1 Git capture
- [ ] Capture baseline commit when a task starts.
- [ ] Compute changed files and the final diff against the baseline (committed, staged and unstaged, plus untracked).
- [ ] Domain: `AgentSession`, `ChangeSet`, `ChangedFile`. Migration `0003`: `agent_sessions`, `change_sets`, `changed_files`.
- [ ] Worktree lifecycle in `git`: create per task, list, remove, prune. Refuse to delete a worktree with unsaved changes unless told to.

### 3.2 Filesystem observer
- [ ] `notify` watcher with `ignore`-based filtering (`.git`, `node_modules`, `target`, and so on) and debouncing.
- [ ] Event `project:changes_detected` with a changed-file summary.
- [ ] Stop watchers cleanly on project removal and app exit.

### 3.3 Agent adapters
- [ ] `AgentAdapter` trait in `agents`. Pick an async-trait approach (native `async fn` in traits does not support `dyn`; decide between generics, `async-trait`, or enum dispatch).
- [ ] Claude Code adapter: detect running process, working directory, session id where available.
- [ ] OpenCode adapter: same.
- [ ] Manual association fallback: user links a session or worktree to a task by hand.
- [ ] Record attribution confidence: `high` for an isolated worktree, `low` for the current directory.
- [ ] Commands: `agent_session_start`, `agent_session_stop`, `agent_session_list`. Event `agent:session_updated`.

### 3.4 Frontend
- [ ] Live execution screen: session status, detected changes, diff viewer.
- [ ] Surface attribution confidence in the UI so it is never implied to be stronger than it is.

**Done when:** start a task, work in its worktree with an agent, and see a persisted change set tied to that task and session.

---

## Phase 4 — Verification engine

**Deliverable:** independently run project checks and collect evidence. **Security-critical phase.**

### 4.1 Process runner
- [ ] Spawn with explicit argument arrays only. No shell string interpolation (`cmd.exe`/PowerShell).
- [ ] Separate stdout and stderr capture; bounded retained output with a truncation marker.
- [ ] Timeouts and cancellation via `tokio-util` `CancellationToken`.
- [ ] Windows Job Object so cancel/timeout kills the whole child tree.
- [ ] Never elevated. Verify behaviour when launched from an admin shell.
- [ ] Tests: timeout kills grandchildren, cancel mid-output, huge output, non-UTF-8 output, `.cmd`/`.bat` shims (`pnpm`, `npm`) resolve correctly on Windows.

### 4.2 Verification profiles and approval
- [ ] Domain: `VerificationProfile`, command (name, program, args, working dir, timeout).
- [ ] Migration `0004`: profiles, `verification_runs`, `verification_checks`.
- [ ] Approval model: a command must be explicitly approved by the user before first run. Store the approved command hash. Any change re-triggers approval.
- [ ] Never auto-run scripts discovered in a repo. Detection may *suggest* a profile (for example from `package.json` or `Cargo.toml`), and the user must approve it.
- [ ] Commands validated to stay inside the project or approved worktree; canonicalize and reject traversal.

### 4.3 Engine
- [ ] Plan builder: ordered checks (git diff, changed files, typecheck, lint, tests, build, custom).
- [ ] Scheduler runs checks; status machine Queued → Running → Passed / Failed / Skipped / TimedOut.
- [ ] Isolation modes: `worktree` (default) and `current_directory`. Label the current-directory mode as able to interfere with active work. Do not describe worktrees as a sandbox.
- [ ] `verification_start` validates, queues and returns immediately. The work runs in a background task.
- [ ] Persist run and check results as they complete, not only at the end.

### 4.4 Events and commands
- [ ] Commands: `verification_start`, `verification_cancel`, `verification_get`.
- [ ] Events: `started`, `progress`, `check_started`, `check_completed`, `log`, `completed`, `failed`.
- [ ] Batch/throttle `log` events so a noisy build cannot flood IPC.

### 4.5 Frontend
- [ ] Profile editor and first-run approval dialog (show the exact program and args).
- [ ] Verification screen: checks with live status, streaming log pane, cancel button.
- [ ] Reconnect to an in-progress run after a UI reload by reading persisted state, then following events.

**Done when:** run a profile against a task's worktree, watch live logs, cancel one run, time out another, and see all results persisted.

---

## Phase 5 — Evidence and proof reports

**Deliverable:** an evidence-backed report of what passed, failed, or remains unverified.

- [ ] `evidence` crate: write artifacts to `%LOCALAPPDATA%/Verity/evidence/{task}/{run}/`, SHA-256 each file, write `manifest.json`.
- [ ] Migration `0005`: `evidence`, `proof_reports`.
- [ ] Evidence record: id, originating check, timestamp, hash, path, source metadata.
- [ ] Re-verify hashes on read. Surface "artifact changed since capture" clearly. Do not claim hashes prove the original run was trustworthy.
- [ ] Criterion ↔ check mapping (user-defined in the UI; no LLM-decided mapping).
- [ ] Manual review flow: reviewer marks a criterion Passed/Failed with a required note.
- [ ] Verdict logic in `domain`, as pure functions with exhaustive tests:
  - `Verified` only if every required criterion has sufficient evidence and none is Failed, Unverified or Inconclusive.
  - Keep Failed, Unverified and Inconclusive distinct.
  - A green build/test run alone never marks a criterion Passed without a mapping.
- [ ] `reporting`: render report (request, session, change set, checks, evidence, unresolved criteria) to Markdown and JSON. Works fully offline.
- [ ] Commands: `verification_get_report`, `evidence_get`, `report_export`. Export through a save dialog, not a frontend-supplied path.
- [ ] Frontend: proof report screen (criterion-by-criterion, evidence drill-down, export), history of past reports.

**Done when:** an agent that claims success on a task with a failing criterion produces a `NotVerified`/`PartiallyVerified` report that says exactly why, and the report reopens after restart.

---

## Phase 6 — Hardening

- [ ] Recover interrupted runs on startup: mark orphaned Running runs/checks as Interrupted/Failed, kill leftover child processes.
- [ ] Windows edge cases: long paths (>260), spaces, non-ASCII, case-insensitivity, CRLF, locked files, junctions/symlinks in path checks.
- [ ] Large repo and large log handling (watcher limits, diff size caps, streamed hashing).
- [ ] Diagnostics: `tracing` to `%LOCALAPPDATA%/Verity/logs/` with rotation; "copy diagnostics" in Settings.
- [ ] Settings screen: profiles, process permissions, storage location and cleanup.
- [ ] Review Tauri capabilities and CSP; audit every command for path and ownership validation.
- [ ] Packaging: MSI/NSIS installer, code signing, update strategy decision.
- [ ] Clean-machine install test (no dev tools besides Git; confirm WebView2 handling).

---

## MVP definition of done

Mirrors arch doc §12. Check these against the running app, not the code.

- [ ] Register a local Git repository
- [ ] Create a task with explicit acceptance criteria
- [ ] Associate a coding agent session with the task
- [ ] Track changes made during that session
- [ ] Start independent verification
- [ ] Execute configured checks safely
- [ ] View live verification progress and logs
- [ ] See which criteria passed, failed, or remain unverified
- [ ] Inspect the evidence behind each result
- [ ] Export a proof report without internet access
- [ ] Reopen the app and inspect previous reports

---

## Cross-cutting checklist (apply every phase)

- [ ] Every IPC command validates input, checks task↔project ownership, returns a structured error.
- [ ] No frontend access to filesystem, processes or SQLite beyond scoped commands.
- [ ] New SQL goes through a numbered migration; no ad-hoc schema changes.
- [ ] New crate code has unit tests; storage and git code have integration tests on temp dirs.
- [ ] `cargo clippy -D warnings` and `cargo fmt` clean.
- [ ] Core crates still compile with no `tauri` in their dependency tree.

---

## Open decisions

Resolve each before the phase that needs it.

| Decision | Needed by | Options / note |
|---|---|---|
| ~~TS types from Rust schemas, or hand-written + CI contract check~~ | Phase 1 | **Decided (2026-11-28): hand-written + contract check** (`contract/` fixtures, Rust and `tsc` both verify). Revisit generation with `tauri-specta` when Phase 2 multiplies DTOs. |
| Where `migrations/` lives | Phase 1 | Repo root (per doc) vs inside `crates/storage` (keeps the crate self-contained, simpler `sqlx::migrate!`). |
| Repository traits: in `domain` or `application` | Phase 1 | Doc says infrastructure implements interfaces consumed by `application`, so `application` is the likely home. |
| Async trait strategy for `AgentAdapter` and repositories | Phase 1 | `async-trait`, generics, or enum dispatch. |
| ~~Router choice~~ | Phase 1 | **Decided: no router.** Zustand holds the selected project and view (`src/lib/navigation.ts`); TanStack Query holds data. If deep links are ever needed, use `HashRouter`, since the packaged app has no server. |
| Worktree default location | Phase 3 | Inside app-data dir vs sibling of the repo. Affects path-length and cleanup. |
| Agent detection method per agent | Phase 3 | Process inspection vs reading agent session files. Needs a spike on real Claude Code and OpenCode installs. |
| Update/distribution channel | Phase 6 | Affects signing and installer choice. |
| Product name / trademark check | Before public release | Doc flags "Verity" as a working name. |

---

## Suggested first steps

1. ~~Domain, storage, git, application~~ (done through 1.4).
2. Phase 1.6: frontend (shadcn/ui, router, `ipc.ts`, project screens). This also exercises the 1.5 commands.
3. Add CI (1.7) early; it is cheap and protects the rest.
4. Decide TS type strategy before 1.6.
