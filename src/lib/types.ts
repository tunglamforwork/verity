// Wire types for the Tauri IPC boundary, written by hand.
//
// They mirror the DTOs in `src-tauri/src/ipc.rs`. Drift is caught two ways,
// both driven by the shared fixtures in `/contract`:
//   - `cargo test` proves the Rust DTOs serialize to exactly those fixtures.
//   - `tsc` (via `contract.check.ts`) proves these types accept the same
//     fixtures, with no missing or extra keys.
// When a DTO changes: update the Rust struct, the fixture, and this file.

/** Registered Git repository. */
export interface ProjectDto {
  id: string;
  name: string;
  /** Absolute, platform-native path. */
  rootPath: string;
  defaultBranch: string | null;
  /** RFC 3339. */
  createdAt: string;
}

/** Live Git state, read from the repository on demand. */
export interface RepoStatusDto {
  /** `null` when HEAD is detached. */
  currentBranch: string | null;
  /** Full commit id; `null` in a repository with no commits yet. */
  headCommit: string | null;
  /** Staged, unstaged or untracked (non-ignored) changes exist. */
  isDirty: boolean;
}

/**
 * A project plus its live Git state. When the folder has moved or is no longer
 * a repository the project is still returned, with `status` null and
 * `statusError` set.
 */
export interface ProjectDetailsDto {
  project: ProjectDto;
  status: RepoStatusDto | null;
  statusError: string | null;
}

export interface CreateProjectRequest {
  /** Any absolute path inside the repository's work tree. */
  path: string;
  /** Defaults to the repository folder's name. */
  name?: string;
}

// Enum values are listed as runtime arrays so the contract test can check the
// fixtures against them (JSON imports widen string literals to `string`).
export const TASK_STATUSES = ["draft", "active", "completed", "archived"] as const;
export const VERIFICATION_METHODS = ["automated", "manual", "evidence_required"] as const;
export const CRITERION_STATUSES = ["passed", "failed", "unverified", "inconclusive"] as const;

export type TaskStatus = (typeof TASK_STATUSES)[number];
export type VerificationMethod = (typeof VERIFICATION_METHODS)[number];
export type CriterionStatus = (typeof CRITERION_STATUSES)[number];

export interface CriterionDto {
  id: string;
  description: string;
  verificationMethod: VerificationMethod;
  status: CriterionStatus;
}

/** The repository state a task's changes are measured against. */
export interface BaselineDto {
  /** HEAD when the task started; `null` if the repository had no commits. */
  commit: string | null;
  /**
   * The work tree already had uncommitted changes when the task started, so
   * change sets may include work that predates the agent. Say so in the UI.
   */
  wasDirty: boolean;
}

export interface TaskDto {
  id: string;
  projectId: string;
  title: string;
  description: string;
  status: TaskStatus;
  /** In display order. */
  criteria: CriterionDto[];
  createdAt: string;
  updatedAt: string;
  startedAt: string | null;
  completedAt: string | null;
  /** Recorded when the task starts; `null` for drafts and for tasks started before baselines existed. */
  baseline: BaselineDto | null;
}

/** `id` is omitted for a new criterion and names an existing one when editing. */
export interface CriterionInput {
  id?: string;
  description: string;
  verificationMethod: VerificationMethod;
}

export interface CreateTaskRequest {
  projectId: string;
  title: string;
  description: string;
  criteria: CriterionInput[];
}

/** Full replacement: `criteria` is the complete desired list in display order. */
export interface UpdateTaskRequest {
  taskId: string;
  title: string;
  description: string;
  criteria: CriterionInput[];
}

/** The Git worktree Verity created for a task: a separate checkout of its baseline. Not a sandbox. */
export interface WorktreeDto {
  taskId: string;
  /** Absolute, platform-native path. */
  path: string;
  /** Created from the task's baseline commit; kept when the worktree is removed. */
  branch: string;
  createdAt: string;
  /** The folder, or Git's record of it, is gone. Removing it cleans up. */
  missing: boolean;
}

export interface RemoveWorktreeRequest {
  taskId: string;
  /** Delete despite uncommitted or untracked changes. Ask the person first. */
  force?: boolean;
}

/** Events the backend emits (see `src-tauri/src/watch.rs`). */
export const EVENTS = [
  "project:changes_detected",
  "agent:session_updated",
  "verification:started",
  "verification:progress",
  "verification:check_started",
  "verification:check_completed",
  "verification:log",
  "verification:completed",
  "verification:failed",
] as const;

export type EventName = (typeof EVENTS)[number];

/**
 * Files changed under a watched folder (a project root or a task worktree).
 * A hint to refresh views, never evidence: change sets come from Git.
 */
export interface ChangesDetectedEvent {
  projectId: string;
  /** The watched folder. */
  root: string;
  /** Relative, `/`-separated, sorted. Capped; see `truncated`. */
  paths: string[];
  /** Distinct changed paths, including any left out of `paths`. */
  totalChanged: number;
  /** Not every change is listed. */
  truncated: boolean;
}

export const AGENT_TYPES = ["claude_code", "open_code", "other"] as const;
export const SESSION_STATUSES = ["running", "completed", "failed", "interrupted"] as const;
export const ATTRIBUTIONS = ["high", "low"] as const;
export const SESSION_ORIGINS = ["detected", "manual"] as const;
export const CHANGE_KINDS = [
  "added",
  "modified",
  "deleted",
  "renamed",
  "copied",
  "type_changed",
] as const;

export type AgentType = (typeof AGENT_TYPES)[number];
export type SessionStatus = (typeof SESSION_STATUSES)[number];
/**
 * `high` only when the session works in the task's own worktree; `low` in
 * the project's main checkout, where other edits mix in. Always show it.
 */
export type AttributionConfidence = (typeof ATTRIBUTIONS)[number];
export type SessionOrigin = (typeof SESSION_ORIGINS)[number];
export type ChangeKind = (typeof CHANGE_KINDS)[number];

/** One stretch of agent work on a task. */
export interface SessionDto {
  id: string;
  taskId: string;
  agentType: AgentType;
  workingDirectory: string;
  /** The agent's own session id, when it exposes one. */
  externalId: string | null;
  status: SessionStatus;
  attribution: AttributionConfidence;
  origin: SessionOrigin;
  /** The agent process, for detected sessions. Informational only. */
  pid: number | null;
  startedAt: string;
  endedAt: string | null;
}

/** A running agent that could be linked to the task. */
export interface SessionCandidateDto {
  agentType: AgentType;
  pid: number;
  workingDirectory: string;
  externalId: string | null;
  startedAt: string | null;
  /** What linking it would record. */
  attribution: AttributionConfidence;
}

/**
 * Link a session: either a detected agent by `pid` alone, or by hand with an
 * optional `workingDirectory` (default: the task's worktree, else the project
 * root) and `externalId`.
 */
export interface StartSessionRequest {
  taskId: string;
  agentType: AgentType;
  pid?: number;
  workingDirectory?: string;
  externalId?: string;
}

export interface StopSessionRequest {
  sessionId: string;
  /** Defaults to `completed`. */
  status?: Exclude<SessionStatus, "running">;
}

export interface ChangedFileDto {
  /** Relative, `/`-separated. */
  path: string;
  /** For renames and copies. */
  oldPath: string | null;
  kind: ChangeKind;
  /** `null` for binary files. */
  additions: number | null;
  deletions: number | null;
}

/** Changes in a session's folder at one moment, measured against the task baseline. */
export interface ChangeSetDto {
  id: string;
  sessionId: string;
  baseCommit: string | null;
  snapshotTree: string;
  capturedAt: string;
  files: ChangedFileDto[];
}

/** A stopped session and its final change set; the stop stands even if the capture failed. */
export interface StoppedSessionDto {
  session: SessionDto;
  finalChangeSet: ChangeSetDto | null;
  captureError: string | null;
}

export interface SessionUpdatedEvent {
  sessionId: string;
  taskId: string;
  status: SessionStatus;
}

/** Error shape every failing command rejects with. */
export interface ErrorDto {
  /** One of {@link ERROR_CODES}; typed loosely because it arrives over the wire. */
  code: string;
  /** Safe to show to a person. */
  message: string;
  /** Structured context for the code, such as the offending `path`. */
  details?: Record<string, unknown>;
}

/** Codes the backend promises (see `From<ApplicationError> for IpcError`). Never rename one. */
export const ERROR_CODES = [
  "agent_not_detected",
  "approval_outdated",
  "approval_required",
  "change_set_not_found",
  "duplicate_profile",
  "duplicate_project",
  "elevated",
  "git_error",
  "git_not_installed",
  "internal",
  "invalid_input",
  "invalid_state",
  "not_a_repository",
  "path_not_found",
  "profile_not_found",
  "project_not_found",
  "run_not_found",
  "session_not_found",
  "storage_error",
  "task_not_found",
  "worktree_dirty",
  "worktree_not_found",
] as const;

export type ErrorCode = (typeof ERROR_CODES)[number];

/** Commands registered in `src-tauri/src/lib.rs`. */
export const COMMANDS = [
  "project_create",
  "project_list",
  "project_get",
  "project_pick_folder",
  "task_create",
  "task_list",
  "task_get",
  "task_update",
  "task_start",
  "task_complete",
  "task_archive",
  "worktree_create",
  "worktree_list",
  "worktree_remove",
  "agent_session_detect",
  "agent_session_start",
  "agent_session_stop",
  "agent_session_list",
  "change_set_capture",
  "change_set_list",
  "change_set_diff",
  "profile_list",
  "profile_create",
  "profile_update",
  "profile_delete",
  "profile_approve",
  "profile_suggest",
  "verification_start",
  "verification_cancel",
  "verification_get",
  "verification_list",
  "criterion_checks_list",
  "criterion_checks_set",
  "criterion_review",
  "verification_evaluate",
] as const;

export type Command = (typeof COMMANDS)[number];

// ---------------------------------------------------------------------------
// Verification profiles and runs
// ---------------------------------------------------------------------------

/** Built-in Git checks first, then profile commands; plans run them in this order. */
export const CHECK_KINDS = [
  "git_diff",
  "changed_files",
  "typecheck",
  "lint",
  "test",
  "build",
  "custom",
] as const;
export const RUN_STATUSES = ["queued", "running", "completed", "failed", "cancelled"] as const;
export const CHECK_STATUSES = [
  "queued",
  "running",
  "passed",
  "failed",
  "skipped",
  "timed_out",
  "cancelled",
] as const;
export const ISOLATION_MODES = ["worktree", "current_directory"] as const;
export const STREAMS = ["stdout", "stderr"] as const;

export type CheckKind = (typeof CHECK_KINDS)[number];
/** What a profile command can be; the Git kinds are built in. */
export type CommandKind = Exclude<CheckKind, "git_diff" | "changed_files">;
export type RunStatus = (typeof RUN_STATUSES)[number];
export type CheckStatus = (typeof CHECK_STATUSES)[number];
/**
 * `worktree`: the task's Git worktree (keeps checks off your checkout; not a
 * sandbox). `current_directory`: the project checkout, where checks can
 * interfere with work in progress.
 */
export type IsolationMode = (typeof ISOLATION_MODES)[number];
export type OutputStream = (typeof STREAMS)[number];

/** A command as the editor sends it. `id` keeps an existing command (and its approval, if unchanged). */
export interface CommandInput {
  id?: string;
  name: string;
  kind: CommandKind;
  /** A name on PATH, an absolute path, or a path relative to the working directory. */
  program: string;
  args: string[];
  /** Relative to the checkout; `null` is its top level. */
  workingDir: string | null;
  timeoutSecs: number;
}

export interface ProfileCommandDto {
  id: string;
  name: string;
  kind: CommandKind;
  program: string;
  args: string[];
  workingDir: string | null;
  timeoutSecs: number;
  /** What approval binds to; send it back with the approval. */
  hash: string;
  /** Approved as it stands now. */
  approved: boolean;
  approvedAt: string | null;
}

export interface ProfileDto {
  id: string;
  projectId: string;
  name: string;
  commands: ProfileCommandDto[];
  createdAt: string;
  updatedAt: string;
}

export interface CreateProfileRequest {
  projectId: string;
  name: string;
  commands: CommandInput[];
}

/** Full replacement of a profile's name and commands. */
export interface UpdateProfileRequest {
  profileId: string;
  name: string;
  commands: CommandInput[];
}

export interface CommandApproval {
  commandId: string;
  /** The hash shown next to the exact program and arguments. */
  hash: string;
}

export interface ApproveProfileRequest {
  profileId: string;
  approvals: CommandApproval[];
}

/** Commands proposed from the repository's manifests; nothing was run to find them. */
export interface SuggestionDto {
  name: string;
  sources: string[];
  commands: CommandInput[];
}

export interface StartVerificationRequest {
  taskId: string;
  /** Without one, only the built-in Git checks run. */
  profileId?: string;
  isolationMode: IsolationMode;
}

export interface StartVerificationResponse {
  verificationRunId: string;
  status: RunStatus;
}

/** The exact command a check ran. */
export interface CheckCommandDto {
  program: string;
  args: string[];
  /** Absolute. */
  workingDir: string;
  timeoutSecs: number;
  hash: string;
}

export interface CheckOutputDto {
  stdout: string;
  stderr: string;
  stdoutBytes: number;
  stderrBytes: number;
  /** Bytes were dropped from the middle; a marker line says where. */
  truncated: boolean;
}

export interface CheckDto {
  id: string;
  position: number;
  name: string;
  kind: CheckKind;
  /** `null` for the built-in Git checks. */
  command: CheckCommandDto | null;
  status: CheckStatus;
  exitCode: number | null;
  message: string | null;
  /** Retained output; `null` in run lists. */
  output: CheckOutputDto | null;
  startedAt: string | null;
  finishedAt: string | null;
}

export interface RunDto {
  id: string;
  taskId: string;
  profileId: string | null;
  profileName: string;
  isolationMode: IsolationMode;
  workingDirectory: string;
  status: RunStatus;
  error: string | null;
  createdAt: string;
  startedAt: string | null;
  finishedAt: string | null;
  checks: CheckDto[];
}

export interface VerificationStartedEvent {
  verificationRunId: string;
  taskId: string;
}

export interface VerificationProgressEvent {
  verificationRunId: string;
  currentStep: string;
  completedSteps: number;
  totalSteps: number;
}

export interface CheckStartedEvent {
  verificationRunId: string;
  checkId: string;
  name: string;
}

export interface CheckCompletedEvent {
  verificationRunId: string;
  checkId: string;
  name: string;
  status: CheckStatus;
  exitCode: number | null;
  message: string | null;
}

export interface LogChunkDto {
  checkId: string;
  stream: OutputStream;
  text: string;
}

/** Batched live output (about every 100 ms); each check streams at most 2 MiB live. */
export interface VerificationLogEvent {
  verificationRunId: string;
  chunks: LogChunkDto[];
}

export interface VerificationCompletedEvent {
  verificationRunId: string;
  taskId: string;
  status: RunStatus;
  passed: number;
  failed: number;
  timedOut: number;
  skipped: number;
  cancelled: number;
}

export interface VerificationFailedEvent {
  verificationRunId: string;
  taskId: string;
  error: string;
}

// ---------------------------------------------------------------------------
// Criteria against runs: mappings, reviews, evaluations
// ---------------------------------------------------------------------------

export const REVIEW_OUTCOMES = ["passed", "failed"] as const;
export const VERDICTS = ["verified", "partially_verified", "not_verified"] as const;
/** Codes of `ReasonDto`; the message is for people. */
export const REASON_CODES = [
  "no_check_mapped",
  "check_not_run",
  "check_passed",
  "check_failed",
  "evidence_changed",
  "review_required",
  "review_passed",
  "review_failed",
  "review_outdated",
] as const;

export type ReviewOutcome = (typeof REVIEW_OUTCOMES)[number];
export type Verdict = (typeof VERDICTS)[number];
export type ReasonCode = (typeof REASON_CODES)[number];
/** Built-in checks a criterion can be mapped to. */
export type BuiltinCheckKind = Extract<CheckKind, "git_diff" | "changed_files">;

/** A check that supports a criterion: a profile command or a built-in Git check. */
export type CheckTargetDto =
  | { type: "command"; commandId: string }
  | { type: "builtin"; kind: BuiltinCheckKind };

export interface CriterionChecksDto {
  criterionId: string;
  targets: CheckTargetDto[];
}

/** Replaces the criterion's mapped checks. */
export interface SetCriterionChecksRequest {
  taskId: string;
  criterionId: string;
  targets: CheckTargetDto[];
}

export interface ReviewCriterionRequest {
  runId: string;
  criterionId: string;
  outcome: ReviewOutcome;
  /** Required: what the reviewer looked at. */
  note: string;
}

export interface ReviewDto {
  id: string;
  runId: string;
  criterionId: string;
  outcome: ReviewOutcome;
  note: string;
  /** The criterion as it read when reviewed. */
  criterionDescription: string;
  verificationMethod: VerificationMethod;
  reviewedAt: string;
}

export interface ReasonDto {
  code: ReasonCode;
  message: string;
}

/** A mapped check and what the run has for it (all null when it did not run). */
export interface CheckSupportDto {
  target: CheckTargetDto;
  label: string;
  checkId: string | null;
  status: CheckStatus | null;
  evidenceIntact: boolean | null;
}

export interface CriterionEvaluationDto {
  criterionId: string;
  status: CriterionStatus;
  reasons: ReasonDto[];
  checks: CheckSupportDto[];
  /** The latest review in this run; a `review_outdated` reason says when it no longer counts. */
  review: ReviewDto | null;
}

export interface RunEvaluationDto {
  runId: string;
  taskId: string;
  verdict: Verdict;
  /** In the task's criterion order. */
  criteria: CriterionEvaluationDto[];
}
