// Compile-time half of the IPC contract check. Never imported at runtime: it
// exists so `tsc` (run by `pnpm build`) fails when `types.ts` and the shared
// fixtures in `/contract` disagree. The Rust half lives in
// `src-tauri/src/contract.rs`.

import errorFixture from "../../contract/error.json";
import eventsFixture from "../../contract/events.json";
import projectFixture from "../../contract/project.json";
import taskFixture from "../../contract/task.json";
import worktreeFixture from "../../contract/worktree.json";
import type {
  BaselineDto,
  ChangesDetectedEvent,
  CreateProjectRequest,
  CreateTaskRequest,
  CriterionDto,
  CriterionInput,
  CriterionStatus,
  ErrorDto,
  ProjectDetailsDto,
  ProjectDto,
  RepoStatusDto,
  TaskDto,
  TaskStatus,
  RemoveWorktreeRequest,
  UpdateTaskRequest,
  VerificationMethod,
  WorktreeDto,
} from "./types";

type Equal<A, B> =
  (<T>() => T extends A ? 1 : 2) extends <T>() => T extends B ? 1 : 2 ? true : false;
type Assert<T extends true> = T;

// The fixture has exactly the keys the type declares (catches a field added or
// renamed on one side only)...
export type KeyChecks = [
  Assert<Equal<keyof typeof projectFixture.project, keyof ProjectDto>>,
  Assert<Equal<keyof typeof projectFixture.details, keyof ProjectDetailsDto>>,
  Assert<Equal<keyof NonNullable<typeof projectFixture.details.status>, keyof RepoStatusDto>>,
  Assert<Equal<keyof typeof projectFixture.createRequest, keyof CreateProjectRequest>>,
  Assert<Equal<keyof typeof taskFixture.task, keyof TaskDto>>,
  Assert<Equal<keyof (typeof taskFixture.task.criteria)[number], keyof CriterionDto>>,
  Assert<Equal<keyof NonNullable<typeof taskFixture.task.baseline>, keyof BaselineDto>>,
  Assert<Equal<keyof typeof taskFixture.createRequest, keyof CreateTaskRequest>>,
  Assert<Equal<keyof typeof taskFixture.updateRequest, keyof UpdateTaskRequest>>,
  Assert<Equal<keyof typeof errorFixture.withDetails, keyof ErrorDto>>,
  Assert<Equal<keyof typeof worktreeFixture.worktree, keyof WorktreeDto>>,
  Assert<Equal<keyof typeof eventsFixture.changesDetected, keyof ChangesDetectedEvent>>,
  Assert<Equal<keyof typeof worktreeFixture.removeRequest, keyof RemoveWorktreeRequest>>,
];

// JSON imports widen string literals, so enum-valued fields are narrowed here
// by hand; `contract.test.ts` checks the actual values against the allowed lists.
const method = (v: string) => v as VerificationMethod;
const criterionInput = (c: { id?: string; description: string; verificationMethod: string }): CriterionInput => ({
  ...c,
  verificationMethod: method(c.verificationMethod),
});

// ...and every fixture value is assignable to the type (catches a changed
// field type, or a nullable field the type forgot).
export const accepted: {
  project: ProjectDto;
  projectWithoutDefaultBranch: ProjectDto;
  details: ProjectDetailsDto;
  detailsWithStatusError: ProjectDetailsDto;
  createProject: CreateProjectRequest;
  createProjectWithoutName: CreateProjectRequest;
  task: TaskDto;
  createTask: CreateTaskRequest;
  updateTask: UpdateTaskRequest;
  newCriterion: CriterionInput;
  errorWithDetails: ErrorDto;
  errorWithoutDetails: ErrorDto;
  worktree: WorktreeDto;
  changesDetected: ChangesDetectedEvent;
  removeWorktree: RemoveWorktreeRequest;
  removeWorktreeWithoutForce: RemoveWorktreeRequest;
} = {
  project: projectFixture.project,
  projectWithoutDefaultBranch: projectFixture.projectWithoutDefaultBranch,
  details: projectFixture.details,
  detailsWithStatusError: projectFixture.detailsWithStatusError,
  createProject: projectFixture.createRequest,
  createProjectWithoutName: projectFixture.createRequestWithoutName,
  task: {
    ...taskFixture.task,
    status: taskFixture.task.status as TaskStatus,
    criteria: taskFixture.task.criteria.map((c) => ({
      ...c,
      verificationMethod: method(c.verificationMethod),
      status: c.status as CriterionStatus,
    })),
  },
  createTask: {
    ...taskFixture.createRequest,
    criteria: taskFixture.createRequest.criteria.map(criterionInput),
  },
  updateTask: {
    ...taskFixture.updateRequest,
    criteria: taskFixture.updateRequest.criteria.map(criterionInput),
  },
  newCriterion: criterionInput(taskFixture.updateRequest.criteria[1]),
  errorWithDetails: errorFixture.withDetails,
  errorWithoutDetails: errorFixture.withoutDetails,
  worktree: worktreeFixture.worktree,
  changesDetected: eventsFixture.changesDetected,
  removeWorktree: worktreeFixture.removeRequest,
  removeWorktreeWithoutForce: worktreeFixture.removeRequestWithoutForce,
};
