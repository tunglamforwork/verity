//! Guards the hand-written TypeScript types in `src/lib/types.ts`.
//!
//! The files in `/contract` are the shared source of truth for the IPC wire
//! format. These tests prove the Rust side serializes to (and accepts) exactly
//! those shapes; `tsc` (run by `pnpm build`) and `pnpm test` prove the
//! TypeScript side accepts the same files. Change a DTO and one of the two
//! fails until the fixture and both type definitions agree.

use std::collections::BTreeSet;
use std::path::{Path, PathBuf};

use serde::de::DeserializeOwned;
use serde_json::{Value, json};
use uuid::Uuid;
use verity_application::ApplicationError;
use verity_domain::{CriterionStatus, DomainError, TaskStatus, VerificationMethod};
use verity_git::GitError;
use verity_storage::StorageError;

use crate::events::{ChangesDetectedEvent, EVENTS, SessionUpdatedEvent};
use crate::ipc::{
    BaselineDto, CreateProjectRequest, CreateTaskRequest, CriterionDto, IpcError,
    ProjectDetailsDto, ProjectDto, RemoveWorktreeRequest, RepoStatusDto, TaskDto,
    UpdateTaskRequest, WorktreeDto,
};
use crate::ipc::{
    ChangeSetDto, ChangedFileDto, SessionCandidateDto, SessionDto, SessionOriginDto,
    StartSessionRequest, StopSessionRequest, StoppedSessionDto,
};
use verity_domain::{
    AgentType, AttributionConfidence, ChangeKind, CheckKind, CheckStatus, IsolationMode, RunStatus,
    SessionStatus,
};

fn fixture(name: &str) -> Value {
    let path = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("..")
        .join("contract")
        .join(name);
    let text = std::fs::read_to_string(&path)
        .unwrap_or_else(|e| panic!("cannot read {}: {e}", path.display()));
    serde_json::from_str(&text).unwrap_or_else(|e| panic!("{name} is not valid JSON: {e}"))
}

fn string_set(value: &Value) -> BTreeSet<String> {
    value
        .as_array()
        .expect("expected a JSON array")
        .iter()
        .map(|v| v.as_str().expect("expected strings").to_owned())
        .collect()
}

fn uuid(s: &str) -> Uuid {
    s.parse().unwrap()
}

fn verity() -> ProjectDto {
    ProjectDto {
        id: uuid("0b6f3a0e-5a41-4f0e-9d58-6a3f6f1f2a10"),
        name: "verity".into(),
        root_path: "C:\\repos\\verity".into(),
        default_branch: Some("main".into()),
        created_at: "2026-11-28T09:30:00.123456+00:00".into(),
    }
}

fn scratch() -> ProjectDto {
    ProjectDto {
        id: uuid("0b6f3a0e-5a41-4f0e-9d58-6a3f6f1f2a11"),
        name: "scratch".into(),
        root_path: "C:\\repos\\scratch".into(),
        default_branch: None,
        created_at: "2026-11-28T09:30:00+00:00".into(),
    }
}

fn to_json<T: serde::Serialize>(value: T) -> Value {
    serde_json::to_value(value).unwrap()
}

fn parse<T: DeserializeOwned>(value: &Value) -> T {
    serde_json::from_value(value.clone()).expect("input fixture must deserialize")
}

#[test]
fn project_dtos_serialize_to_the_fixtures() {
    let fx = fixture("project.json");

    assert_eq!(to_json(verity()), fx["project"]);
    assert_eq!(to_json(scratch()), fx["projectWithoutDefaultBranch"]);

    let with_status = ProjectDetailsDto {
        project: verity(),
        status: Some(RepoStatusDto {
            current_branch: Some("feat/ui".into()),
            head_commit: Some("08b4f15c0ffee0c0ffee0c0ffee0c0ffee0c0ffe".into()),
            is_dirty: true,
        }),
        status_error: None,
    };
    assert_eq!(to_json(with_status), fx["details"]);

    let with_error = ProjectDetailsDto {
        project: scratch(),
        status: None,
        status_error: Some("path does not exist or is not a directory: C:\\repos\\scratch".into()),
    };
    assert_eq!(to_json(with_error), fx["detailsWithStatusError"]);
}

#[test]
fn task_dto_serializes_to_the_fixture() {
    let task = TaskDto {
        id: uuid("7d0f9a52-1a64-4c7e-8d0f-2f6a3b9c4e01"),
        project_id: verity().id,
        title: "Add login".into(),
        description: "Email and password.".into(),
        status: TaskStatus::Active,
        criteria: vec![
            CriterionDto {
                id: uuid("a1c2d3e4-0000-4000-8000-000000000001"),
                description: "Users can sign in".into(),
                verification_method: VerificationMethod::EvidenceRequired,
                status: CriterionStatus::Unverified,
            },
            CriterionDto {
                id: uuid("a1c2d3e4-0000-4000-8000-000000000002"),
                description: "Lint passes".into(),
                verification_method: VerificationMethod::Automated,
                status: CriterionStatus::Passed,
            },
        ],
        created_at: "2026-11-28T09:30:00+00:00".into(),
        updated_at: "2026-11-28T10:00:00+00:00".into(),
        started_at: Some("2026-11-28T10:00:00+00:00".into()),
        completed_at: None,
        baseline: Some(BaselineDto {
            commit: Some("08b4f15c0ffee0c0ffee0c0ffee0c0ffee0c0ffe".into()),
            was_dirty: true,
        }),
    };

    assert_eq!(to_json(task), fixture("task.json")["task"]);
}

#[test]
fn request_fixtures_are_accepted() {
    let project = fixture("project.json");
    let named: CreateProjectRequest = parse(&project["createRequest"]);
    assert_eq!(named.name.as_deref(), Some("verity"));
    let unnamed: CreateProjectRequest = parse(&project["createRequestWithoutName"]);
    assert!(unnamed.name.is_none());

    let task = fixture("task.json");
    let create: CreateTaskRequest = parse(&task["createRequest"]);
    assert_eq!(create.criteria.len(), 1);
    assert!(create.criteria[0].id.is_none());

    let update: UpdateTaskRequest = parse(&task["updateRequest"]);
    assert_eq!(update.criteria.len(), 2);
    assert!(
        update.criteria[0].id.is_some(),
        "existing criterion keeps its id"
    );
    assert!(update.criteria[1].id.is_none(), "new criterion has no id");
}

#[test]
fn error_dto_serializes_to_the_fixtures() {
    let fx = fixture("error.json");

    let with = IpcError::from(ApplicationError::Git(GitError::NotARepository(
        PathBuf::from("C:\\x"),
    )));
    let without = IpcError::from(ApplicationError::Git(GitError::NotInstalled));

    assert_eq!(to_json(with), fx["withDetails"]);
    assert_eq!(to_json(without), fx["withoutDetails"]);
}

#[test]
fn error_codes_match_the_contract() {
    // One representative per mapping arm. The arms are in `From<ApplicationError>`;
    // add a case here (and to error-codes.json) when one is added there.
    let id = Uuid::nil();
    let errors = [
        ApplicationError::ProjectNotFound(id),
        ApplicationError::TaskNotFound(id),
        ApplicationError::SessionNotFound(id),
        ApplicationError::ChangeSetNotFound(id),
        ApplicationError::WorktreeNotFound(id),
        ApplicationError::ProfileNotFound(id),
        ApplicationError::Storage(StorageError::DuplicateProfile(String::new())),
        ApplicationError::Domain(DomainError::ApprovalOutdated(id)),
        ApplicationError::RunNotFound(id),
        ApplicationError::ApprovalRequired {
            profile_id: id,
            commands: vec![id],
        },
        ApplicationError::Elevated,
        ApplicationError::CheckTargetNotFound(id),
        ApplicationError::Domain(DomainError::RunNotFinished(RunStatus::Running)),
        ApplicationError::Git(GitError::WorktreeDirty(PathBuf::new())),
        ApplicationError::AgentNotDetected {
            agent_type: AgentType::ClaudeCode,
            pid: 1,
        },
        ApplicationError::Domain(DomainError::TaskNotEditable(TaskStatus::Completed)),
        ApplicationError::Domain(DomainError::EmptyTaskTitle),
        ApplicationError::Storage(StorageError::DuplicateProject(String::new())),
        ApplicationError::Storage(StorageError::CorruptData(String::new())),
        ApplicationError::Git(GitError::NotInstalled),
        ApplicationError::Git(GitError::PathNotFound(PathBuf::new())),
        ApplicationError::Git(GitError::NotARepository(PathBuf::new())),
        ApplicationError::Git(GitError::InvalidOutput {
            command: String::new(),
            detail: String::new(),
        }),
    ];
    let mut codes: BTreeSet<String> = errors
        .into_iter()
        .map(|e| IpcError::from(e).code.to_owned())
        .collect();
    codes.insert(IpcError::internal("x").code.to_owned());

    assert_eq!(codes, string_set(&fixture("error-codes.json")));
}

#[test]
fn registered_commands_match_the_contract() {
    // `generate_handler!` cannot be introspected, so read the registration
    // list out of lib.rs.
    let lib = include_str!("lib.rs");
    let registered: BTreeSet<String> = lib
        .lines()
        .filter_map(|line| line.trim().strip_prefix("ipc::"))
        // `ipc::verification::verification_start` registers `verification_start`.
        .map(|path| {
            let path = path.trim_end_matches(',');
            path.rsplit("::").next().unwrap_or(path).to_owned()
        })
        .collect();

    assert!(!registered.is_empty(), "found no registered commands");
    assert_eq!(registered, string_set(&fixture("commands.json")));
}

#[test]
fn wire_enums_use_snake_case() {
    // Guards the casing the TypeScript unions in `types.ts` rely on.
    assert_eq!(
        json!(VerificationMethod::EvidenceRequired),
        "evidence_required"
    );
    assert_eq!(json!(TaskStatus::Archived), "archived");
    assert_eq!(json!(CriterionStatus::Inconclusive), "inconclusive");
}

#[test]
fn worktree_dtos_match_the_fixtures() {
    let fx = fixture("worktree.json");
    let dto = WorktreeDto {
        task_id: uuid("7d0f9a52-1a64-4c7e-8d0f-2f6a3b9c4e01"),
        path: r"C:\Users\me\AppData\Local\Verity\worktrees\7d0f9a521a64".into(),
        branch: "verity/task-7d0f9a521a64".into(),
        created_at: "2026-11-28T10:05:00+00:00".into(),
        missing: false,
    };
    assert_eq!(to_json(dto), fx["worktree"]);

    let forced: RemoveWorktreeRequest = parse(&fx["removeRequest"]);
    assert!(forced.force);
    let plain: RemoveWorktreeRequest = parse(&fx["removeRequestWithoutForce"]);
    assert!(!plain.force, "force defaults to false");
}

#[test]
fn event_payloads_and_names_match_the_fixture() {
    let fx = fixture("events.json");
    let event = ChangesDetectedEvent {
        project_id: verity().id,
        root: r"C:\repos\verity".into(),
        paths: vec!["src/main.rs".into(), "src/naïve file.rs".into()],
        total_changed: 3,
        truncated: true,
    };
    assert_eq!(to_json(event), fx["changesDetected"]);

    let updated = SessionUpdatedEvent {
        session_id: uuid("5e551017-0000-4000-8000-000000000001"),
        task_id: uuid("7d0f9a52-1a64-4c7e-8d0f-2f6a3b9c4e01"),
        status: SessionStatus::Completed,
    };
    assert_eq!(to_json(updated), fx["sessionUpdated"]);
}

const TASK_ID: &str = "7d0f9a52-1a64-4c7e-8d0f-2f6a3b9c4e01";

fn manual_session() -> SessionDto {
    SessionDto {
        id: uuid("5e551017-0000-4000-8000-000000000002"),
        task_id: uuid(TASK_ID),
        agent_type: AgentType::Other,
        working_directory: r"C:\repos\verity".into(),
        external_id: None,
        status: SessionStatus::Completed,
        attribution: AttributionConfidence::Low,
        origin: SessionOriginDto::Manual,
        pid: None,
        started_at: "2026-11-28T10:10:00+00:00".into(),
        ended_at: Some("2026-11-28T11:00:00+00:00".into()),
    }
}

#[test]
fn session_dtos_serialize_to_the_fixtures() {
    let fx = fixture("session.json");

    let detected = SessionDto {
        id: uuid("5e551017-0000-4000-8000-000000000001"),
        task_id: uuid(TASK_ID),
        agent_type: AgentType::ClaudeCode,
        working_directory: r"C:\Users\me\AppData\Local\Verity\worktrees\7d0f9a521a64".into(),
        external_id: Some("a9e2af3b-fb0e-406d-a7a6-1ac55bad44ec".into()),
        status: SessionStatus::Running,
        attribution: AttributionConfidence::High,
        origin: SessionOriginDto::Detected,
        pid: Some(5976),
        started_at: "2026-11-28T10:10:00+00:00".into(),
        ended_at: None,
    };
    assert_eq!(to_json(detected), fx["session"]);
    assert_eq!(to_json(manual_session()), fx["manualSession"]);

    let candidate = SessionCandidateDto {
        agent_type: AgentType::OpenCode,
        pid: 4242,
        working_directory: r"C:\repos\verity".into(),
        external_id: None,
        started_at: None,
        attribution: AttributionConfidence::Low,
    };
    assert_eq!(to_json(candidate), fx["candidate"]);

    let change_set = ChangeSetDto {
        id: uuid("c5e70000-0000-4000-8000-000000000001"),
        session_id: uuid("5e551017-0000-4000-8000-000000000001"),
        base_commit: Some("08b4f15c0ffee0c0ffee0c0ffee0c0ffee0c0ffe".into()),
        snapshot_tree: "4b825dc642cb6eb9a060e54bf8d69288fbee4904".into(),
        captured_at: "2026-11-28T10:30:00+00:00".into(),
        files: vec![
            ChangedFileDto {
                path: "assets/logo.png".into(),
                old_path: None,
                kind: ChangeKind::Added,
                additions: None,
                deletions: None,
            },
            ChangedFileDto {
                path: "src/login.rs".into(),
                old_path: Some("src/auth.rs".into()),
                kind: ChangeKind::Renamed,
                additions: Some(12),
                deletions: Some(3),
            },
        ],
    };
    assert_eq!(to_json(change_set), fx["changeSet"]);

    let stopped = StoppedSessionDto {
        session: manual_session(),
        final_change_set: None,
        capture_error: Some(r"path does not exist or is not a directory: C:\repos\verity".into()),
    };
    assert_eq!(to_json(stopped), fx["stopped"]);
}

#[test]
fn session_request_fixtures_are_accepted() {
    let fx = fixture("session.json");
    let detected: StartSessionRequest = parse(&fx["startDetectedRequest"]);
    assert_eq!(detected.pid, Some(5976));
    assert!(detected.working_directory.is_none() && detected.external_id.is_none());

    let manual: StartSessionRequest = parse(&fx["startManualRequest"]);
    assert_eq!(manual.agent_type, AgentType::Other);
    assert_eq!(manual.pid, None);
    assert_eq!(manual.external_id.as_deref(), Some("my-run-1"));

    let stop: StopSessionRequest = parse(&fx["stopRequest"]);
    assert_eq!(stop.status, Some(SessionStatus::Failed));
}

// ---------------------------------------------------------------------------
// Verification
// ---------------------------------------------------------------------------

const RUN_ID: &str = "a11e0000-0000-4000-8000-000000000001";
const CHECK_ID: &str = "c4ec0000-0000-4000-8000-000000000002";
const WORKTREE: &str = r"C:\Users\me\AppData\Local\Verity\worktrees\7d0f9a521a64";
const TEST_HASH: &str = "5d41402abc4b2a76b9719d911017c5925d41402abc4b2a76b9719d911017c592";

#[test]
fn profile_dtos_match_the_fixtures() {
    use crate::ipc::verification::{
        ApproveProfileRequest, CommandInput, CreateProfileRequest, ProfileCommandDto, ProfileDto,
        SuggestionDto, UpdateProfileRequest,
    };
    let fx = fixture("verification.json");

    let profile = ProfileDto {
        id: uuid("9f0f11e0-0000-4000-8000-000000000001"),
        project_id: verity().id,
        name: "Default (pnpm)".into(),
        commands: vec![
            ProfileCommandDto {
                id: uuid("c0aa0000-0000-4000-8000-000000000001"),
                name: "pnpm test".into(),
                kind: CheckKind::Test,
                program: "pnpm".into(),
                args: vec!["run".into(), "test".into(), "--".into(), "a b".into()],
                working_dir: None,
                timeout_secs: 1800,
                hash: TEST_HASH.into(),
                approved: true,
                approved_at: Some("2026-11-29T08:00:00+00:00".into()),
            },
            ProfileCommandDto {
                id: uuid("c0aa0000-0000-4000-8000-000000000002"),
                name: "Web lint".into(),
                kind: CheckKind::Lint,
                program: r"node_modules\.bin\eslint.cmd".into(),
                args: vec![".".into()],
                working_dir: Some("packages/web".into()),
                timeout_secs: 600,
                hash: "e3b0c44298fc1c149afbf4c8996fb92427ae41e4649b934ca495991b7852b855".into(),
                approved: false,
                approved_at: None,
            },
        ],
        created_at: "2026-11-29T07:55:00+00:00".into(),
        updated_at: "2026-11-29T08:00:00+00:00".into(),
    };
    assert_eq!(to_json(profile), fx["profile"]);

    let suggestion = SuggestionDto {
        name: "Default (pnpm + cargo)".into(),
        sources: vec!["package.json scripts (pnpm)".into(), "Cargo.toml".into()],
        commands: vec![CommandInput {
            id: None,
            name: "cargo check".into(),
            kind: CheckKind::Typecheck,
            program: "cargo".into(),
            args: vec!["check".into(), "--workspace".into(), "--all-targets".into()],
            working_dir: None,
            timeout_secs: 1800,
        }],
    };
    assert_eq!(to_json(suggestion), fx["suggestion"]);

    let create: CreateProfileRequest = parse(&fx["createRequest"]);
    assert_eq!(create.commands[0].kind, CheckKind::Test);
    assert!(create.commands[0].id.is_none());
    let update: UpdateProfileRequest = parse(&fx["updateRequest"]);
    assert!(update.commands[0].id.is_some() && update.commands[1].id.is_none());
    assert_eq!(
        update.commands[1].working_dir.as_deref(),
        Some("packages/web")
    );
    let approve: ApproveProfileRequest = parse(&fx["approveRequest"]);
    assert_eq!(approve.approvals.len(), 1);
}

#[test]
fn run_dtos_match_the_fixtures() {
    use crate::ipc::verification::{
        CheckCommandDto, CheckDto, CheckOutputDto, RunDto, StartVerificationRequest,
        StartVerificationResponse,
    };
    let fx = fixture("verification.json");

    let run = RunDto {
        id: uuid(RUN_ID),
        task_id: uuid(TASK_ID),
        profile_id: Some(uuid("9f0f11e0-0000-4000-8000-000000000001")),
        profile_name: "Default (pnpm)".into(),
        isolation_mode: IsolationMode::Worktree,
        working_directory: WORKTREE.into(),
        status: RunStatus::Running,
        error: None,
        created_at: "2026-11-29T09:00:00+00:00".into(),
        started_at: Some("2026-11-29T09:00:01+00:00".into()),
        finished_at: None,
        checks: vec![
            CheckDto {
                id: uuid("c4ec0000-0000-4000-8000-000000000001"),
                position: 0,
                name: "Git diff".into(),
                kind: CheckKind::GitDiff,
                command: None,
                status: CheckStatus::Passed,
                exit_code: None,
                message: Some("2 file(s) changed, +12 −3 against baseline 08b4f15c0f".into()),
                output: Some(CheckOutputDto {
                    stdout: "diff --git a/src/login.rs b/src/login.rs\n".into(),
                    stderr: String::new(),
                    stdout_bytes: 41,
                    stderr_bytes: 0,
                    truncated: false,
                }),
                started_at: Some("2026-11-29T09:00:01+00:00".into()),
                finished_at: Some("2026-11-29T09:00:02+00:00".into()),
            },
            CheckDto {
                id: uuid(CHECK_ID),
                position: 1,
                name: "pnpm test".into(),
                kind: CheckKind::Test,
                command: Some(CheckCommandDto {
                    program: "pnpm".into(),
                    args: vec!["run".into(), "test".into(), "--".into(), "a b".into()],
                    working_dir: WORKTREE.into(),
                    timeout_secs: 1800,
                    hash: TEST_HASH.into(),
                }),
                status: CheckStatus::TimedOut,
                exit_code: None,
                message: Some("timed out after 1800 s; the process tree was ended".into()),
                output: None,
                started_at: Some("2026-11-29T09:00:02+00:00".into()),
                finished_at: None,
            },
        ],
    };
    assert_eq!(to_json(run), fx["run"]);

    let response = StartVerificationResponse {
        verification_run_id: uuid(RUN_ID),
        status: RunStatus::Queued,
    };
    assert_eq!(to_json(response), fx["startResponse"]);

    let with: StartVerificationRequest = parse(&fx["startRequest"]);
    assert_eq!(with.isolation_mode, IsolationMode::Worktree);
    assert!(with.profile_id.is_some());
    let without: StartVerificationRequest = parse(&fx["startRequestWithoutProfile"]);
    assert_eq!(without.isolation_mode, IsolationMode::CurrentDirectory);
    assert!(without.profile_id.is_none());
}

#[test]
fn verification_events_match_the_fixture() {
    use crate::events::{
        CheckCompletedEvent, CheckStartedEvent, LogChunkDto, StreamDto, VERIFICATION_EVENTS,
        VerificationCompletedEvent, VerificationFailedEvent, VerificationLogEvent,
        VerificationProgressEvent, VerificationStartedEvent,
    };
    let fx = fixture("events.json");
    let names: BTreeSet<String> = EVENTS
        .iter()
        .chain(VERIFICATION_EVENTS.iter())
        .map(|s| (*s).to_owned())
        .collect();
    assert_eq!(names, string_set(&fx["names"]));

    let (run, task, check) = (uuid(RUN_ID), uuid(TASK_ID), uuid(CHECK_ID));
    assert_eq!(
        to_json(VerificationStartedEvent {
            verification_run_id: run,
            task_id: task
        }),
        fx["verificationStarted"]
    );
    assert_eq!(
        to_json(VerificationProgressEvent {
            verification_run_id: run,
            current_step: "pnpm test".into(),
            completed_steps: 3,
            total_steps: 5,
        }),
        fx["verificationProgress"]
    );
    assert_eq!(
        to_json(CheckStartedEvent {
            verification_run_id: run,
            check_id: check,
            name: "pnpm test".into(),
        }),
        fx["checkStarted"]
    );
    assert_eq!(
        to_json(CheckCompletedEvent {
            verification_run_id: run,
            check_id: check,
            name: "pnpm test".into(),
            status: CheckStatus::Failed,
            exit_code: Some(1),
            message: Some("exited with code 1".into()),
        }),
        fx["checkCompleted"]
    );
    assert_eq!(
        to_json(VerificationLogEvent {
            verification_run_id: run,
            chunks: vec![
                LogChunkDto {
                    check_id: check,
                    stream: StreamDto::Stdout,
                    text: "✓ login works\n".into(),
                },
                LogChunkDto {
                    check_id: check,
                    stream: StreamDto::Stderr,
                    text: "warning: deprecated\n".into(),
                },
            ],
        }),
        fx["verificationLog"]
    );
    assert_eq!(
        to_json(VerificationCompletedEvent {
            verification_run_id: run,
            task_id: task,
            status: RunStatus::Cancelled,
            passed: 2,
            failed: 1,
            timed_out: 0,
            skipped: 1,
            cancelled: 1,
        }),
        fx["verificationCompleted"]
    );
    assert_eq!(
        to_json(VerificationFailedEvent {
            verification_run_id: run,
            task_id: task,
            error: r"the checkout C:\repos\gone no longer exists".into(),
        }),
        fx["verificationFailed"]
    );
}

#[test]
fn approval_required_errors_name_the_commands() {
    let (profile, command) = (Uuid::nil(), uuid(CHECK_ID));
    let err = IpcError::from(ApplicationError::ApprovalRequired {
        profile_id: profile,
        commands: vec![command],
    });
    assert_eq!(err.code, "approval_required");
    assert_eq!(
        err.details,
        Some(json!({ "profileId": profile, "commandIds": [command] }))
    );
}

#[test]
fn criteria_dtos_match_the_fixtures() {
    use chrono::DateTime;
    use verity_application::RunEvaluation;
    use verity_domain::{
        CheckSupport, CheckTarget, CriterionEvaluation, CriterionReview, FoundCheck, Reason,
        ReviewOutcome, Verdict,
    };

    use crate::ipc::criteria::{
        CheckTargetDto, CriterionChecksDto, ReviewCriterionRequest, ReviewDto, RunEvaluationDto,
        SetCriterionChecksRequest,
    };
    let fx = fixture("criteria.json");
    let (c1, c2) = (
        uuid("a1c2d3e4-0000-4000-8000-000000000001"),
        uuid("a1c2d3e4-0000-4000-8000-000000000002"),
    );
    let (tests, lint) = (
        uuid("c0aa0000-0000-4000-8000-000000000001"),
        uuid("c0aa0000-0000-4000-8000-000000000002"),
    );

    let list = vec![
        CriterionChecksDto {
            criterion_id: c1,
            targets: vec![
                CheckTarget::Command(tests).into(),
                CheckTarget::Builtin(CheckKind::GitDiff).into(),
            ],
        },
        CriterionChecksDto {
            criterion_id: c2,
            targets: vec![],
        },
    ];
    assert_eq!(to_json(list), fx["checksList"]);

    let set: SetCriterionChecksRequest = parse(&fx["setRequest"]);
    assert_eq!(
        set.targets,
        [
            CheckTargetDto::Command { command_id: tests },
            CheckTargetDto::Builtin {
                kind: CheckKind::ChangedFiles
            }
        ]
    );
    let review_request: ReviewCriterionRequest = parse(&fx["reviewRequest"]);
    assert_eq!(review_request.outcome, ReviewOutcome::Failed);

    let review = CriterionReview {
        id: uuid("4e71e000-0000-4000-8000-000000000001"),
        run_id: uuid(RUN_ID),
        criterion_id: c2,
        outcome: ReviewOutcome::Failed,
        note: "The reset link expires after 1 minute, not 24 hours.".into(),
        criterion_description: "Reset links expire after 24 hours".into(),
        verification_method: VerificationMethod::Manual,
        reviewed_at: DateTime::parse_from_rfc3339("2026-11-29T09:30:00+00:00")
            .unwrap()
            .to_utc(),
    };
    assert_eq!(to_json(ReviewDto::from(review.clone())), fx["review"]);

    let evaluation = RunEvaluation {
        run_id: uuid(RUN_ID),
        task_id: uuid(TASK_ID),
        verdict: Verdict::NotVerified,
        criteria: vec![
            CriterionEvaluation {
                criterion_id: c1,
                status: CriterionStatus::Inconclusive,
                reasons: vec![
                    Reason::EvidenceChanged {
                        check: "pnpm test".into(),
                    },
                    Reason::CheckNotRun {
                        check: "Web lint".into(),
                    },
                ],
                checks: vec![
                    CheckSupport {
                        target: CheckTarget::Command(tests),
                        label: "pnpm test".into(),
                        found: Some(FoundCheck {
                            check_id: uuid(CHECK_ID),
                            status: CheckStatus::Passed,
                            evidence_intact: false,
                        }),
                    },
                    CheckSupport {
                        target: CheckTarget::Command(lint),
                        label: "Web lint".into(),
                        found: None,
                    },
                ],
                review: None,
            },
            CriterionEvaluation {
                criterion_id: c2,
                status: CriterionStatus::Failed,
                reasons: vec![Reason::ReviewFailed],
                checks: vec![],
                review: Some(review),
            },
        ],
    };
    assert_eq!(
        to_json(RunEvaluationDto::from(evaluation)),
        fx["evaluation"]
    );
    assert_eq!(json!(Verdict::PartiallyVerified), "partially_verified");

    // Every variant once; a new one fails to compile here until listed.
    let check = || "c".to_owned();
    let all = [
        Reason::NoCheckMapped,
        Reason::CheckNotRun { check: check() },
        Reason::CheckPassed { check: check() },
        Reason::CheckFailed {
            check: check(),
            status: CheckStatus::Failed,
        },
        Reason::EvidenceChanged { check: check() },
        Reason::ReviewRequired,
        Reason::ReviewPassed,
        Reason::ReviewFailed,
        Reason::ReviewOutdated,
    ];
    for r in &all {
        match r {
            Reason::NoCheckMapped
            | Reason::CheckNotRun { .. }
            | Reason::CheckPassed { .. }
            | Reason::CheckFailed { .. }
            | Reason::EvidenceChanged { .. }
            | Reason::ReviewRequired
            | Reason::ReviewPassed
            | Reason::ReviewFailed
            | Reason::ReviewOutdated => {}
        }
    }
    let codes: BTreeSet<String> = all.iter().map(|r| r.code().to_owned()).collect();
    assert_eq!(codes, string_set(&fx["reasonCodes"]));
}
