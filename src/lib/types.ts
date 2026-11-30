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
export const EVENTS = ["project:changes_detected", "agent:session_updated"] as const;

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
] as const;

export type Command = (typeof COMMANDS)[number];
