# Verity — Implementation Plan

**This file is the only place progress is tracked.** Nothing else in the repo states what is done or what is next. [`architecture.md`](architecture.md) is the source of truth for *what* and *why*; this file is *what to build next and in what order*.

**Target workflow (MVP):** Register Project → Create Task → Capture Changes → Run Verification → Generate Proof Report

---

## How to use and update this file

These rules apply to people and to Claude Code alike.

### Finding the work

1. The **current phase** is the first phase that still has an unticked box.
2. The **next item** is the first unticked box in that phase that has no `Pending` note.
3. Read the matching sections of the architecture doc before you start. The section numbers in the table below say where.

| Phase | Read in `architecture.md` |
|---|---|
| 1 Desktop foundation | §1, §2, §4 |
| 2 Tasks and criteria | §3, §4 |
| 3 Git and agent observation | §5, §7 (isolation) |
| 4 Verification engine | §6, §7 (process runner, isolation) |
| 5 Evidence and proof reports | §3 (status model), §6, §7 (evidence integrity) |
| 6 Hardening | §7, §8 |

### Ticking boxes

- **Tick in the same pull request that delivers the work**, not afterwards. Do it before you finish the task: run the checks in [`development.md`](development.md#checks) first, then tick.
- A box means: the code exists, it has tests (unit or integration, as the cross-cutting rules require), and the checks pass. For UI items it also means the screen was run in the app (`pnpm tauri dev`). Component tests alone are not enough for a UI box.
- **Never tick a stub, a skeleton, or something you did not run.** A crate with an empty `lib.rs` is not done.
- **Partly done?** Leave the box unticked and append `**Pending:** <the exact condition that unlocks the tick>`. Example: `**Pending:** run in the native app.` Remove the note and tick the box when the condition is met. If the item is really two things, split it into two boxes.
- **Scope changed?** Edit the item's text to say what was actually built (and why, if it differs from the plan) before ticking it. The text must stay true.
- **Found new work?** Add a box in the right section. Do not keep a TODO list anywhere else.
- A phase is finished when every box in it is ticked and its **Done when** line holds. The **MVP definition of done** at the bottom is checked only against the running app.
- If the implementation contradicts the architecture doc, fix the architecture doc in the same pull request.

### Where each fact lives

| Fact | Home | Everywhere else |
|---|---|---|
| What is done, what is next, priorities, scope limits | this file | links here; no status copied |
| Design, domain model, IPC, security rules | `architecture.md` | links there |
| Setup, checks, conventions, workflow | `development.md` | links there |
| Open decisions and their outcomes | **Decisions** below | links here |

---

## Layout decisions (deviations from the architecture doc)

- [x] Keep Tauri's default layout: `src-tauri/` instead of `apps/desktop/`, and `src/` instead of `frontend/src/`. Moving them costs churn and gains nothing. The architecture doc (§2) now matches.
- [x] `migrations/` lives at the repo root.
- [x] Add `tempfile` to `[workspace.dependencies]` (listed in the doc, was missing from the manifest).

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
- [x] The project repository port (`ProjectStore`) lives in `application`; the SQLite implementation lives in `storage`.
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
- [x] Commands: `project_create`, `project_list`, `project_get` (returns the project plus live branch, HEAD and dirty status, so there is no separate `project_inspect`), `project_pick_folder`. Template `greet` removed. Implemented, registered, and invoked successfully from the running app.
- [x] DTOs separate from domain entities, `camelCase` via Serde.
- [x] Structured error DTO `{ code, message, details? }`. `details` carries the path for `path_not_found` and `not_a_repository`.
- [x] Capabilities file locked to least privilege: only `core:default`. The `opener` plugin and the frontend's dialog permission are removed.
- [x] Folder picker: opened from Rust (`project_pick_folder`), so the frontend has no dialog/fs permission. Wired into Add project and exercised from the running app.

### 1.6 Frontend
- [x] Set up shadcn/ui on Tailwind 4 with TanStack Query (`components.json`, `src/components/ui/*`, QueryClient in `main.tsx`). `pnpm build` passes. No router: navigation is zustand state (`src/lib/navigation.ts`), which fits the single-window project-then-task flow. Confirmed in the running app.
- [x] `src/lib/ipc.ts` typed wrapper over `invoke`. Errors normalize to `IpcError` (`toIpcError`); tested with `mockIPC`.
- [x] TS type strategy: hand-written `src/lib/types.ts` plus shared fixtures in `contract/` (projects, tasks, errors, command and error-code lists). `cargo test` proves the Rust DTOs match the fixtures; `tsc` (inside `pnpm build`) proves the TS types accept the same fixtures with no missing or extra keys; `src/lib/contract.test.ts` and `src-tauri/src/contract.rs` check the command, error-code and enum lists. Both halves were confirmed to fail when a fixture gains a stray field. Revisit `tauri-specta` when the DTO count grows (see Decisions).
- [x] Screens: project list, "Add project" flow, project detail (branch, HEAD, dirty status). Implemented; the Add project flow has component tests against a mocked backend (success, cancel, not-a-repository error), and was clicked through in the running app.
- [x] Project detail shows live branch, HEAD and dirty status through `project_get` (`ProjectService::status`), with a `statusError` when the folder has moved.

### 1.7 Tooling
- [x] CI (GitHub Actions, `windows-latest`): `cargo fmt --check`, `cargo clippy -D warnings`, `cargo test --workspace`, `pnpm build`, `pnpm test`, in `.github/workflows/ci.yml`. `pnpm test` is included because it holds the runtime half of the IPC contract check. First green run: #7, which fixed the git tests that broke because the runner's `%TEMP%` is an 8.3 short path (tests compare canonicalized paths).
- [x] Replace template `README.md` with setup instructions (see arch doc §11), including how the IPC contract check works.

**Done when:** the app launches, you pick a folder, it appears in the list after restart, and a non-Git folder is rejected with a readable error.

---

## Phase 2 — Tasks and acceptance criteria

**Deliverable:** register work before asking an agent to do it.

### 2.1 Domain
- [x] `Task`, `TaskStatus` (Draft, Active, Completed, Archived), `AcceptanceCriterion`, `VerificationMethod` (Automated, Manual, EvidenceRequired), `CriterionStatus` (Passed, Failed, Unverified, Inconclusive) in `crates/domain`.
- [x] Domain rules, with tests: valid status transitions, task needs a non-empty title, criteria belong to exactly one task, new criteria start `Unverified`, a task cannot start without criteria, an active task cannot lose all its criteria, editing a criterion resets its status, completed and archived tasks are read-only.

### 2.2 Storage
- [x] Migration `0002`: `tasks`, `acceptance_criteria` with FKs and indexes on `project_id`, `task_id`.
- [x] `TaskRepository` + tests, including create task with N criteria in one transaction, edits that keep criterion ids and order, and a corrupt status reported rather than panicked on.

### 2.3 Application
- [x] `TaskService` use cases: create, list, get, update, start, complete. Also `archive`, which the plan did not list but the status model needs.

### 2.4 Tauri commands
- [x] Commands `task_create`, `task_list`, `task_get`, `task_update`, `task_start`, `task_complete`, plus `task_archive`; DTOs and fixtures are covered by the IPC contract check. Task commands take a task id and the project is derived from the task, so there is no project/task pair to mismatch; `task_create` and `task_list` reject an unknown project.

### 2.5 Frontend
- [x] Dashboard (projects, recent tasks), create-task form with dynamic criteria rows, task detail with lifecycle actions. Implemented in `src/features/tasks/`; the create-task form has component tests (`TaskForm.test.tsx`: order, blank rows, Ctrl+Enter, backend error, pasted lists). The verification method uses the shadcn `Select`, and pasting a numbered, bulleted or one-per-line list into a criterion splits it into rows (`splitCriteria.ts`; wrapped lines are joined, list markers stripped). **Pending:** run in the native app.

**Done when:** you can create a task with criteria, restart the app, and see it with the right status. **Pending:** check this in the running app.

---

## Phase 3 — Git and agent observation

**Deliverable:** a task has a traceable working session and change set.

### 3.1 Git capture
- [x] Capture baseline commit when a task starts. `task_start` records HEAD (none for a repository without commits) plus whether the work tree was already dirty, and fails if the repository cannot be read. Exposed as `TaskDto.baseline`.
- [x] Compute changed files and the final diff against the baseline (committed, staged and unstaged, plus untracked). `GitInspector::snapshot` stages the work tree into a temporary index copy, writes a tree, and diffs the baseline against it (name-status plus numstat, renames detected); `GitInspector::diff` rebuilds the patch from the stored tree. Object ids are validated before reaching Git, and the inherited `GIT_*` repository variables are scrubbed.
- [x] Domain: `AgentSession`, `ChangeSet`, `ChangedFile` (plus `Baseline`, `AgentType`, `SessionStatus`). Migration `0003`: `agent_sessions`, `change_sets`, `changed_files`, and `baseline_commit`/`baseline_dirty` on `tasks`. `SessionRepository`, `ChangeSetRepository` and `SessionService` (start, finish, list, capture, list change sets, diff) exist and are tested; their IPC commands are the 3.3 commands item.
- [x] Worktree lifecycle in `git`: create per task, list, remove, prune. Refuse to delete a worktree with unsaved changes unless told to. `GitWorktrees` (`worktree_add`, `worktree_list`, `worktree_remove`, `worktree_prune`) on `GitCli`; removal refuses modified, staged or untracked files with `WorktreeDirty` unless forced, never touches the main work tree, and keeps the branch. Branch names are checked before reaching Git. `worktree_add` has its own 10 minute limit (a big checkout outlasts the 30 s default) and, when it fails or times out, removes the half-made folder, its Git record and the new branch (never a branch that already existed), so no worktree is left that Verity has no record of. `TaskWorktree` (domain), migration `0004` (`task_worktrees`, one per task), `WorktreeRepository` and `WorktreeService` (create from the task's baseline commit under `%LOCALAPPDATA%/Verity/worktrees/<12 hex of task id>` on branch `verity/task-<same>`, list with a `missing` flag, remove). A session may now work in its task's worktree, and in no other task's. Commands `worktree_create`, `worktree_list`, `worktree_remove` (error codes `worktree_dirty`, `worktree_not_found`).

### 3.2 Filesystem observer
- [x] `notify` watcher with `ignore`-based filtering (`.git`, `node_modules`, `target`, and so on) and debouncing. `verity-filesystem`: `Watcher` (recursive, bounded event buffer, summary after 400 ms of quiet or at most 2 s into a burst, at most 200 paths with `truncated` set beyond that or when events were dropped), `PathFilter` (fixed directory names at any depth plus the root `.gitignore`, reloaded when it changes; nested `.gitignore` files are not read) and `WatcherRegistry`. Tested against real temp folders.
- [x] Event `project:changes_detected` with a changed-file summary (`projectId`, `root`, `paths`, `totalChanged`, `truncated`; fixture `contract/events.json`, TS `events.onChangesDetected`). Every project root and task worktree is watched from startup, new projects and worktrees when created. Seen firing in the running app.
- [x] Stop watchers cleanly on app exit (`RunEvent::Exit` stops and awaits every watcher; seen in the running app), and before a task worktree is deleted.
- [ ] Stop a project's watchers when the project is removed. **Pending:** a project removal command; it should call `Watchers::stop_where(|k| k.project_id == id)`, which is tested.

### 3.3 Agent adapters
- [x] `AgentAdapter` trait in `agents`. Pick an async-trait approach first (native `async fn` in traits does not support `dyn`; decide between generics, `async-trait`, or enum dispatch) and record it under Decisions. Enum dispatch (`Adapter`), recorded below. `Agents` implements `SessionDetector`, the seam the application depends on (tests use a fake).
- [x] Claude Code adapter: detect running process, working directory, session id where available. Reads Claude Code's live-session registry (`<config dir>/sessions/<pid>.json`: pid, `sessionId`, `cwd`, `startedAt`) in `%CLAUDE_CONFIG_DIR%`, `~/.claude` and `~/.claude-*`, and keeps an entry only if that pid is running and started no later than the session (guards against stale files and pid reuse). Detected a live session on a real install with `CLAUDE_CONFIG_DIR` unset.
- [x] OpenCode adapter: same. Scans for `opencode` processes and reads their working directory (one session per folder, oldest process wins); the session id is looked up read-only in OpenCode's `opencode.db` (`session.id`, `directory`, `time_updated` only), taking the newest top-level session in that folder active since the process started. Detected a live `opencode serve` process and its folder; the id lookup is tested against a database with the real install's `session` schema.
- [x] Manual association fallback: user links a session or worktree to a task by hand. `agent_session_start` without a `pid` takes an optional `workingDirectory` (default: the task's worktree, else the project root) and `externalId`; the folder must still be the task's repository or worktree.
- [x] Record attribution confidence: `high` for an isolated worktree, `low` for the current directory. Migration `0005` adds `attribution`, `origin` (`detected`/`manual`) and `pid` to `agent_sessions`; older rows read as manual and low.
- [x] Commands: `agent_session_start`, `agent_session_stop`, `agent_session_list`. Event `agent:session_updated`. Also `agent_session_detect` (candidates in the task's folders), and the 3.1 change-set commands `change_set_capture`, `change_set_list`, `change_set_diff`. A detected session is named by pid but looked up again in Verity's own scan (`agent_not_detected` otherwise). Stopping captures the final change set (a failed capture is reported, not fatal). Every 5 s the app ends detected sessions whose process exited (`Completed`, with a final capture) and emits the event.

### 3.4 Frontend
- [x] Live execution screen: session status, detected changes, diff viewer. Built as the task's **Agent work** tab (`src/features/sessions/`): the task worktree (create, remove with a second confirmation when it has unsaved changes), Find running agents (`agent_session_detect`) and Link by hand, a session list, and per session its details, Capture changes, End session (completed, failed or interrupted), a timeline of captures, the changed files and a diff viewer (`diff.ts` parses Git's patch; large files render in pages). `agent:session_updated` refreshes the sessions; `project:changes_detected` shows "N files changed since the last capture" until the next capture. Component tests in `AgentWork.test.tsx`, parser tests in `diff.test.ts`. Run in the native app (driven through WebView2's DevTools protocol): worktree created, session linked by hand, the watcher hint shown, a capture taken, the diff of each file shown, the session ended. That run found the content pane growing wider than the window when a path is long (grids with `1fr` tracks size to unbroken text); the task, agent-work, verification and profile screens now use `minmax(0,1fr)` columns, and the pane fits.
- [x] Surface attribution confidence in the UI so it is never implied to be stronger than it is. Every session shows a spelled-out attribution band; low is hatched and amber, and the link dialog and agent scan show the attribution a choice would record before it is made. A test fails if a low-attribution session renders without its warning. Seen in the native app for both a high (worktree) and a low (project folder) session.
- [x] Show the task baseline in task detail, and warn when `baseline.wasDirty`: those uncommitted changes predate the task and will appear in its change sets. On the task's Overview tab, with a test. Seen in the native app for a clean and a dirty start.
- [x] Desktop shell and visual system (not in the original plan; asked for alongside 3.4): fixed projects sidebar, toolbar with Back and a breadcrumb, a status bar with live Git state, Back history in `navigation.ts`, shortcuts (Ctrl+N new task, Alt+Left and the mouse Back button, Esc cancels a form, Ctrl+Enter saves it), the Windows light/dark setting followed live, native fonts (Segoe UI Variable, Cascadia Mono for code data), and the rule that hatching marks anything not established. Window opens at 1280×800, minimum 960×640. Sidebar, toolbar, Back, breadcrumb, status bar and the hatching rule seen in the native app; the shortcuts and the live theme switch were not exercised there (they have no automated test either).

**Done when:** start a task, work in its worktree with an agent, and see a persisted change set tied to that task and session.

---

## Phase 4 — Verification engine

**Deliverable:** independently run project checks and collect evidence. **Security-critical phase.**

### 4.1 Process runner
- [x] Spawn with explicit argument arrays only. No shell string interpolation (`cmd.exe`/PowerShell). `verity-process-runner` resolves every program to a full path itself: a bare name only through absolute `PATH` entries and the `.com/.exe/.bat/.cmd` extensions of `PATHEXT`, never the working directory (a repository cannot plant `npm.cmd`); an explicit relative path against the working directory. `.bat`/`.cmd` shims necessarily run through `cmd.exe`, so on top of the standard library's escaping, arguments containing `% ! " ^ & | < >` or line breaks are refused for them (`UnsafeBatchArgument`). `GIT_DIR` and the other repository variables are removed from the child's environment.
- [x] Separate stdout and stderr capture; bounded retained output with a truncation marker. Each stream is streamed as UTF-8 (a character split across reads is held back, invalid bytes become U+FFFD) and keeps its first and last 512 KiB by default, with a `[… N bytes of output omitted by Verity …]` line between.
- [x] Timeouts and cancellation via `tokio-util` `CancellationToken`.
- [x] Windows Job Object so cancel/timeout kills the whole child tree. The child is created suspended, assigned to a `KILL_ON_JOB_CLOSE` job, then resumed, so it cannot start anything outside the job first. The job is also ended when the main process exits on its own, so nothing a check started outlives it, and if Verity dies Windows ends the tree.
- [ ] Never elevated. Verify behaviour when launched from an admin shell. `ProcessRunner` refuses to start anything while Verity's token is elevated (or cannot be read), with `RunnerError::Elevated`; tested with a fake probe and with the real one. **Pending:** start the app from an admin shell once and confirm a check is refused with that message (needs 4.4/4.5 wiring and an elevated session).
- [x] Tests: timeout kills grandchildren, cancel mid-output, huge output, non-UTF-8 output, `.cmd`/`.bat` shims (`pnpm`, `npm`) resolve correctly on Windows. `crates/process_runner/tests/run.rs`, driving a helper binary (`verity-test-child`); the job and batch-argument tests were confirmed to fail with their control removed. The real `npm`/`pnpm` shims run when installed and are skipped (with a message) otherwise.

### 4.2 Verification profiles and approval
- [x] Domain: `VerificationProfile`, command (name, program, args, working dir, timeout). `ProfileCommand` also has a `CheckKind` (typecheck, lint, test, build, custom; `git_diff` and `changed_files` are built in and cannot be profile commands). Validation: names, at most 32 commands and 100 arguments, no control characters or line breaks, a working directory relative to the checkout without `..`, a relative program path without `..`, a timeout of 1 s to 6 h. Every new `DomainError` variant has a test.
- [x] Migration `0006`: profiles, `verification_runs`, `verification_checks`. Also `profile_commands` (arguments as a JSON array). A check row keeps its own copy of the command it ran (program, arguments, absolute working directory, timeout, hash), so history stays true after the profile changes; a run keeps the profile's name. `ProfileRepository` with tests (round trip, ids kept on edit, names unique per project ignoring case, corrupt rows reported).
- [x] Approval model: a command must be explicitly approved by the user before first run. Store the approved command hash. Any change re-triggers approval. The hash is SHA-256 over the length-prefixed program, working directory and arguments (not the name or timeout). `ProfileService::approve` takes, per command, the hash the user was shown with the exact program and arguments, and refuses all of them (`approval_outdated`) if any changed since. An edit keeps an approval only when the hash is unchanged. `build_plan` refuses a profile with any command not approved as it stands now (`approval_required`, listing the commands), so nothing unapproved is ever started; the test was confirmed to fail with the check removed.
- [x] Never auto-run scripts discovered in a repo. Detection may *suggest* a profile (for example from `package.json` or `Cargo.toml`), and the user must approve it. `verity_verification::suggest` reads only the top-level `package.json` (scripts `typecheck`/`type-check`/`tsc`, `lint`, `test`, `build`, run with the declared or lockfile-detected package manager) and `Cargo.toml` (`cargo check`, `clippy -D warnings`, `test`); `ProfileService::suggest` returns it unsaved and unapproved.
- [x] Commands validated to stay inside the project or approved worktree; canonicalize and reject traversal. `verity_verification::resolve_working_dir` and `check_program` canonicalize the checkout and the target and refuse anything that resolves outside it (tested with a directory junction); `cmd.exe` cannot use `\\?\` paths, so the plain path is what runs. `build_plan` applies both to every command when a run is queued.

### 4.3 Engine
- [x] Plan builder: ordered checks (git diff, changed files, typecheck, lint, tests, build, custom). `verity_verification::build_plan`: the two built-in Git checks, then profile commands sorted by kind (stable within a kind). No profile means only the Git checks. Each check keeps a copy of the exact command, its absolute working directory and the approved hash.
- [x] Scheduler runs checks; status machine Queued → Running → Passed / Failed / Skipped / TimedOut. Plus `Cancelled` for a check stopped mid-run (the architecture's status model now lists it). Runs: Queued → Running → Completed / Failed / Cancelled, and a queued run can be cancelled or fail. `verity_verification::execute` runs checks one after another; a failing check does not stop the run. Built-in checks snapshot the checkout against the task baseline once: **Git diff** passes when the diff can be read and keeps the patch (first 1 MiB) as its output; **Changed files** lists the files and fails when nothing differs from the baseline. Runs execute one at a time across the app (the rest wait `Queued`), and a task has at most one queued or running run.
- [x] Isolation modes: `worktree` (default) and `current_directory`. Label the current-directory mode as able to interfere with active work. Do not describe worktrees as a sandbox. `IsolationMode` in the domain; `worktree` runs in the task's worktree (`worktree_not_found` without one), `current_directory` in the project root. The verification screen defaults to the worktree when the task has one, says it is not a sandbox, and draws the project-folder choice hatched and amber with "can interfere with work in progress".
- [x] `verification_start` validates, queues and returns immediately. The work runs in a background task. `VerificationService::start` checks the task (active or completed), that the profile belongs to the task's project, elevation, approvals and paths, inserts the queued run, and spawns the work; the command returns `{ verificationRunId, status: "queued" }`.
- [x] Persist run and check results as they complete, not only at the end. `RunRepository` writes the run and its checks when queued, each check as it starts and as it finishes (status, exit code, message, retained stdout and stderr with byte counts and a truncation flag), and the run when it starts and ends. `VerificationService::recover` marks runs a previous session left queued or running as failed (their running check as cancelled); see 6.1.

### 4.4 Events and commands
- [x] Commands: `verification_start`, `verification_cancel`, `verification_get`. Also `verification_list` (a task's runs, without output) and the profile commands the screens need: `profile_list`, `profile_create`, `profile_update`, `profile_delete`, `profile_approve`, `profile_suggest` (`src-tauri/src/ipc/verification.rs`). New error codes: `approval_required` (details: `profileId`, `commandIds`), `approval_outdated`, `elevated`, `profile_not_found`, `duplicate_profile`, `run_not_found`. All in the contract fixtures (`contract/verification.json`), checked by both halves; both were confirmed to fail on a stray fixture key.
- [x] Events: `started`, `progress`, `check_started`, `check_completed`, `log`, `completed`, `failed`. As `verification:*`, emitted by `TauriVerificationEvents`; payloads in `contract/events.json`. `completed` carries the final status (`completed` or `cancelled`) and the count of checks per result; there is no verdict until Phase 5.
- [x] Batch/throttle `log` events so a noisy build cannot flood IPC. `LogBatcher`: output is merged per check and stream and sent at most every 100 ms (sooner only for a full 64 KiB batch); each check streams at most 2 MiB live, then one marker line says the saved output follows when the check finishes. Retained output is unaffected.

### 4.5 Frontend
- [x] Profile editor and first-run approval dialog (show the exact program and args). `src/features/verification/`: **Verification profiles** (from the dashboard toolbar) lists profiles and edits name and commands (kind, program, folder, time limit, arguments one per line, so spaces stay inside an argument); **Suggest from repository** fills the editor, unsaved. Each command shows Approved or a hatched Needs approval. The approval dialog lists each unapproved command with its program, every argument as its own bordered token, folder, time limit and hash, says the commands are not sandboxed, and approves with the hashes it showed. Component tests in `Verification.test.tsx`; run in the native app (suggest, add a command, save, approve).
- [x] Verification screen: checks with live status, streaming log pane, cancel button. The task's **Verification** tab: profile and isolation choice, **Run checks** (or **Review and run**, which approves and then starts), runs list, and per run its status, progress strip, checkout, the check list and a log pane (live output while running, stderr in amber; the saved output once finished, with a note when it was truncated). A finished run says its results are not a verdict on the criteria. Run in the native app against a worktree: live output, a 3 s timeout, a failing build, a cancel; no `node` process was left behind.
- [x] Reconnect to an in-progress run after a UI reload by reading persisted state, then following events. The tab reads `verification_list` and `verification_get` and refreshes them on every `verification:*` event. Reloading the window mid-check in the native app showed the running check and its output resumed; output from before the reload appears with the saved output when the check ends.

**Done when:** run a profile against a task's worktree, watch live logs, cancel one run, time out another, and see all results persisted. Held in the native app, including after a restart; only the elevated-launch check in 4.1 is still open.

---

## Phase 5 — Evidence and proof reports

**Deliverable:** an evidence-backed report of what passed, failed, or remains unverified.

### 5.1 Evidence
- [x] `evidence` crate: write artifacts to `%LOCALAPPDATA%/Verity/evidence/{task}/{run}/`, SHA-256 each file, write `manifest.json`. `verity-evidence`: `EvidenceStore` (write-once files, hashed as written, partial files removed, paths checked to stay inside the folder), the layout (`NN-<check name>.stdout.log`/`.stderr.log`, `NN-git-diff.patch`, `NN-changed-files.txt`, `manifest.json`) and `Manifest` (every check, its exact command and approved hash, and every artifact's hash, plus a note that hashes do not prove the run trustworthy). `EvidenceService` stores a check's files as it finishes (the full Git diff patch, not the 1 MiB check output; command output is the retained first and last 512 KiB per stream) and the manifest when a started run ends. A failed write is logged and leaves the check's result alone.
- [x] Migration `0007`: `evidence`. `proof_reports` moved to 5.3: its columns depend on the verdict model, which is not designed yet. `EvidenceRepository` with tests (round trip for every source, unique storage path, missing sources refused, corrupt rows reported).
- [x] Evidence record: id, originating check, timestamp, hash, path, source metadata. `Evidence` in `domain` with `EvidenceSource` (a check of a run, a run's manifest, or a change set), kind, size and string metadata (program, argument array, folder, command hash, exit code, stream sizes, truncation; base commit and snapshot tree for patches). Validation (kind fits source, plain relative path, lowercase SHA-256) has a test per `DomainError` variant.
- [x] Re-verify hashes on read. Do not claim hashes prove the original run was trustworthy. `EvidenceService::get`, `list_for_run` and `list_for_change_set` re-hash every file (streamed in 64 KiB chunks) and return `Integrity::Intact`, `Changed { actual_sha256 }` or `Missing`; `read` returns the bytes with their integrity. Tested by editing and deleting stored files.
- [ ] Surface "artifact changed since capture" clearly in the UI. The criteria section marks a mapped check whose evidence changed ("evidence changed", and the criterion is Inconclusive). **Pending:** per-artifact display with the evidence commands (5.3) and the report screen (5.4); `Integrity::describe` holds the wording.
- [x] Store each change set's patch as evidence. Its `snapshot_tree` is unreferenced in the repository, so Git's garbage collection may eventually prune it. Capture writes the patch to `{task}/change-sets/{change set}.patch` before recording the change set (if it cannot be stored, nothing is recorded). `change_set_diff` serves the stored copy while its hash matches and falls back to Git otherwise. Tested with `git gc --prune=now` removing the tree, and with a forged patch (not served; the test fails with the integrity check removed). Change sets captured before this have no stored patch.

### 5.2 Criteria and verdicts
- [x] Criterion ↔ check mapping (user-defined in the UI; no LLM-decided mapping). Migration `0008`: `criterion_checks` (a criterion maps to profile commands or the built-in Git checks; removing the command or the criterion removes the mapping) and `command_id` on `verification_checks`, so a run's check is matched to the command it was planned from (checks recorded before `0008` match no command). `ProfileRepository::save` now updates kept commands in place instead of deleting and reinserting them, so mappings survive profile edits (the test fails with the old delete-all). `CriteriaService::set_checks` refuses commands outside the task's project and archived tasks. In the Verification tab's **Acceptance criteria** section, each criterion shows its mapped checks and a **Map checks** dialog (built-in checks, then every command by profile). Run in the native app.
- [x] Manual review flow: reviewer marks a criterion Passed/Failed with a required note. `criterion_reviews` is append-only per run and criterion (the latest counts) and copies the criterion's text and method, so a review of a criterion edited afterwards no longer counts (`review_outdated`). Only a finished run can be reviewed. The **Review** dialog keeps **Save review** disabled until a decision and a non-blank note are given. Run in the native app.
- [x] Verdict logic in `domain`, as pure functions with exhaustive tests (`verity_domain::verdict`):
  - `Verified` only if every required criterion has sufficient evidence and none is Failed, Unverified or Inconclusive. Every criterion is required (there is no optional flag). `Verified` also needs a completed run; any failed criterion, or none passed, is `NotVerified`; otherwise `PartiallyVerified`. Tested over every pair of criterion statuses and every finished run status.
  - Keep Failed, Unverified and Inconclusive distinct. Per criterion: a mapped check that failed or timed out, or a `Failed` review, fails it; a passed mapped check whose stored evidence changed since capture makes it Inconclusive; a mapped check that did not run, a missing mapping (`automated`, `evidence_required`) or a missing review (`manual`, `evidence_required`) leaves it Unverified. The worst finding wins, and every finding is listed as a reason.
  - A green build/test run alone never marks a criterion Passed without a mapping. A passing review cannot stand in for a check on an `automated` criterion either. `verification_evaluate` returns each criterion's status, reasons, mapped checks as found in the run (with evidence integrity, re-hashed) and latest review, plus the verdict; the tab shows them for the selected finished run. Checked in the native app: a run with a failing mapped build was **Not verified** with "broken build failed."; after reviews and remapping it read **Verified**.
- [ ] Task overview shows each criterion's result from the latest finished run. The stored `acceptance_criteria.status` is still always `unverified`; the result exists only per run (`verification_evaluate`). **Pending:** decide whether to store the latest result or compute it on read (likely alongside the proof report in 5.3).

### 5.3 Reporting
- [ ] `reporting`: render report (request, session, change set, checks, evidence, unresolved criteria) to Markdown and JSON. Works fully offline.
- [ ] Migration for `proof_reports` (moved from 5.1), shaped by the verdict model in 5.2.
- [ ] Commands: `verification_get_report`, `evidence_get`, `report_export`. Export through a save dialog, not a frontend-supplied path.

### 5.4 Frontend
- [ ] Proof report screen (criterion-by-criterion, evidence drill-down, export), history of past reports.

**Done when:** an agent that claims success on a task with a failing criterion produces a `NotVerified`/`PartiallyVerified` report that says exactly why, and the report reopens after restart.

---

## Phase 6 — Hardening

### 6.1 Reliability
- [ ] Recover interrupted runs on startup: mark orphaned Running runs/checks as Interrupted/Failed, kill leftover child processes. `VerificationService::recover` (tested) marks such runs failed and their running check cancelled; child processes die with Verity through their `KILL_ON_JOB_CLOSE` job (4.1). `setup.rs` calls it at startup. Confirmed in the app: force-closing Verity during a check ended its `node` process at once, and the next start recorded the run as failed ("Verity closed before the run finished"). **Pending:** decide whether runs should say `interrupted` rather than `failed` (the status model has no such run status).
- [ ] Large repo and large log handling (watcher limits, diff size caps, streamed hashing).

### 6.2 Windows edge cases
- [ ] Long paths (>260), spaces, non-ASCII, case-insensitivity, CRLF, locked files, junctions/symlinks in path checks.

### 6.3 Diagnostics and settings
- [ ] Diagnostics: `tracing` to `%LOCALAPPDATA%/Verity/logs/` with rotation; "copy diagnostics" in Settings.
- [ ] Settings screen: profiles, process permissions, storage location and cleanup.

### 6.4 Security review
- [ ] Review Tauri capabilities and CSP; audit every command for path and ownership validation.
- [ ] Repository-configured clean/smudge filter drivers (`filter.<name>.clean`, `.process`) can run during `git status` and change capture (`git add` into the temporary index). Decide how to neutralize them (for example, override every driver named in `.gitattributes` with `-c filter.<name>.clean=cat`) and add a test that fails when the control is removed.

### 6.5 Packaging
- [ ] Packaging: MSI/NSIS installer, code signing, update strategy decision.
- [ ] Clean-machine install test (no dev tools besides Git; confirm WebView2 handling).

**Done when:** the MVP definition of done below holds on a clean machine.

---

## MVP definition of done

Check these against the running app, not the code. This is the only copy of this list.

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

## Definition of done for every pull request

Not tracked with boxes; apply these each time.

- Every IPC command validates input, checks ownership of the entities it touches, and returns a structured error.
- No frontend access to filesystem, processes or SQLite beyond scoped commands.
- New SQL goes through a numbered migration; no ad-hoc schema changes.
- New crate code has unit tests; storage and git code have integration tests on temp dirs.
- `cargo clippy -D warnings` and `cargo fmt` are clean.
- Core crates still compile with no `tauri` in their dependency tree.
- The boxes this work completes are ticked above, and nothing else in the repo restates status.

---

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

---

## Out of scope for the MVP

- **Sophisticated agent integrations and AI requirement analysis.** The strongest proof of value is a reliable report that catches an agent claiming success when the requirements were not met.
- **An LLM as the final authority on `Passed`.** Models may suggest tests or help read requirements later, but uncertain results are never `Passed`.
- **Activity or token analytics.** Verity is about outcomes.
- **Cloud features or accounts.** The app must work fully offline.
- **Claims of sandboxing.** Git worktrees reduce interference with active work but are not a security boundary. Container isolation is a possible later option.
- **Other platforms.** Windows 10/11 first.

---

## Decisions

Open decisions must be resolved before the phase that needs them. When one is decided, move it to the "Decided" table with the outcome.

### Open

| Decision | Needed by | Options / note |
|---|---|---|
| Update/distribution channel | Phase 6 | Affects signing and installer choice. |
| Product name / trademark check | Before public release | "Verity" is a working name. |

### Decided

| Decision | Outcome |
|---|---|
| TS types from Rust schemas, or hand-written + CI contract check | Hand-written + contract check (`contract/` fixtures, Rust and `tsc` both verify). Revisit generation with `tauri-specta` when DTOs multiply. |
| Where `migrations/` lives | Repo root. |
| Async trait strategy for `AgentAdapter` | Enum dispatch: native `async fn` in the trait, and an `Adapter` enum that matches on the closed set of agents. No extra crate, no boxing. The application depends on the `SessionDetector` trait (implemented by `Agents`) as a generic, like `GitInspector`. |
| Agent detection method per agent | Both, per agent, after a spike on real installs. Claude Code: its own session files (`sessions/<pid>.json` gives pid, cwd and session id), confirmed against the live process's start time. OpenCode keeps no per-process file, so: process inspection (`sysinfo`, name and working directory) plus a read-only lookup of the session id in its SQLite database. |
| Worktree default location | Inside the app-data dir: `%LOCALAPPDATA%/Verity/worktrees/<12 hex digits of the task id>`. Verity owns the folder, so cleanup never touches the user's tree, and the path stays short (about 60 characters for a typical profile). A sibling of the repository would be easier to find in an editor but scatters folders the user did not create. |
| Repository traits: in `domain` or `application` | `application` (ports); `storage` and `git` implement them. |
| Router choice | No router. Zustand holds the selected project and view (`src/lib/navigation.ts`); TanStack Query holds data. If deep links are ever needed, use `HashRouter`, since the packaged app has no server. |
