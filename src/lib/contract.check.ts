// Compile-time half of the IPC contract check. Never imported at runtime: it
// exists so `tsc` (run by `pnpm build`) fails when `types.ts` and the shared
// fixtures in `/contract` disagree. The Rust half lives in
// `src-tauri/src/contract.rs`.

import criteriaFixture from "../../contract/criteria.json";
import errorFixture from "../../contract/error.json";
import eventsFixture from "../../contract/events.json";
import projectFixture from "../../contract/project.json";
import sessionFixture from "../../contract/session.json";
import taskFixture from "../../contract/task.json";
import verificationFixture from "../../contract/verification.json";
import worktreeFixture from "../../contract/worktree.json";
import type {
  BuiltinCheckKind,
  CheckSupportDto,
  CheckTargetDto,
  CriterionChecksDto,
  CriterionEvaluationDto,
  ReasonCode,
  ReasonDto,
  ReviewCriterionRequest,
  ReviewDto,
  ReviewOutcome,
  RunEvaluationDto,
  SetCriterionChecksRequest,
  Verdict,
  ApproveProfileRequest,
  CheckCommandDto,
  CheckCompletedEvent,
  CheckDto,
  CheckKind,
  CheckOutputDto,
  CheckStartedEvent,
  CheckStatus,
  CommandApproval,
  CommandInput,
  CommandKind,
  CreateProfileRequest,
  IsolationMode,
  LogChunkDto,
  OutputStream,
  ProfileCommandDto,
  ProfileDto,
  RunDto,
  RunStatus,
  StartVerificationRequest,
  StartVerificationResponse,
  SuggestionDto,
  UpdateProfileRequest,
  VerificationCompletedEvent,
  VerificationFailedEvent,
  VerificationLogEvent,
  VerificationProgressEvent,
  VerificationStartedEvent,
  AgentType,
  AttributionConfidence,
  BaselineDto,
  ChangeKind,
  ChangeSetDto,
  ChangedFileDto,
  SessionCandidateDto,
  SessionDto,
  SessionOrigin,
  SessionStatus,
  SessionUpdatedEvent,
  StartSessionRequest,
  StopSessionRequest,
  StoppedSessionDto,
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
  Assert<Equal<keyof typeof eventsFixture.sessionUpdated, keyof SessionUpdatedEvent>>,
  Assert<Equal<keyof typeof sessionFixture.session, keyof SessionDto>>,
  Assert<Equal<keyof typeof sessionFixture.candidate, keyof SessionCandidateDto>>,
  Assert<Equal<keyof typeof sessionFixture.changeSet, keyof ChangeSetDto>>,
  Assert<Equal<keyof (typeof sessionFixture.changeSet.files)[number], keyof ChangedFileDto>>,
  Assert<Equal<keyof typeof sessionFixture.stopped, keyof StoppedSessionDto>>,
  // The two start shapes together cover every optional key.
  Assert<
    Equal<
      keyof (typeof sessionFixture.startManualRequest & typeof sessionFixture.startDetectedRequest),
      keyof StartSessionRequest
    >
  >,
  Assert<Equal<keyof typeof sessionFixture.stopRequest, keyof StopSessionRequest>>,
  Assert<Equal<keyof typeof worktreeFixture.removeRequest, keyof RemoveWorktreeRequest>>,
];

// JSON imports widen string literals, so enum-valued fields are narrowed here
// by hand; `contract.test.ts` checks the actual values against the allowed lists.
const method = (v: string) => v as VerificationMethod;
type RawSession = (typeof sessionFixture)["manualSession"] | (typeof sessionFixture)["session"];
const session = (s: RawSession): SessionDto => ({
  ...s,
  agentType: s.agentType as AgentType,
  status: s.status as SessionStatus,
  attribution: s.attribution as AttributionConfidence,
  origin: s.origin as SessionOrigin,
});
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
  sessionUpdated: SessionUpdatedEvent;
  session: SessionDto;
  manualSession: SessionDto;
  candidate: SessionCandidateDto;
  changeSet: ChangeSetDto;
  stopped: StoppedSessionDto;
  startDetected: StartSessionRequest;
  startManual: StartSessionRequest;
  stop: StopSessionRequest;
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
  sessionUpdated: {
    ...eventsFixture.sessionUpdated,
    status: eventsFixture.sessionUpdated.status as SessionStatus,
  },
  session: session(sessionFixture.session),
  manualSession: session(sessionFixture.manualSession),
  candidate: {
    ...sessionFixture.candidate,
    agentType: sessionFixture.candidate.agentType as AgentType,
    attribution: sessionFixture.candidate.attribution as AttributionConfidence,
  },
  changeSet: {
    ...sessionFixture.changeSet,
    files: sessionFixture.changeSet.files.map((f) => ({ ...f, kind: f.kind as ChangeKind })),
  },
  stopped: { ...sessionFixture.stopped, session: session(sessionFixture.stopped.session) },
  startDetected: {
    ...sessionFixture.startDetectedRequest,
    agentType: sessionFixture.startDetectedRequest.agentType as AgentType,
  },
  startManual: {
    ...sessionFixture.startManualRequest,
    agentType: sessionFixture.startManualRequest.agentType as AgentType,
  },
  stop: { ...sessionFixture.stopRequest, status: "failed" },
  removeWorktree: worktreeFixture.removeRequest,
  removeWorktreeWithoutForce: worktreeFixture.removeRequestWithoutForce,
};

// --- Verification -----------------------------------------------------------

const vfx = verificationFixture;
const commandInput = (c: {
  id?: string;
  name: string;
  kind: string;
  program: string;
  args: string[];
  workingDir: string | null;
  timeoutSecs: number;
}): CommandInput => ({ ...c, kind: c.kind as CommandKind });
type RawCheck = (typeof vfx.run.checks)[number];
const check = (c: RawCheck): CheckDto => ({
  ...c,
  kind: c.kind as CheckKind,
  status: c.status as CheckStatus,
  output: c.output,
  command: c.command,
});

export type VerificationKeyChecks = [
  Assert<Equal<keyof typeof vfx.profile, keyof ProfileDto>>,
  Assert<Equal<keyof (typeof vfx.profile.commands)[number], keyof ProfileCommandDto>>,
  Assert<Equal<keyof typeof vfx.createRequest, keyof CreateProfileRequest>>,
  Assert<Equal<keyof typeof vfx.updateRequest, keyof UpdateProfileRequest>>,
  // The first command of an update carries every key, including the optional id.
  Assert<Equal<keyof (typeof vfx.updateRequest.commands)[0], keyof CommandInput>>,
  Assert<Equal<keyof typeof vfx.approveRequest, keyof ApproveProfileRequest>>,
  Assert<Equal<keyof (typeof vfx.approveRequest.approvals)[number], keyof CommandApproval>>,
  Assert<Equal<keyof typeof vfx.suggestion, keyof SuggestionDto>>,
  Assert<Equal<keyof typeof vfx.startRequest, keyof StartVerificationRequest>>,
  Assert<Equal<keyof typeof vfx.startResponse, keyof StartVerificationResponse>>,
  Assert<Equal<keyof typeof vfx.run, keyof RunDto>>,
  Assert<Equal<keyof RawCheck, keyof CheckDto>>,
  Assert<Equal<keyof NonNullable<(typeof vfx.run.checks)[1]["command"]>, keyof CheckCommandDto>>,
  Assert<Equal<keyof NonNullable<(typeof vfx.run.checks)[0]["output"]>, keyof CheckOutputDto>>,
  Assert<Equal<keyof typeof eventsFixture.verificationStarted, keyof VerificationStartedEvent>>,
  Assert<Equal<keyof typeof eventsFixture.verificationProgress, keyof VerificationProgressEvent>>,
  Assert<Equal<keyof typeof eventsFixture.checkStarted, keyof CheckStartedEvent>>,
  Assert<Equal<keyof typeof eventsFixture.checkCompleted, keyof CheckCompletedEvent>>,
  Assert<Equal<keyof typeof eventsFixture.verificationLog, keyof VerificationLogEvent>>,
  Assert<Equal<keyof (typeof eventsFixture.verificationLog.chunks)[number], keyof LogChunkDto>>,
  Assert<Equal<keyof typeof eventsFixture.verificationCompleted, keyof VerificationCompletedEvent>>,
  Assert<Equal<keyof typeof eventsFixture.verificationFailed, keyof VerificationFailedEvent>>,
];

export const acceptedVerification: {
  profile: ProfileDto;
  createProfile: CreateProfileRequest;
  updateProfile: UpdateProfileRequest;
  approve: ApproveProfileRequest;
  suggestion: SuggestionDto;
  start: StartVerificationRequest;
  startWithoutProfile: StartVerificationRequest;
  startResponse: StartVerificationResponse;
  run: RunDto;
  started: VerificationStartedEvent;
  progress: VerificationProgressEvent;
  checkStarted: CheckStartedEvent;
  checkCompleted: CheckCompletedEvent;
  log: VerificationLogEvent;
  completed: VerificationCompletedEvent;
  failed: VerificationFailedEvent;
} = {
  profile: {
    ...vfx.profile,
    commands: vfx.profile.commands.map((c) => ({ ...c, kind: c.kind as CommandKind })),
  },
  createProfile: { ...vfx.createRequest, commands: vfx.createRequest.commands.map(commandInput) },
  updateProfile: { ...vfx.updateRequest, commands: vfx.updateRequest.commands.map(commandInput) },
  approve: vfx.approveRequest,
  suggestion: { ...vfx.suggestion, commands: vfx.suggestion.commands.map(commandInput) },
  start: { ...vfx.startRequest, isolationMode: vfx.startRequest.isolationMode as IsolationMode },
  startWithoutProfile: {
    ...vfx.startRequestWithoutProfile,
    isolationMode: vfx.startRequestWithoutProfile.isolationMode as IsolationMode,
  },
  startResponse: { ...vfx.startResponse, status: vfx.startResponse.status as RunStatus },
  run: {
    ...vfx.run,
    isolationMode: vfx.run.isolationMode as IsolationMode,
    status: vfx.run.status as RunStatus,
    checks: vfx.run.checks.map(check),
  },
  started: eventsFixture.verificationStarted,
  progress: eventsFixture.verificationProgress,
  checkStarted: eventsFixture.checkStarted,
  checkCompleted: {
    ...eventsFixture.checkCompleted,
    status: eventsFixture.checkCompleted.status as CheckStatus,
  },
  log: {
    ...eventsFixture.verificationLog,
    chunks: eventsFixture.verificationLog.chunks.map((c) => ({
      ...c,
      stream: c.stream as OutputStream,
    })),
  },
  completed: {
    ...eventsFixture.verificationCompleted,
    status: eventsFixture.verificationCompleted.status as RunStatus,
  },
  failed: eventsFixture.verificationFailed,
};

// --- Criteria against runs ----------------------------------------------------

const cfx = criteriaFixture;
// JSON imports widen the tagged union; rebuild each variant by its tag.
const target = (t: { type: string; commandId?: string; kind?: string }): CheckTargetDto =>
  t.type === "command"
    ? { type: "command", commandId: t.commandId as string }
    : { type: "builtin", kind: t.kind as BuiltinCheckKind };
type RawReview = typeof cfx.review;
const review = (r: RawReview): ReviewDto => ({
  ...r,
  outcome: r.outcome as ReviewOutcome,
  verificationMethod: method(r.verificationMethod),
});
type RawEvaluation = (typeof cfx.evaluation.criteria)[number];
type RawSupport = (typeof cfx.evaluation.criteria)[0]["checks"][number];

export type CriteriaKeyChecks = [
  Assert<Equal<keyof (typeof cfx.checksList)[number], keyof CriterionChecksDto>>,
  Assert<Equal<keyof typeof cfx.setRequest, keyof SetCriterionChecksRequest>>,
  Assert<Equal<keyof typeof cfx.reviewRequest, keyof ReviewCriterionRequest>>,
  Assert<Equal<keyof RawReview, keyof ReviewDto>>,
  Assert<Equal<keyof typeof cfx.evaluation, keyof RunEvaluationDto>>,
  Assert<Equal<keyof RawEvaluation, keyof CriterionEvaluationDto>>,
  Assert<Equal<keyof RawEvaluation["reasons"][number], keyof ReasonDto>>,
  Assert<Equal<keyof RawSupport, keyof CheckSupportDto>>,
  Assert<Equal<keyof Extract<CheckTargetDto, { type: "command" }>, "type" | "commandId">>,
  Assert<Equal<keyof Extract<CheckTargetDto, { type: "builtin" }>, "type" | "kind">>,
];

export const acceptedCriteria: {
  checksList: CriterionChecksDto[];
  set: SetCriterionChecksRequest;
  reviewRequest: ReviewCriterionRequest;
  review: ReviewDto;
  evaluation: RunEvaluationDto;
} = {
  checksList: cfx.checksList.map((c) => ({ ...c, targets: c.targets.map(target) })),
  set: { ...cfx.setRequest, targets: cfx.setRequest.targets.map(target) },
  reviewRequest: { ...cfx.reviewRequest, outcome: cfx.reviewRequest.outcome as ReviewOutcome },
  review: review(cfx.review),
  evaluation: {
    ...cfx.evaluation,
    verdict: cfx.evaluation.verdict as Verdict,
    criteria: cfx.evaluation.criteria.map((c) => ({
      ...c,
      status: c.status as CriterionStatus,
      reasons: c.reasons.map((r) => ({ ...r, code: r.code as ReasonCode })),
      checks: (c.checks as RawSupport[]).map((s) => ({
        ...s,
        target: target(s.target),
        status: s.status as CheckStatus | null,
      })),
      review: c.review ? review(c.review) : null,
    })),
  },
};
