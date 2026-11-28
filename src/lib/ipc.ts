import { invoke } from "@tauri-apps/api/core";

export interface ProjectDto {
  id: string;
  name: string;
  rootPath: string;
  defaultBranch: string | null;
  createdAt: string;
}

export interface RepoStatusDto {
  currentBranch: string | null;
  headCommit: string | null;
  isDirty: boolean;
}

export interface ProjectDetailsDto {
  project: ProjectDto;
  status: RepoStatusDto | null;
  statusError: string | null;
}

export interface CreateProjectRequest {
  path: string;
  name?: string;
}

export type TaskStatus = "draft" | "active" | "completed" | "archived";
export type VerificationMethod = "automated" | "manual" | "evidence_required";
export type CriterionStatus = "passed" | "failed" | "unverified" | "inconclusive";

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

/** Structured error returned by every failing command. */
export interface IpcError {
  code: string;
  message: string;
}

export function errorMessage(err: unknown): string {
  if (typeof err === "object" && err !== null && "message" in err) {
    return String((err as { message: unknown }).message);
  }
  return String(err);
}

export const ipc = {
  createProject: (payload: CreateProjectRequest) =>
    invoke<ProjectDto>("project_create", { payload }),
  listProjects: () => invoke<ProjectDto[]>("project_list"),
  getProject: (projectId: string) =>
    invoke<ProjectDetailsDto>("project_get", { projectId }),

  createTask: (payload: CreateTaskRequest) => invoke<TaskDto>("task_create", { payload }),
  listTasks: (projectId: string) => invoke<TaskDto[]>("task_list", { projectId }),
  getTask: (taskId: string) => invoke<TaskDto>("task_get", { taskId }),
  updateTask: (payload: UpdateTaskRequest) => invoke<TaskDto>("task_update", { payload }),
  startTask: (taskId: string) => invoke<TaskDto>("task_start", { taskId }),
  completeTask: (taskId: string) => invoke<TaskDto>("task_complete", { taskId }),
  archiveTask: (taskId: string) => invoke<TaskDto>("task_archive", { taskId }),
};
