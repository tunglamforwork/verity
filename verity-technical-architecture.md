# Verity --- Agent Proof of Work

## Technical Architecture & Implementation Blueprint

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
├── apps/
│   └── desktop/
│       ├── src/
│       │   ├── main.rs
│       │   ├── lib.rs
│       │   ├── commands/
│       │   ├── events/
│       │   ├── state.rs
│       │   └── setup.rs
│       ├── capabilities/
│       ├── icons/
│       ├── tauri.conf.json
│       └── Cargo.toml
│
├── crates/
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
├── frontend/
│   └── src/
│       ├── app/
│       ├── components/
│       ├── features/
│       │   ├── projects/
│       │   ├── tasks/
│       │   ├── agents/
│       │   ├── verification/
│       │   ├── evidence/
│       │   └── reports/
│       ├── hooks/
│       ├── lib/
│       ├── stores/
│       └── types/
│
├── migrations/
├── docs/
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
    TASK ||--o{ VERIFICATION_RUN : has
    VERIFICATION_RUN ||--o{ VERIFICATION_CHECK : contains
    VERIFICATION_CHECK ||--o{ EVIDENCE : supported_by
    TASK ||--o{ PROOF_REPORT : generates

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
        datetime started_at
        datetime ended_at
    }
    CHANGE_SET {
        uuid id PK
        uuid session_id FK
        string base_commit
        string head_commit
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
        uuid check_id FK
        string evidence_type
        string storage_path
        string sha256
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
    changed-file metadata.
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
                                      Skipped, TimedOut

  Verification run                    Queued, Running, Completed, Failed,
                                      Cancelled

  Proof report                        Verified, PartiallyVerified,
                                      NotVerified
  -----------------------------------------------------------------------

A report is `Verified` only when every required criterion has sufficient
supporting evidence and none is failed, unverified, or inconclusive.
Keep `Failed`, `Unverified`, and `Inconclusive` distinct.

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

agent_session_start
agent_session_stop
agent_session_list

verification_start
verification_cancel
verification_get
verification_get_report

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

### Events

  Event                            Payload
  -------------------------------- -------------------------------------
  `verification:started`           Run ID and task ID
  `verification:progress`          Run ID, step, completed/total
  `verification:check_started`     Check ID and check name
  `verification:check_completed`   Check ID and result
  `verification:log`               Run ID and output chunk
  `verification:completed`         Run ID and final verdict
  `verification:failed`            Run ID and structured error
  `agent:session_updated`          Session ID and status
  `project:changes_detected`       Project ID and changed-file summary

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

    async fn detect(
        &self,
        project_path: &Path,
    ) -> Result<Vec<DetectedSession>>;

    async fn get_session_info(
        &self,
        session_id: &str,
    ) -> Result<AgentSessionInfo>;
}
```

Initial integrations:

1.  Claude Code
2.  OpenCode

Observe process start/exit, working directory, session identifiers when
available, agent metadata when accessible, and Git changes during the
session.

**Attribution caveat:** File timestamps alone cannot reliably prove
which agent made a change. Prefer one task per isolated Git worktree and
associate that worktree with the task/session. If the user selects the
current directory, label attribution as lower confidence.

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

### Criterion evaluation example

  Criterion                       Result         Evidence
  ------------------------------- -------------- ------------------------
  Password reset endpoint works   Passed         Integration test
  Invalid email is rejected       Failed         Test failure
  UI matches design               Unverified     Manual review required
  Reset email is delivered        Inconclusive   Mocked email service

A successful build or test suite does not automatically prove every
acceptance criterion. For the MVP, combine deterministic checks with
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
-   On Windows, consider Job Objects for child-process lifecycle and
    resource management.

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

Every artifact should include an ID, originating check, timestamp,
SHA-256 hash, storage path, and source metadata. Hashes detect later
changes to stored artifacts; they do not prove that the original command
or environment was trustworthy.

Suggested storage layout:

``` text
%LOCALAPPDATA%/
└── Verity/
    ├── database/
    │   └── app.db
    ├── evidence/
    │   └── {task-id}/
    │       └── {verification-run-id}/
    │           ├── git-diff.patch
    │           ├── test-output.log
    │           ├── build-output.log
    │           └── manifest.json
    └── logs/
```

------------------------------------------------------------------------

## 8. Frontend architecture

Use feature-oriented React modules:

``` text
frontend/src/
├── app/
│   ├── App.tsx
│   ├── router.tsx
│   └── providers.tsx
├── features/
│   ├── projects/
│   ├── tasks/
│   ├── agents/
│   ├── verification/
│   ├── evidence/
│   └── reports/
├── components/
│   ├── ui/
│   ├── layout/
│   └── shared/
├── stores/
├── lib/
├── types/
└── hooks/
```

### Main screens

1.  **Dashboard:** projects, recent tasks, verification outcomes.
2.  **Project details:** repository status, agent sessions, task
    history.
3.  **Create task:** task description and acceptance criteria.
4.  **Live execution:** agent session, detected changes, activity.
5.  **Verification:** checks, progress, logs, results.
6.  **Proof report:** criterion-by-criterion evidence.
7.  **Settings:** verification profiles, process permissions, storage.

Use Zustand for ephemeral UI state and TanStack Query for persisted
backend data. SQLite remains the source of truth for application data.

------------------------------------------------------------------------

## 9. Implementation sequence

Build vertically: each phase should produce a usable workflow.

### Phase 1 --- Desktop foundation

-   Initialize Tauri 2 + React + TypeScript.
-   Set up Cargo workspace and crate boundaries.
-   Add SQLite and migrations.
-   Implement project registration.
-   Detect Git repositories and read basic status.
-   Implement typed IPC commands.

**Deliverable:** A Windows desktop app that can register and inspect
local Git projects.

### Phase 2 --- Tasks and acceptance criteria

-   Implement Project and Task repositories.
-   Create tasks with acceptance criteria.
-   Implement task lifecycle.
-   Build dashboard and task detail screens.
-   Persist all data locally.

**Deliverable:** Developers can register work before asking an agent to
implement it.

### Phase 3 --- Git and agent observation

-   Capture Git baselines.
-   Track changed files and diffs.
-   Add filesystem watcher.
-   Implement Claude Code and OpenCode detection.
-   Associate sessions with tasks.
-   Add worktree creation and cleanup.

**Deliverable:** A task has a traceable working session and change set.

### Phase 4 --- Verification engine

-   Implement verification profiles.
-   Implement process runner.
-   Add typecheck, lint, test, and build checks.
-   Stream output through Tauri events.
-   Implement cancellation and timeouts.
-   Persist verification results.

**Deliverable:** Independently execute project checks and collect
evidence.

### Phase 5 --- Proof reports

-   Map checks to acceptance criteria.
-   Support manual criterion review.
-   Calculate final verdicts.
-   Persist evidence and SHA-256 hashes.
-   Generate proof reports.
-   Export reports as Markdown and JSON.

**Deliverable:** An evidence-backed report explaining what passed,
failed, or remains unverified.

### Phase 6 --- Product hardening

-   Process permissions and safety controls.
-   Recover interrupted verification runs.
-   Test Windows path and process edge cases.
-   Handle large repositories and output logs.
-   Add diagnostics and structured logging.
-   Package and sign Windows installers.

**Deliverable:** A stable Windows MVP ready for external users.

### Priority matrix

  Priority   Capability                                Target
  ---------- ----------------------------------------- --------
  P0         Project and task management               MVP
  P0         Acceptance criteria                       MVP
  P0         Git change tracking                       MVP
  P0         Verification profiles                     MVP
  P0         Safe process execution                    MVP
  P0         Evidence collection                       MVP
  P0         Proof reports                             MVP
  P1         Claude Code integration                   MVP
  P1         OpenCode integration                      MVP
  P1         Git worktree isolation                    MVP
  P2         Additional agent integrations             Later
  P2         AI-assisted requirement mapping           Later
  P2         Visual UI verification                    Later
  P3         Cloud synchronization and collaboration   Later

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

-   [ ] Register a local Git repository.
-   [ ] Create a task with explicit acceptance criteria.
-   [ ] Associate a coding agent session with the task.
-   [ ] Track changes made during that session.
-   [ ] Start independent verification.
-   [ ] Execute configured checks safely.
-   [ ] View live verification progress and logs.
-   [ ] See which criteria passed, failed, or remain unverified.
-   [ ] Inspect the evidence behind each result.
-   [ ] Export a proof report without internet access.
-   [ ] Reopen the app and inspect previous reports.

## Final recommendation

Build the first usable version around one complete workflow:

**Register Project → Create Task → Capture Changes → Run Verification →
Generate Proof Report**

Do not start with sophisticated agent integrations or AI requirement
analysis. The strongest proof of product value is a reliable report that
catches an agent claiming success when the actual requirements were not
met.
