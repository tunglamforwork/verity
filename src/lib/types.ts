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
  "duplicate_project",
  "git_error",
  "git_not_installed",
  "internal",
  "invalid_input",
  "invalid_state",
  "not_a_repository",
  "path_not_found",
  "project_not_found",
  "storage_error",
  "task_not_found",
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
] as const;

export type Command = (typeof COMMANDS)[number];
