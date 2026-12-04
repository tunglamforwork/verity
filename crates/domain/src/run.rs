//! Verification runs and their checks: what ran, where, and how it ended.

use std::fmt;
use std::path::PathBuf;

use chrono::{DateTime, SubsecRound, Utc};
use serde::{Deserialize, Serialize};
use uuid::Uuid;

use crate::error::{DomainError, DomainResult};
use crate::profile::CheckKind;
use crate::task::{Task, TaskStatus};

/// Where a run's checks execute.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum IsolationMode {
    /// The task's Git worktree. Keeps checks away from the user's own
    /// checkout; it is not a sandbox.
    Worktree,
    /// The project's main checkout. Checks there can interfere with work in
    /// progress (build outputs, lock files, a dev server's port).
    CurrentDirectory,
}

impl IsolationMode {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Worktree => "worktree",
            Self::CurrentDirectory => "current_directory",
        }
    }

    pub fn parse(s: &str) -> Option<Self> {
        match s {
            "worktree" => Some(Self::Worktree),
            "current_directory" => Some(Self::CurrentDirectory),
            _ => None,
        }
    }
}

/// `Queued → Running → Completed | Failed | Cancelled`; a queued run can
/// also be cancelled or fail before it starts.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum RunStatus {
    Queued,
    Running,
    /// Every check ran (whatever their results).
    Completed,
    /// The run itself could not proceed, for example its checkout vanished.
    Failed,
    Cancelled,
}

impl RunStatus {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Queued => "queued",
            Self::Running => "running",
            Self::Completed => "completed",
            Self::Failed => "failed",
            Self::Cancelled => "cancelled",
        }
    }

    pub fn parse(s: &str) -> Option<Self> {
        [
            Self::Queued,
            Self::Running,
            Self::Completed,
            Self::Failed,
            Self::Cancelled,
        ]
        .into_iter()
        .find(|v| v.as_str() == s)
    }

    pub fn is_finished(self) -> bool {
        matches!(self, Self::Completed | Self::Failed | Self::Cancelled)
    }
}

impl fmt::Display for RunStatus {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.as_str())
    }
}

/// `Queued → Running → Passed | Failed | TimedOut | Cancelled`, or
/// `Queued → Skipped` when the run ends before reaching it.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum CheckStatus {
    Queued,
    Running,
    Passed,
    Failed,
    Skipped,
    TimedOut,
    /// Stopped mid-run by a cancel (or by Verity closing).
    Cancelled,
}

impl CheckStatus {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Queued => "queued",
            Self::Running => "running",
            Self::Passed => "passed",
            Self::Failed => "failed",
            Self::Skipped => "skipped",
            Self::TimedOut => "timed_out",
            Self::Cancelled => "cancelled",
        }
    }

    pub fn parse(s: &str) -> Option<Self> {
        [
            Self::Queued,
            Self::Running,
            Self::Passed,
            Self::Failed,
            Self::Skipped,
            Self::TimedOut,
            Self::Cancelled,
        ]
        .into_iter()
        .find(|v| v.as_str() == s)
    }

    pub fn is_finished(self) -> bool {
        !matches!(self, Self::Queued | Self::Running)
    }
}

impl fmt::Display for CheckStatus {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.as_str())
    }
}

/// The exact command a check ran, copied from the profile at plan time.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CheckCommand {
    pub program: String,
    pub args: Vec<String>,
    /// Absolute folder the process ran in.
    pub working_dir: PathBuf,
    pub timeout_secs: u32,
    /// The approved hash it ran under.
    pub hash: String,
    /// The profile command it was planned from, which criteria map to.
    /// `None` for checks recorded before this was kept.
    pub command_id: Option<Uuid>,
}

/// What a check kept of its output. Bounded; `truncated` says bytes were
/// dropped from the middle of a stream.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct CheckOutput {
    pub stdout: String,
    pub stderr: String,
    pub stdout_bytes: u64,
    pub stderr_bytes: u64,
    pub truncated: bool,
}

/// How a started check ended.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CheckResult {
    pub status: CheckStatus,
    pub exit_code: Option<i32>,
    pub message: Option<String>,
    pub output: CheckOutput,
}

/// One step of a run: a built-in Git check, or one profile command.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct VerificationCheck {
    pub id: Uuid,
    pub run_id: Uuid,
    pub position: u32,
    pub name: String,
    pub kind: CheckKind,
    /// `None` for built-in checks.
    pub command: Option<CheckCommand>,
    pub status: CheckStatus,
    pub exit_code: Option<i32>,
    /// A one-line explanation: why it failed, was skipped, or what it found.
    pub message: Option<String>,
    /// Loaded with the run; lists of runs leave it out (`None`).
    pub output: Option<CheckOutput>,
    pub started_at: Option<DateTime<Utc>>,
    pub finished_at: Option<DateTime<Utc>>,
}

impl VerificationCheck {
    pub fn start(&mut self) -> DomainResult<()> {
        self.transition(CheckStatus::Running)?;
        self.started_at = Some(now());
        Ok(())
    }

    /// End a running check.
    pub fn complete(&mut self, result: CheckResult) -> DomainResult<()> {
        if !matches!(
            result.status,
            CheckStatus::Passed
                | CheckStatus::Failed
                | CheckStatus::TimedOut
                | CheckStatus::Cancelled
        ) || self.status != CheckStatus::Running
        {
            return Err(DomainError::InvalidCheckTransition {
                from: self.status,
                to: result.status,
            });
        }
        self.status = result.status;
        self.exit_code = result.exit_code;
        self.message = result.message;
        self.output = Some(result.output);
        self.finished_at = Some(now());
        Ok(())
    }

    /// A queued check the run never reached.
    pub fn skip(&mut self, reason: impl Into<String>) -> DomainResult<()> {
        self.transition(CheckStatus::Skipped)?;
        self.message = Some(reason.into());
        self.finished_at = Some(now());
        Ok(())
    }

    fn transition(&mut self, to: CheckStatus) -> DomainResult<()> {
        let ok = matches!(
            (self.status, to),
            (
                CheckStatus::Queued,
                CheckStatus::Running | CheckStatus::Skipped
            )
        );
        if !ok {
            return Err(DomainError::InvalidCheckTransition {
                from: self.status,
                to,
            });
        }
        self.status = to;
        Ok(())
    }
}

/// A check as planned, before it belongs to a run.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PlannedCheck {
    pub name: String,
    pub kind: CheckKind,
    pub command: Option<CheckCommand>,
}

/// One independent attempt to verify a task.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct VerificationRun {
    pub id: Uuid,
    pub task_id: Uuid,
    pub profile_id: Option<Uuid>,
    pub profile_name: String,
    pub isolation_mode: IsolationMode,
    /// Top level of the checkout the checks run in.
    pub working_directory: PathBuf,
    pub status: RunStatus,
    pub error: Option<String>,
    pub created_at: DateTime<Utc>,
    pub started_at: Option<DateTime<Utc>>,
    pub finished_at: Option<DateTime<Utc>>,
    /// In execution order.
    pub checks: Vec<VerificationCheck>,
}

impl VerificationRun {
    /// Queue a run of `plan` for `task`. Only an active or completed task,
    /// which has a baseline to compare against, can be verified.
    pub fn queue(
        task: &Task,
        profile: Option<(Uuid, String)>,
        isolation_mode: IsolationMode,
        working_directory: PathBuf,
        plan: Vec<PlannedCheck>,
    ) -> DomainResult<Self> {
        if !matches!(task.status, TaskStatus::Active | TaskStatus::Completed) {
            return Err(DomainError::TaskNotVerifiable(task.status));
        }
        if task.baseline.is_none() {
            return Err(DomainError::NoBaseline);
        }
        let id = Uuid::new_v4();
        let checks = plan
            .into_iter()
            .enumerate()
            .map(|(i, p)| VerificationCheck {
                id: Uuid::new_v4(),
                run_id: id,
                position: i as u32,
                name: p.name,
                kind: p.kind,
                command: p.command,
                status: CheckStatus::Queued,
                exit_code: None,
                message: None,
                output: None,
                started_at: None,
                finished_at: None,
            })
            .collect();
        let (profile_id, profile_name) = match profile {
            Some((id, name)) => (Some(id), name),
            None => (None, BUILTIN_ONLY.to_owned()),
        };
        Ok(Self {
            id,
            task_id: task.id,
            profile_id,
            profile_name,
            isolation_mode,
            working_directory,
            status: RunStatus::Queued,
            error: None,
            created_at: now(),
            started_at: None,
            finished_at: None,
            checks,
        })
    }

    pub fn start(&mut self) -> DomainResult<()> {
        if self.status != RunStatus::Queued {
            return Err(DomainError::InvalidRunTransition {
                from: self.status,
                to: RunStatus::Running,
            });
        }
        self.status = RunStatus::Running;
        self.started_at = Some(now());
        Ok(())
    }

    /// End the run. Checks it never reached are marked skipped.
    pub fn finish(&mut self, status: RunStatus, error: Option<String>) -> DomainResult<()> {
        let ok = match (self.status, status) {
            (RunStatus::Running, RunStatus::Completed) => {
                self.checks.iter().all(|c| c.status.is_finished())
            }
            (RunStatus::Queued | RunStatus::Running, RunStatus::Failed | RunStatus::Cancelled) => {
                true
            }
            _ => false,
        };
        if !ok {
            return Err(DomainError::InvalidRunTransition {
                from: self.status,
                to: status,
            });
        }
        let reason = match status {
            RunStatus::Cancelled => "run cancelled",
            _ => "run ended before this check",
        };
        for check in &mut self.checks {
            if check.status == CheckStatus::Queued {
                check.skip(reason)?;
            }
        }
        self.status = status;
        self.error = error;
        self.finished_at = Some(now());
        Ok(())
    }

    /// Checks that have finished, for progress.
    pub fn finished_checks(&self) -> usize {
        self.checks
            .iter()
            .filter(|c| c.status.is_finished())
            .count()
    }

    pub fn count(&self, status: CheckStatus) -> usize {
        self.checks.iter().filter(|c| c.status == status).count()
    }
}

/// Profile name recorded for a run with only the built-in Git checks.
pub const BUILTIN_ONLY: &str = "Built-in checks";

fn now() -> DateTime<Utc> {
    Utc::now().trunc_subsecs(6)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{Baseline, CriterionDraft, VerificationMethod};

    fn task(status: TaskStatus) -> Task {
        let mut t = Task::new(
            Uuid::new_v4(),
            "t",
            "",
            vec![CriterionDraft::new("a", VerificationMethod::Automated)],
        )
        .unwrap();
        if status != TaskStatus::Draft {
            t.start(Baseline::default()).unwrap();
        }
        match status {
            TaskStatus::Completed => t.complete().unwrap(),
            TaskStatus::Archived => t.archive().unwrap(),
            _ => {}
        }
        t
    }

    fn plan() -> Vec<PlannedCheck> {
        vec![
            PlannedCheck {
                name: "Git diff".into(),
                kind: CheckKind::GitDiff,
                command: None,
            },
            PlannedCheck {
                name: "Tests".into(),
                kind: CheckKind::Test,
                command: Some(CheckCommand {
                    program: "pnpm".into(),
                    args: vec!["test".into()],
                    working_dir: PathBuf::from(r"C:\repo"),
                    timeout_secs: 60,
                    hash: "h".into(),
                    command_id: None,
                }),
            },
        ]
    }

    fn run() -> VerificationRun {
        VerificationRun::queue(
            &task(TaskStatus::Active),
            None,
            IsolationMode::Worktree,
            PathBuf::from(r"C:\repo"),
            plan(),
        )
        .unwrap()
    }

    fn passed() -> CheckResult {
        CheckResult {
            status: CheckStatus::Passed,
            exit_code: Some(0),
            message: None,
            output: CheckOutput::default(),
        }
    }

    #[test]
    fn a_run_queues_its_checks_in_order() {
        let r = run();
        assert_eq!(r.status, RunStatus::Queued);
        assert_eq!(r.profile_name, BUILTIN_ONLY);
        assert_eq!(
            r.checks.iter().map(|c| c.position).collect::<Vec<_>>(),
            [0, 1]
        );
        assert!(
            r.checks
                .iter()
                .all(|c| c.status == CheckStatus::Queued && c.run_id == r.id)
        );
    }

    #[test]
    fn only_started_tasks_can_be_verified() {
        for status in [TaskStatus::Draft, TaskStatus::Archived] {
            let err = VerificationRun::queue(
                &task(status),
                None,
                IsolationMode::Worktree,
                PathBuf::new(),
                vec![],
            )
            .unwrap_err();
            assert_eq!(err, DomainError::TaskNotVerifiable(status));
        }
        assert!(
            VerificationRun::queue(
                &task(TaskStatus::Completed),
                None,
                IsolationMode::CurrentDirectory,
                PathBuf::new(),
                vec![]
            )
            .is_ok()
        );
        let mut no_baseline = task(TaskStatus::Active);
        no_baseline.baseline = None;
        assert_eq!(
            VerificationRun::queue(
                &no_baseline,
                None,
                IsolationMode::Worktree,
                PathBuf::new(),
                vec![]
            )
            .unwrap_err(),
            DomainError::NoBaseline
        );
    }

    #[test]
    fn checks_follow_their_status_machine() {
        let mut r = run();
        let c = &mut r.checks[0];
        assert!(matches!(
            c.complete(passed()),
            Err(DomainError::InvalidCheckTransition { .. })
        ));
        c.start().unwrap();
        assert!(c.started_at.is_some());
        assert_eq!(
            c.start(),
            Err(DomainError::InvalidCheckTransition {
                from: CheckStatus::Running,
                to: CheckStatus::Running
            })
        );
        assert!(c.skip("x").is_err());
        let mut bad = passed();
        bad.status = CheckStatus::Skipped;
        assert!(c.complete(bad).is_err());
        c.complete(passed()).unwrap();
        assert_eq!(c.status, CheckStatus::Passed);
        assert!(c.finished_at.is_some() && c.output.is_some());
        assert!(c.complete(passed()).is_err());
    }

    #[test]
    fn finishing_skips_what_was_never_reached() {
        let mut r = run();
        assert_eq!(
            r.finish(RunStatus::Completed, None),
            Err(DomainError::InvalidRunTransition {
                from: RunStatus::Queued,
                to: RunStatus::Completed
            })
        );
        r.start().unwrap();
        assert!(r.start().is_err());
        // Completed needs every check finished.
        assert!(r.finish(RunStatus::Completed, None).is_err());
        r.checks[0].start().unwrap();
        r.checks[0].complete(passed()).unwrap();
        r.finish(RunStatus::Cancelled, Some("cancelled by the user".into()))
            .unwrap();
        assert_eq!(r.checks[1].status, CheckStatus::Skipped);
        assert_eq!(r.checks[1].message.as_deref(), Some("run cancelled"));
        assert_eq!(r.finished_checks(), 2);
        assert_eq!(r.count(CheckStatus::Passed), 1);
        assert!(
            r.finish(RunStatus::Failed, None).is_err(),
            "already finished"
        );
    }

    #[test]
    fn a_queued_run_can_fail_or_be_cancelled_before_starting() {
        let mut r = run();
        r.finish(RunStatus::Failed, Some("checkout missing".into()))
            .unwrap();
        assert!(r.checks.iter().all(|c| c.status == CheckStatus::Skipped));
        assert!(r.status.is_finished());
    }

    #[test]
    fn statuses_round_trip() {
        for s in ["queued", "running", "completed", "failed", "cancelled"] {
            assert_eq!(RunStatus::parse(s).unwrap().as_str(), s);
        }
        for s in [
            "queued",
            "running",
            "passed",
            "failed",
            "skipped",
            "timed_out",
            "cancelled",
        ] {
            assert_eq!(CheckStatus::parse(s).unwrap().as_str(), s);
        }
        for s in ["worktree", "current_directory"] {
            assert_eq!(IsolationMode::parse(s).unwrap().as_str(), s);
        }
        assert_eq!(RunStatus::parse("done"), None);
        assert_eq!(CheckStatus::parse("ok"), None);
        assert_eq!(IsolationMode::parse("container"), None);
    }
}
