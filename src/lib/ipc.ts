import { invoke } from "@tauri-apps/api/core";
import { listen, type UnlistenFn } from "@tauri-apps/api/event";
import {
  ERROR_CODES,
  type ApproveProfileRequest,
  type CheckCompletedEvent,
  type CheckStartedEvent,
  type CreateProfileRequest,
  type ProfileDto,
  type RunDto,
  type StartVerificationRequest,
  type StartVerificationResponse,
  type SuggestionDto,
  type UpdateProfileRequest,
  type VerificationCompletedEvent,
  type VerificationFailedEvent,
  type VerificationLogEvent,
  type VerificationProgressEvent,
  type VerificationStartedEvent,
  type ChangeSetDto,
  type ChangesDetectedEvent,
  type CriterionChecksDto,
  type ReviewCriterionRequest,
  type ReviewDto,
  type RunEvaluationDto,
  type SetCriterionChecksRequest,
  type Command,
  type CreateProjectRequest,
  type CreateTaskRequest,
  type ErrorCode,
  type ProjectDetailsDto,
  type ProjectDto,
  type RemoveWorktreeRequest,
  type SessionCandidateDto,
  type SessionDto,
  type SessionUpdatedEvent,
  type StartSessionRequest,
  type StopSessionRequest,
  type StoppedSessionDto,
  type TaskDto,
  type UpdateTaskRequest,
  type WorktreeDto,
} from "./types";

export * from "./types";

/** Codes the frontend raises itself, never the backend. */
export type ClientErrorCode = "unavailable" | "unknown";

/**
 * Every failed command rejects with one of these, whatever Tauri threw.
 * Switch on `code`; show `message`, which is already written for people.
 */
export class IpcError extends Error {
  readonly code: ErrorCode | ClientErrorCode;
  readonly details?: Record<string, unknown>;

  constructor(
    code: ErrorCode | ClientErrorCode,
    message: string,
    details?: Record<string, unknown>,
  ) {
    super(message);
    this.name = "IpcError";
    this.code = code;
    this.details = details;
  }
}

function isErrorCode(value: unknown): value is ErrorCode {
  return (ERROR_CODES as readonly unknown[]).includes(value);
}

function hasShape(
  raw: unknown,
): raw is { code: unknown; message: string; details?: Record<string, unknown> } {
  return (
    typeof raw === "object" &&
    raw !== null &&
    "code" in raw &&
    "message" in raw &&
    typeof (raw as { message: unknown }).message === "string"
  );
}

/** Turn whatever `invoke` rejected with into an {@link IpcError}. */
export function toIpcError(raw: unknown): IpcError {
  if (raw instanceof IpcError) return raw;

  if (hasShape(raw)) {
    // A code this build does not know (newer backend) is still shown, but
    // cannot be switched on.
    return new IpcError(isErrorCode(raw.code) ? raw.code : "unknown", raw.message, raw.details);
  }

  // Tauri itself rejects with a plain string, for example when arguments fail
  // to deserialize or the command does not exist.
  if (typeof raw === "string") return new IpcError("unknown", raw);

  // Outside the desktop shell (plain browser, `vite` on its own) there is no
  // IPC bridge and `invoke` throws a TypeError.
  if (typeof window !== "undefined" && !("__TAURI_INTERNALS__" in window)) {
    return new IpcError(
      "unavailable",
      "Verity's backend is not available. Run the desktop app with `pnpm tauri dev`.",
    );
  }

  return new IpcError("unknown", raw instanceof Error ? raw.message : "Something went wrong.");
}

export function errorMessage(err: unknown): string {
  return toIpcError(err).message;
}

async function call<T>(command: Command, args?: Record<string, unknown>): Promise<T> {
  try {
    return await invoke<T>(command, args);
  } catch (raw) {
    throw toIpcError(raw);
  }
}

/** Typed subscriptions to backend events. Each resolves to an unsubscribe function. */
export const events = {
  onChangesDetected: (handler: (event: ChangesDetectedEvent) => void): Promise<UnlistenFn> =>
    listen<ChangesDetectedEvent>("project:changes_detected", (e) => handler(e.payload)),
  onSessionUpdated: (handler: (event: SessionUpdatedEvent) => void): Promise<UnlistenFn> =>
    listen<SessionUpdatedEvent>("agent:session_updated", (e) => handler(e.payload)),
  onVerificationStarted: (handler: (event: VerificationStartedEvent) => void): Promise<UnlistenFn> =>
    listen<VerificationStartedEvent>("verification:started", (e) => handler(e.payload)),
  onVerificationProgress: (handler: (event: VerificationProgressEvent) => void): Promise<UnlistenFn> =>
    listen<VerificationProgressEvent>("verification:progress", (e) => handler(e.payload)),
  onCheckStarted: (handler: (event: CheckStartedEvent) => void): Promise<UnlistenFn> =>
    listen<CheckStartedEvent>("verification:check_started", (e) => handler(e.payload)),
  onCheckCompleted: (handler: (event: CheckCompletedEvent) => void): Promise<UnlistenFn> =>
    listen<CheckCompletedEvent>("verification:check_completed", (e) => handler(e.payload)),
  onVerificationLog: (handler: (event: VerificationLogEvent) => void): Promise<UnlistenFn> =>
    listen<VerificationLogEvent>("verification:log", (e) => handler(e.payload)),
  onVerificationCompleted: (handler: (event: VerificationCompletedEvent) => void): Promise<UnlistenFn> =>
    listen<VerificationCompletedEvent>("verification:completed", (e) => handler(e.payload)),
  onVerificationFailed: (handler: (event: VerificationFailedEvent) => void): Promise<UnlistenFn> =>
    listen<VerificationFailedEvent>("verification:failed", (e) => handler(e.payload)),
};

/** One typed function per backend command. Components never call `invoke`. */
export const ipc = {
  createProject: (payload: CreateProjectRequest) =>
    call<ProjectDto>("project_create", { payload }),
  listProjects: () => call<ProjectDto[]>("project_list"),
  getProject: (projectId: string) => call<ProjectDetailsDto>("project_get", { projectId }),
  /** Native folder dialog, opened from Rust. Resolves `null` when the person cancels. */
  pickFolder: () => call<string | null>("project_pick_folder"),

  createTask: (payload: CreateTaskRequest) => call<TaskDto>("task_create", { payload }),
  listTasks: (projectId: string) => call<TaskDto[]>("task_list", { projectId }),
  getTask: (taskId: string) => call<TaskDto>("task_get", { taskId }),
  updateTask: (payload: UpdateTaskRequest) => call<TaskDto>("task_update", { payload }),
  startTask: (taskId: string) => call<TaskDto>("task_start", { taskId }),
  completeTask: (taskId: string) => call<TaskDto>("task_complete", { taskId }),
  archiveTask: (taskId: string) => call<TaskDto>("task_archive", { taskId }),

  createWorktree: (taskId: string) => call<WorktreeDto>("worktree_create", { taskId }),
  listWorktrees: (projectId: string) => call<WorktreeDto[]>("worktree_list", { projectId }),
  /** Fails with `worktree_dirty` when there is unsaved work, unless `force` is set. */
  removeWorktree: (payload: RemoveWorktreeRequest) =>
    call<WorktreeDto>("worktree_remove", { payload }),

  detectSessions: (taskId: string) =>
    call<SessionCandidateDto[]>("agent_session_detect", { taskId }),
  startSession: (payload: StartSessionRequest) =>
    call<SessionDto>("agent_session_start", { payload }),
  stopSession: (payload: StopSessionRequest) =>
    call<StoppedSessionDto>("agent_session_stop", { payload }),
  listSessions: (taskId: string) => call<SessionDto[]>("agent_session_list", { taskId }),
  captureChanges: (sessionId: string) =>
    call<ChangeSetDto>("change_set_capture", { sessionId }),
  listChangeSets: (sessionId: string) =>
    call<ChangeSetDto[]>("change_set_list", { sessionId }),
  /** Unified patch text. */
  changeSetDiff: (changeSetId: string) => call<string>("change_set_diff", { changeSetId }),

  listProfiles: (projectId: string) => call<ProfileDto[]>("profile_list", { projectId }),
  /** New commands start unapproved. */
  createProfile: (payload: CreateProfileRequest) => call<ProfileDto>("profile_create", { payload }),
  /** An edited command keeps its approval only if its program, arguments and folder are unchanged. */
  updateProfile: (payload: UpdateProfileRequest) => call<ProfileDto>("profile_update", { payload }),
  deleteProfile: (profileId: string) => call<void>("profile_delete", { profileId }),
  /** Fails with `approval_outdated`, approving nothing, if any command changed since it was shown. */
  approveProfile: (payload: ApproveProfileRequest) =>
    call<ProfileDto>("profile_approve", { payload }),
  /** Reads package.json and Cargo.toml; runs nothing, saves nothing. */
  suggestProfile: (projectId: string) => call<SuggestionDto>("profile_suggest", { projectId }),

  /** Queues a run and returns at once; follow it with the `verification:*` events. */
  startVerification: (payload: StartVerificationRequest) =>
    call<StartVerificationResponse>("verification_start", { payload }),
  cancelVerification: (runId: string) => call<void>("verification_cancel", { runId }),
  /** A run with its checks and their saved output. */
  getVerification: (runId: string) => call<RunDto>("verification_get", { runId }),
  /** A task's runs, newest first, without check output. */
  listVerifications: (taskId: string) => call<RunDto[]>("verification_list", { taskId }),

  /** The checks mapped to each of a task's criteria, in criterion order. */
  listCriterionChecks: (taskId: string) =>
    call<CriterionChecksDto[]>("criterion_checks_list", { taskId }),
  /** Replaces one criterion's mapped checks. */
  setCriterionChecks: (payload: SetCriterionChecksRequest) =>
    call<CriterionChecksDto>("criterion_checks_set", { payload }),
  /** A reviewer's decision on a criterion for a finished run; the note is required. */
  reviewCriterion: (payload: ReviewCriterionRequest) =>
    call<ReviewDto>("criterion_review", { payload }),
  /** Every criterion evaluated against a run, and the verdict. Re-hashes the run's evidence. */
  evaluateVerification: (runId: string) =>
    call<RunEvaluationDto>("verification_evaluate", { runId }),
};
