# Verity --- Agent Proof of Work

## Technical Architecture

This is the source of truth for *what* Verity is and *why*: design, domain model, IPC contracts and security boundaries. It does not track progress. For what is built and what is next, see [implementation-plan.md](implementation-plan.md). If the implementation contradicts this document, update this document in the same pull request.

**Product promise:** Don't trust the claim. Verify the work.

**Initial release:** Windows desktop · Tauri 2 · Rust · React ·
Local-first

------------------------------------------------------------------------

## 1. Product and architecture decisions

  -----------------------------------------------------------------------
  Area                                Decision
  ----------------------------------- -----------------------------------
  Product name                        Verity (working name; check domain
                                      and trademark availability)

  Desktop framework                   Tauri 2

  Backend                             Rust

  Frontend                            React 19 + TypeScript

  Build tooling                       Vite

  Styling                             Tailwind CSS + shadcn/ui

  Frontend state                      Zustand + TanStack Query

  Persistence                         SQLite

  Async runtime                       Tokio

  Git integration                     Git CLI

  Filesystem monitoring               `notify`

  IPC                                 Tauri commands and events

  Execution model                     Local-first; no cloud dependency

  Initial platform                    Windows 10/11
  -----------------------------------------------------------------------

The Rust backend owns filesystem access, Git operations, process
execution, verification, evidence collection, and persistence. React is
the presentation layer. Keep the core Rust crates independent of Tauri
so they can later power a CLI, daemon, or CI integration.

### High-level architecture

``` text
React Desktop UI
  |
  | Tauri IPC: commands + events
  v
Tauri Application (Rust)
  |
  +-- Application orchestration
  +-- Task and criteria management
  +-- Agent adapters
  +-- Git observer
  +-- Filesystem observer
  +-- Verification engine
  +-- Process runner
  +-- Evidence collector
  +-- Report generator
  +-- SQLite repositories
  |
  +--> Local Git repositories / worktrees
  +--> Local processes and test commands
  +--> App-owned SQLite database and evidence files
```

No Axum server is needed for the initial desktop-only release. Use Tauri
IPC directly.

------------------------------------------------------------------------

## 2. Repository and Cargo workspace

``` text
verity/
├── src-tauri/              Tauri shell (Rust)
│   ├── src/
│   │   ├── main.rs
│   │   ├── lib.rs          command registration
│   │   ├── ipc.rs          commands, DTOs, error DTO
│   │   ├── state.rs        use-case handles built on the DB
│   │   ├── setup.rs        data dir, tracing, migrations
│   │   └── contract.rs     IPC contract tests
│   ├── capabilities/
│   ├── icons/
│   ├── tauri.conf.json
│   └── Cargo.toml
│
├── crates/                 Rust core, independent of Tauri
│   ├── domain/
│   ├── application/
│   ├── storage/
│   ├── git/
│   ├── filesystem/
│   ├── agents/
│   ├── process_runner/
│   ├── verification/
│   ├── evidence/
│   └── reporting/
│
├── src/                    React frontend
│   ├── components/ui/      shadcn/ui primitives
│   ├── features/           one folder per feature
│   │   ├── projects/
│   │   ├── tasks/
│   │   └── ...             agents, verification, evidence, reports as they are built
│   ├── lib/                ipc.ts, types.ts, navigation.ts
│   └── test/
│
├── contract/               IPC contract fixtures shared by Rust and TypeScript
├── migrations/             numbered SQLite migrations
├── docs/                   architecture, development guide, implementation plan
├── Cargo.toml
└── README.md
```

### Rust crate responsibilities

  -----------------------------------------------------------------------
  Crate                               Responsibility
  ----------------------------------- -----------------------------------
  `domain`                            Entities, value objects, enums,
                                      domain rules. No infrastructure
                                      dependencies.

  `application`                       Use cases and orchestration;
                                      coordinates domain and
                                      infrastructure.

  `storage`                           SQLite connection, migrations,
                                      repositories, persistence.

  `git`                               Git status, diffs, commits,
                                      branches, worktree lifecycle.

  `filesystem`                        File watching, change detection,
                                      debouncing, metadata snapshots.

  `agents`                            Agent detection and adapters for
                                      supported coding agents.

  `process_runner`                    Safe process execution,
                                      cancellation, timeouts, output
                                      streaming.

  `verification`                      Verification plans, check
                                      scheduling, result evaluation.

  `evidence`                          Collects and stores logs, test
                                      results, diffs, hashes, and
                                      artifacts.

  `reporting`                         Generates proof reports and export
                                      formats.
  -----------------------------------------------------------------------

**Dependency rule:** `domain` must not depend on Tauri, SQLite, Tokio,
or OS APIs. Infrastructure crates implement interfaces consumed by
`application`.

### Recommended dependencies

  Dependency                        Purpose
  --------------------------------- --------------------------------------------
  `tauri`                           Desktop shell and IPC
  `tokio`                           Async runtime and background tasks
  `serde`, `serde_json`             Serialization
  `thiserror`                       Typed errors
  `anyhow`                          Error context at application boundaries
  `sqlx`                            Async SQLite access and migrations
  `uuid`                            Entity identifiers
  `chrono`                          Timestamps
  `notify`                          Filesystem watcher
  `ignore`                          Ignore rules and repository file filtering
  `tracing`, `tracing-subscriber`   Structured logging
  `tokio-util`                      Cancellation tokens
  `sha2`                            Evidence hashes
  `tempfile`                        Temporary directories in tests
  `windows`                         Windows-specific APIs when required

Use Git CLI initially rather than `git2`. Wrap Git operations behind the
`git` crate so the implementation can be replaced later. Pin compatible
dependency versions in `Cargo.lock`.

------------------------------------------------------------------------

## 3. Domain model

The core model preserves the relationship between the developer's
request, the agent session, resulting changes, verification checks, and
supporting evidence.

### Entity relationships

``` mermaid
erDiagram
    PROJECT ||--o{ TASK : contains
    TASK ||--o{ ACCEPTANCE_CRITERION : defines
    TASK ||--o{ AGENT_SESSION : tracks
    AGENT_SESSION ||--o{ CHANGE_SET : produces
    CHANGE_SET ||--o{ CHANGED_FILE : lists
    TASK ||--o{ VERIFICATION_RUN : has
    VERIFICATION_RUN ||--o{ VERIFICATION_CHECK : contains
    VERIFICATION_CHECK ||--o{ EVIDENCE : supported_by
    CHANGE_SET ||--o| EVIDENCE : "patch kept as"
    VERIFICATION_RUN ||--o| EVIDENCE : "manifest kept as"
    TASK ||--o{ PROOF_REPORT : generates
    ACCEPTANCE_CRITERION ||--o{ CRITERION_CHECK : "supported by"
    CRITERION_CHECK }o--o| PROFILE_COMMAND : names
    VERIFICATION_RUN ||--o{ CRITERION_REVIEW : has
    ACCEPTANCE_CRITERION ||--o{ CRITERION_REVIEW : "decided by"

    PROJECT {
        uuid id PK
        string name
        string root_path
        datetime created_at
    }
    TASK {
        uuid id PK
        uuid project_id FK
        string title
        text description
        string status
        string baseline_commit
        bool baseline_dirty
    }
    ACCEPTANCE_CRITERION {
        uuid id PK
        uuid task_id FK
        text description
        string verification_method
        string status
    }
    AGENT_SESSION {
        uuid id PK
        uuid task_id FK
        string agent_type
        string working_directory
        string external_id
        string status
        string attribution
        string origin
        int pid
        datetime started_at
        datetime ended_at
    }
    CHANGE_SET {
        uuid id PK
        uuid session_id FK
        string base_commit
        string snapshot_tree
        datetime captured_at
    }
    CHANGED_FILE {
        uuid change_set_id FK
        string path
        string old_path
        string kind
        int additions
        int deletions
    }
    VERIFICATION_RUN {
        uuid id PK
        uuid task_id FK
        string status
        datetime started_at
        datetime finished_at
    }
    VERIFICATION_CHECK {
        uuid id PK
        uuid run_id FK
        string check_type
        string status
    }
    EVIDENCE {
        uuid id PK
        uuid task_id FK
        uuid run_id FK
        uuid check_id FK
        uuid change_set_id FK
        string kind
        string storage_path
        string sha256
        int size_bytes
        json metadata
        datetime captured_at
    }
    CRITERION_CHECK {
        uuid criterion_id FK
        uuid command_id FK
        string builtin
        int position
    }
    CRITERION_REVIEW {
        uuid id PK
        uuid run_id FK
        uuid criterion_id FK
        string outcome
        text note
        text criterion_description
        string verification_method
        datetime reviewed_at
    }
    PROOF_REPORT {
        uuid id PK
        uuid task_id FK
        string verdict
        datetime created_at
    }
```

### Core entities

-   **Project:** local repository, root path, default branch, creation
    metadata.
-   **Task:** title, description, project reference, lifecycle status.
-   **AcceptanceCriterion:** a specific outcome to evaluate, with a
    verification method.
-   **AgentSession:** agent type, task association, working directory,
    start/end times, session status.
-   **ChangeSet:** baseline and resulting Git references plus
    changed-file metadata. See "Baselines and change sets" below.
-   **VerificationRun:** one independent attempt to verify a task.
-   **VerificationCheck:** a single command or review step within a run.
-   **Evidence:** durable reference to output, diff, log, screenshot, or
    other supporting artifact.
-   **ProofReport:** final verdict and references to criteria, checks,
    and evidence.

Illustrative Rust types:

``` rust
pub struct Project {
    pub id: Uuid,
    pub name: String,
    pub root_path: PathBuf,
    pub default_branch: Option<String>,
    pub created_at: DateTime<Utc>,
}

pub struct Task {
    pub id: Uuid,
    pub project_id: Uuid,
    pub title: String,
    pub description: String,
    pub status: TaskStatus,
    pub created_at: DateTime<Utc>,
}

pub struct AcceptanceCriterion {
    pub id: Uuid,
    pub task_id: Uuid,
    pub description: String,
    pub verification_method: VerificationMethod,
    pub status: CriterionStatus,
}

pub enum VerificationMethod {
    Automated,
    Manual,
    EvidenceRequired,
}
```

### Baselines and change sets

-   **Baseline.** Starting a task records the project's HEAD commit (or
    none, for a repository with no commits) and whether the work tree
    was already dirty. Starting fails if the repository cannot be read.
    A dirty baseline means uncommitted changes that predate the task
    will appear in its change sets; the UI must say so rather than
    attribute them to the agent.
-   **Capture.** A change set is a point-in-time capture of a session's
    working directory against the task's baseline. It covers committed,
    staged, unstaged and untracked (non-ignored) changes: Verity stages
    the whole work tree into a *temporary copy* of the index (the user's
    index is never touched), writes it as a Git tree, and diffs the
    baseline against that tree. The tree id is stored as
    `snapshot_tree`, so the exact patch can be rebuilt later even after
    the files change. Each capture is a new, immutable change set.
-   **Side effects.** Capturing writes blob and tree objects into the
    repository's object database, as `git stash` does. Nothing
    references them, so Git's garbage collection may prune them after
    its expiry period. Capture therefore also writes the patch to the
    evidence folder (see "Evidence integrity"); a change set's diff is
    read from that copy while its hash still matches, and rebuilt from
    the tree otherwise. If the patch cannot be stored, the capture is
    not recorded.
-   **Working directory.** A session's working directory must resolve
    to the task's registered repository or to that task's own
    worktree; the work tree's top level is stored. Another task's
    worktree is rejected.
-   **Task worktrees.** A task can have one Git worktree, created on
    request from its baseline commit on a new branch
    `verity/task-<12 hex digits of the task id>`, in
    `%LOCALAPPDATA%/Verity/worktrees/<same digits>`. Removing it refuses
    when it has modified, staged or untracked files unless forced, and
    always keeps the branch, so committed agent work survives. It needs
    a baseline commit, so a task in an empty repository cannot have one.
    A worktree reduces interference with the user's checkout; it is not
    a sandbox.

### Status model

  -----------------------------------------------------------------------
  Entity                              Statuses
  ----------------------------------- -----------------------------------
  Task                                Draft, Active, Completed, Archived

  Agent session                       Running, Completed, Failed,
                                      Interrupted

  Criterion                           Passed, Failed, Unverified,
                                      Inconclusive

  Verification check                  Queued, Running, Passed, Failed,
                                      Skipped, TimedOut, Cancelled

  Verification run                    Queued, Running, Completed, Failed,
                                      Cancelled

  Proof report                        Verified, PartiallyVerified,
                                      NotVerified
  -----------------------------------------------------------------------

A report is `Verified` only when every required criterion has sufficient
supporting evidence and none is failed, unverified, or inconclusive.
Keep `Failed`, `Unverified`, and `Inconclusive` distinct. How a run's
criteria and verdict are worked out is in §6, "Criteria and verdicts".

### Initial SQLite tables

``` text
projects
tasks
acceptance_criteria
agent_sessions
change_sets
changed_files
verification_runs
verification_checks
evidence
criterion_checks
criterion_reviews
proof_reports
```

Use foreign keys, transactions, SQLite WAL mode, and indexes for common
project/task/run lookups.

------------------------------------------------------------------------

## 4. IPC contracts

The frontend must not directly access the filesystem, spawn processes,
or query SQLite. Expose narrowly scoped Tauri commands for requests and
Tauri events for progress.

### Command surface

``` text
project_create
project_list
project_get

task_create
task_list
task_get
task_update
task_start
task_complete
task_archive

worktree_create
worktree_list
worktree_remove

agent_session_detect
agent_session_start
agent_session_stop
agent_session_list

change_set_capture
change_set_list
change_set_diff

profile_list
profile_create
profile_update
profile_delete
profile_approve
profile_suggest

verification_start
verification_cancel
verification_get
verification_list
verification_evaluate
verification_get_report

criterion_checks_list
criterion_checks_set
criterion_review

evidence_get
report_export
```

### Example request and response types

``` typescript
interface CreateTaskRequest {
  projectId: string;
  title: string;
  description: string;
  criteria: Array<{
    description: string;
    verificationMethod:
      | "automated"
      | "manual"
      | "evidence_required";
  }>;
}

interface TaskDto {
  id: string;
  projectId: string;
  title: string;
  description: string;
  status: "draft" | "active" | "completed" | "archived";
  criteria: CriterionDto[];
  createdAt: string;
}

interface StartVerificationRequest {
  taskId: string;
  profileId?: string;
  isolationMode: "worktree" | "current_directory";
}

interface StartVerificationResponse {
  verificationRunId: string;
  status: "queued";
}
```

A verification-start command should validate and queue the run, then
return immediately. The verification work runs in the background.

Live output is batched: at most one `verification:log` event per
100 ms (sooner only when 64 KiB is waiting), and each check streams at
most 2 MiB live before a marker says the rest appears with its saved
output. A UI that reloads mid-run reads the run with `verification_get`
and follows the events from there.

### Events

  Event                            Payload
  -------------------------------- -------------------------------------
  `verification:started`           Run ID and task ID
  `verification:progress`          Run ID, step, completed/total
  `verification:check_started`     Run ID, check ID and check name
  `verification:check_completed`   Run ID, check ID, name, status, exit code, message
  `verification:log`               Run ID and a batch of output chunks (check ID, stream, text)
  `verification:completed`         Run ID, task ID, final status and counts per check result
  `verification:failed`            Run ID, task ID and the reason
  `agent:session_updated`          Session ID, task ID and status
  `project:changes_detected`       Project ID, watched root, changed paths (capped), total, truncated flag

Example:

``` typescript
interface VerificationProgressEvent {
  verificationRunId: string;
  currentStep: string;
  completedSteps: number;
  totalSteps: number;
  message?: string;
}
```

Change events are hints for refreshing views, not evidence. Each project
root and task worktree has one watcher; bursts are debounced, `.git`,
`node_modules`, `target` and similar folders and the root `.gitignore`
are filtered out, and watchers stop before a worktree is deleted and on
app exit. The Git change set remains the record of what changed.

### IPC conventions

1.  Use serializable request and response DTOs.
2.  Use camelCase in TypeScript and Serde's `rename_all = "camelCase"`.
3.  Return structured errors, not arbitrary strings.
4.  Use UUIDs for entity references.
5.  Pass file references instead of large file contents where possible.
6.  Stream logs and progress through events.
7.  Keep DTOs separate from domain entities.
8.  Generate TypeScript types from Rust schemas, or validate a shared
    contract in CI.

Example frontend wrapper:

``` typescript
import { invoke } from "@tauri-apps/api/core";

export const ipc = {
  createTask: (payload: CreateTaskRequest) =>
    invoke<TaskDto>("task_create", { payload }),

  startVerification: (payload: StartVerificationRequest) =>
    invoke<StartVerificationResponse>(
      "verification_start",
      { payload }
    ),

  cancelVerification: (runId: string) =>
    invoke<void>("verification_cancel", { runId }),
};
```

------------------------------------------------------------------------

## 5. Agent integration

Build an adapter architecture rather than embedding agent-specific logic
in the application layer.

``` rust
pub trait AgentAdapter: Send + Sync {
    fn agent_type(&self) -> AgentType;

    /// Every running session of this agent on the machine.
    fn detect(&self) -> impl Future<Output = AgentResult<Vec<DetectedSession>>> + Send;
}

/// Closed set of adapters, dispatched by `match` (native async traits
/// are not object safe).
pub enum Adapter { ClaudeCode(ClaudeCodeAdapter), OpenCode(OpenCodeAdapter) }
```

Adapters report every running session they find; the application
keeps those whose folder resolves to the task's repository or
worktree. Detection is a convenience for linking, never evidence.

-   **Claude Code** writes `<config dir>/sessions/<pid>.json` (pid,
    session id, working directory, start time) while it runs. Verity
    reads it from `%CLAUDE_CONFIG_DIR%`, `~/.claude` and
    `~/.claude-*`, and keeps an entry only when that pid is running and
    started no later than the session, so stale files and reused pids
    are ignored.
-   **OpenCode** keeps no per-process file. Verity scans for `opencode`
    processes and reads their working directory, then looks up the
    session id read-only in OpenCode's database, querying only the
    `session` table's id, folder and update time (the database also
    holds credentials, which Verity never reads).
-   **Manual association** links a folder (default: the task's
    worktree, else the project root) by hand, for any agent.
-   **Process ids** are only ever taken from Verity's own scan. The UI
    may name a detected session by pid, but the pid is looked up again
    before linking. A linked detected session ends (`Completed`, with a
    final change set) when its process is no longer found; that says
    the agent stopped, not that its work is right.
-   **Attribution confidence** is stored on each session: `high` in
    the task's own worktree, `low` in the project's main checkout.

Initial integrations:

1.  Claude Code
2.  OpenCode

Observe process start/exit, working directory, session identifiers when
available, agent metadata when accessible, and Git changes during the
session.

**Attribution caveat:** File timestamps alone cannot reliably prove
which agent made a change. Prefer one task per isolated Git worktree and
associate that worktree with the task/session. If the user selects the
current directory, attribution is recorded as `low`, and the UI must
show it.

------------------------------------------------------------------------

## 6. Verification engine

The engine independently checks the requested outcome. An agent's
completion message is context, not proof.

### Pipeline

``` mermaid
flowchart TD
    A[Task submitted] --> B[Capture baseline]
    B --> C[Capture acceptance criteria]
    C --> D[Associate agent session]
    D --> E[Agent finishes]
    E --> F[Capture final Git diff]
    F --> G[Build verification plan]
    G --> H[Run static checks]
    H --> I[Run project tests]
    I --> J[Collect evidence]
    J --> K[Evaluate criteria]
    K --> L[Generate proof report]
    L --> M[Developer reviews report]
```

### Check types

  Check               Purpose
  ------------------- --------------------------------------
  Git diff            Identify actual modifications
  Changed files       Understand scope of changes
  Typecheck           Detect type errors
  Lint                Detect code quality issues
  Unit tests          Validate behavior
  Integration tests   Validate interactions
  Build               Confirm build success
  Custom command      Project-specific validation
  Manual review       Requirements without automated proof

Do not assume every project uses the same package manager or test
command. Define a project verification profile:

``` typescript
interface VerificationProfile {
  id: string;
  name: string;
  commands: Array<{
    name: string;
    command: string;
    args: string[];
    workingDirectory?: string;
    timeoutSeconds: number;
  }>;
}
```

Commands must be configured or approved by the developer. Do not
silently execute arbitrary scripts discovered in a repository.

-   **Profiles** belong to a project. Each command has a name, a kind
    (typecheck, lint, test, build, custom), a program, an argument array,
    an optional working directory relative to the checkout, and a
    timeout.
-   **Approval.** A command runs only while it is approved as it stands:
    approval stores the SHA-256 of its program, working directory and
    arguments, and the UI approves by sending back the hash it showed next
    to the exact program and arguments. Any change to those needs a new
    approval; a run of a profile with an unapproved command is refused
    before anything starts.
-   **Detection** reads the top-level `package.json` and `Cargo.toml` and
    *suggests* commands. Suggestions are unsaved and unapproved.
-   **Plan.** A run has the built-in Git checks first (**Git diff**, kept
    as the check's output, and **Changed files**, which fails when nothing
    differs from the task baseline), then the profile's commands ordered
    by kind. Each check keeps its own copy of the command it ran.
    Working directories and relative programs are resolved through links
    and junctions and must stay inside the checkout.
-   **Execution.** One run executes at a time; a task has at most one
    queued or running run. Checks run in order and a failing check does
    not stop the run. Each check is saved when it starts and when it
    ends, so a run in progress can always be read back. A run left queued
    or running by a previous session is marked failed at startup.

### Criterion evaluation example

  Criterion                       Result         Evidence
  ------------------------------- -------------- ------------------------
  Password reset endpoint works   Passed         Integration test
  Invalid email is rejected       Failed         Test failure
  UI matches design               Unverified     Manual review required
  Reset email is delivered        Inconclusive   Mocked email service

A successful build or test suite does not automatically prove every
acceptance criterion.

### Criteria and verdicts

-   **Mapping.** The user says which checks support each criterion: a
    profile command of the task's project, or a built-in Git check.
    Nothing infers a mapping. A run's check is matched to a mapped
    command by the command it was planned from (`command_id`). Editing a
    profile keeps its commands' ids, so mappings survive; removing a
    command or a criterion removes its mappings.
-   **Reviews.** For a finished run, a reviewer marks a criterion
    `passed` or `failed` with a required note. Reviews are kept as
    history; the latest per run and criterion counts. A review keeps the
    criterion's text and method, and stops counting if the criterion is
    edited afterwards.
-   **Per criterion** (pure functions in `domain`): every mapped check
    must have run, passed, and its stored evidence must still be intact.
    A mapped check that failed or timed out, or a `failed` review, makes
    the criterion `Failed`; a passed check whose evidence changed since
    capture makes it `Inconclusive`; a mapped check that did not run, or
    a missing mapping or review, leaves it `Unverified`. `automated`
    needs at least one mapped check (a review cannot replace it);
    `manual` needs a `passed` review; `evidence_required` needs both. The
    worst finding wins and every finding is reported as a reason.
-   **Verdict.** Every criterion is required. `Verified` needs a
    completed run with every criterion `Passed`; any `Failed` criterion,
    or none `Passed`, is `NotVerified`; anything else is
    `PartiallyVerified`.
-   Evaluation uses the current mapping and re-hashes the run's
    evidence each time; the proof report (Phase 5.3) will freeze it. For the MVP, combine deterministic checks with
explicit human review. Do not make an LLM the final authority for a
Passed result.

------------------------------------------------------------------------

## 7. Security boundaries

The application executes commands and interacts with potentially
untrusted repositories. Treat repository scripts, agent output, and
user-provided command configurations as untrusted inputs.

### Frontend boundary

React must not have unrestricted access to filesystem APIs, shell
commands, arbitrary paths, or database connections. Expose only narrowly
scoped Tauri commands and configure Tauri capabilities with least
privilege.

### Rust application boundary

-   Validate every IPC request.
-   Canonicalize and validate paths.
-   Confirm task/project ownership relationships.
-   Reject path traversal.
-   Restrict operations to registered projects and approved worktrees.
-   Do not trust frontend-supplied process IDs or arbitrary paths.

### Git boundary

Repositories are untrusted, and so is any value Verity stored and later
hands back to Git.

-   Pass arguments as arrays; never build a command string.
-   Disable repository-configured programs Git would otherwise run:
    `core.fsmonitor=false` on every call, `--no-ext-diff --no-textconv`
    on every diff.
-   Remove `GIT_DIR`, `GIT_WORK_TREE`, `GIT_INDEX_FILE` and the object
    directory variables from Git's environment, so Verity's own
    environment can never point a command at another repository.
-   Accept only full hexadecimal object ids (40 or 64 characters) for
    commits and trees, checked in both `domain` and `git`. A stored
    value can then never be read as an option or a revision expression.
-   Branch names for new worktrees match a conservative pattern
    (ASCII letters, digits, `-_./`; no leading `-`, no `..`), and
    paths follow `--`.
-   Known gap: clean/smudge filter drivers (`filter.<name>.*` in the
    repository's config) can run during `git status` and capture's
    `git add`. Tracked in the plan under Phase 6.4.

### Process runner boundary --- critical

-   Use `std::process::Command` or Tokio process APIs with explicit
    argument arrays.
-   Never interpolate user input into PowerShell or `cmd.exe` command
    strings.
-   Apply execution timeouts and cancellation.
-   Capture stdout and stderr separately.
-   Bound retained output and log sizes.
-   Do not run as administrator.
-   Require explicit approval for new commands.
-   Never silently execute agent-provided instructions.
-   On Windows, every check runs in its own Job Object
    (`KILL_ON_JOB_CLOSE`, no break-away). The child is created suspended
    and resumed only once it is in the job; timeout, cancel, or the main
    process exiting ends the whole tree.
-   Resolve programs to a full path in Verity, never through
    `CreateProcess`'s search: bare names come only from absolute `PATH`
    entries (`.com`, `.exe`, `.bat`, `.cmd`), never from the working
    directory, so a repository cannot plant `npm.cmd` next to its sources.
-   `.bat`/`.cmd` shims (`npm`, `pnpm`) run through `cmd.exe` by
    necessity. Arguments `cmd.exe` would interpret (`% ! " ^ & | < >`,
    line breaks) are refused for them rather than escaped.
-   Refuse to run anything while Verity itself is elevated (or its token
    cannot be read).

### Verification isolation

  -----------------------------------------------------------------------
  Mode                    Behavior                Limitation
  ----------------------- ----------------------- -----------------------
  Current directory       Runs checks in the      Can interfere with
                          user's working          active work
                          directory               

  Git worktree            Runs checks in a        Not a security sandbox
                          separate Git working    
                          tree                    

  Container               Runs checks in a        Requires additional
                          container               setup
  -----------------------------------------------------------------------

Start with Git worktrees. They reduce interference with active changes
but do not prevent scripts from accessing the host or network. Do not
claim full isolation unless enforced by the execution environment.

### Evidence integrity

Every artifact has an ID, its source (a check of a run, the run as a
whole, or a change set), a timestamp, the SHA-256 of its bytes, a
storage path relative to the evidence folder, and source metadata (for a
check: program, argument array, folder, approved command hash, exit
code, stream sizes and whether output was truncated; for a patch: the
base commit and snapshot tree). Hashes detect later changes to stored
artifacts; they do not prove that the original command or environment
was trustworthy, and every `manifest.json` says so.

-   **What is stored.** When a check finishes: the full patch for
    **Git diff** (not the 1 MiB copy kept as the check's output), the
    file list for **Changed files**, and each non-empty output stream
    of a command (the retained output: first and last 512 KiB per
    stream). When a run that started ends: `manifest.json`, listing
    every check, the exact command it ran and the hash of every
    artifact. When a change set is captured: its patch.
-   **Write once.** Files are created new and never replaced; a stored
    path is valid only if it is plain, relative and stays inside the
    evidence folder (checked in `domain`).
-   **Read.** Every read re-hashes the file (streamed) and reports
    `intact`, `changed` (with the hash found) or `missing`. A changed
    or missing artifact is never served as if it were the original.
-   Failing to store a check's evidence is logged and does not change
    the check's result.

Storage layout (`logs/` is planned, see the implementation plan):

``` text
%LOCALAPPDATA%/
└── Verity/
    ├── verity.db            (plus -wal and -shm while open)
    ├── worktrees/
    │   └── {12 hex digits of task id}/
    ├── evidence/
    │   └── {task-id}/
    │       ├── {verification-run-id}/
    │       │   ├── 01-git-diff.patch
    │       │   ├── 02-changed-files.txt
    │       │   ├── 03-cargo-test.stdout.log    (NN = check position,
    │       │   ├── 03-cargo-test.stderr.log     then the check name)
    │       │   └── manifest.json
    │       └── change-sets/
    │           └── {change-set-id}.patch
    └── logs/
```

------------------------------------------------------------------------

## 8. Frontend architecture

Use feature-oriented React modules:

``` text
src/
├── features/        one folder per feature (projects, tasks, sessions; later
│                    verification, evidence, reports)
├── components/ui/   shadcn/ui primitives
├── lib/             ipc.ts, types.ts, navigation.ts
└── test/
```

There is no router. Navigation is Zustand state (`src/lib/navigation.ts`),
which fits the single-window project-then-task flow. It keeps a Back
history per project, so Back (toolbar, Alt+Left, mouse Back button)
behaves as in Explorer. If deep links are ever needed, use `HashRouter`,
since the packaged app has no server.

The window is a desktop shell, not a web page: a fixed projects sidebar,
a toolbar with Back and a breadcrumb, a content pane that is the only
part that scrolls, and a status bar with the selected repository's live
Git state. Chrome text is not selectable; paths, hashes, descriptions and
diffs are. The theme follows the Windows light/dark setting. Keyboard
shortcuts live in `src/lib/shortcuts.ts`.

Visual rule: a solid status mark is a measured fact; a hatched mark is
something not established (an Unverified or Inconclusive criterion, low
attribution, a dirty baseline). The UI never draws an unproven state as
solid.

### Main screens

1.  **Dashboard:** projects, recent tasks, verification outcomes.
2.  **Project details:** repository status, agent sessions, task
    history.
3.  **Create task:** task description and acceptance criteria.
4.  **Live execution:** the task's *Agent work* tab: its worktree,
    linked agent sessions with their attribution, captures over time,
    changed files and the diff. Watcher events only hint that a new
    capture is due; captures are the record.
5.  **Verification:** the task's *Verification* tab: choose a profile
    and where checks run (task worktree by default; the project folder
    is marked as able to interfere with work in progress), approve any
    new command with its exact program and arguments, then watch checks,
    progress and live output. Above the runs, **Acceptance criteria**
    lists each criterion with its mapped checks (edited in a dialog);
    for the selected finished run it shows each criterion's result with
    its reasons, a **Review** dialog (decision plus required note), and
    the verdict. Check results alone are never shown as a verdict.
    Profiles are edited on their own screen.
6.  **Proof report:** criterion-by-criterion evidence.
7.  **Settings:** verification profiles, process permissions, storage.

Use Zustand for ephemeral UI state and TanStack Query for persisted
backend data. SQLite remains the source of truth for application data.

------------------------------------------------------------------------

## 9. Implementation sequence and priorities

Build vertically: each phase should produce a usable workflow. The phases, their task-level checklists and their completion criteria live in [implementation-plan.md](implementation-plan.md), which is the only place progress is tracked. The priority matrix (P0 to P3) and the list of what is out of scope for the MVP live there too.

The sequence, for orientation:

1.  **Desktop foundation:** Tauri shell, workspace, SQLite, project registration, Git inspection, typed IPC.
2.  **Tasks and acceptance criteria.**
3.  **Git and agent observation:** baselines, diffs, file watching, agent detection, worktrees.
4.  **Verification engine:** profiles, process runner, checks, streamed output.
5.  **Evidence and proof reports.**
6.  **Product hardening.**

------------------------------------------------------------------------

## 10. Architecture principles to preserve

1.  **Verification is independent.** Agent summaries are not evidence.
2.  **Acceptance criteria are central.** The product is about outcomes,
    not token usage or activity analytics.
3.  **LLMs are not the final authority.** They may suggest tests or help
    interpret requirements later, but uncertain results must not become
    Passed.
4.  **Preserve provenance.** Reports explain the request, session,
    changes, checks, evidence, and unresolved criteria.
5.  **Local-first is real.** The app works offline and does not require
    an account to verify work.
6.  **Keep the Rust core independent of Tauri.** This enables future
    CLI, daemon, and CI integrations.

------------------------------------------------------------------------

## 11. Windows development environment

-   Rust stable toolchain
-   Node.js 20+
-   pnpm
-   Visual Studio C++ Build Tools
-   WebView2 Runtime
-   Git for Windows

------------------------------------------------------------------------

## 12. MVP definition of done

The checklist is in [implementation-plan.md](implementation-plan.md#mvp-definition-of-done). It is verified against the running app, not the code.

## Final recommendation

Build the first usable version around one complete workflow:

**Register Project → Create Task → Capture Changes → Run Verification →
Generate Proof Report**

Do not start with sophisticated agent integrations or AI requirement
analysis. The strongest proof of product value is a reliable report that
catches an agent claiming success when the actual requirements were not
met.
