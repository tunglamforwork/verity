//! Running a planned verification: one check after another, each through
//! the safe process runner, with a status machine per check.

use std::future::Future;
use std::time::Duration;

use tokio_util::sync::CancellationToken;
use uuid::Uuid;
use verity_domain::{
    CheckKind, CheckOutput, CheckResult, CheckStatus, DomainError, RunStatus, VerificationCheck,
    VerificationRun,
};
use verity_process_runner::{Outcome, ProcessRunner, ProcessSpec, Stream, Termination};

/// What a built-in check found.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct BuiltinOutcome {
    pub passed: bool,
    /// One line for the check list.
    pub message: String,
    /// The detail, kept as the check's output (a patch, a file list).
    pub output: String,
}

/// What the engine needs from its caller: persistence and events around
/// each check, live output, and the built-in Git checks.
pub trait RunHooks: Send + Sync {
    fn check_started(&self, check: &VerificationCheck) -> impl Future<Output = ()> + Send;

    /// A decoded chunk of a running check's output. Called synchronously
    /// from the output reader: keep it cheap.
    fn output(&self, check_id: Uuid, stream: Stream, text: &str);

    /// `completed` of `total` checks are now finished.
    fn check_finished(
        &self,
        check: &VerificationCheck,
        completed: usize,
        total: usize,
    ) -> impl Future<Output = ()> + Send;

    fn builtin(&self, kind: CheckKind) -> impl Future<Output = BuiltinOutcome> + Send;
}

/// Run every check of a `Running` run in order, then finish it:
/// `Completed` when every check ran, `Cancelled` when `cancel` fired (the
/// running check ends as `Cancelled`, the rest are skipped).
///
/// A failing check does not stop the run: each check is independent
/// evidence.
pub async fn execute<H: RunHooks>(
    run: &mut VerificationRun,
    runner: &ProcessRunner,
    hooks: &H,
    cancel: &CancellationToken,
) -> Result<RunStatus, DomainError> {
    let total = run.checks.len();
    for index in 0..total {
        if cancel.is_cancelled() {
            break;
        }
        run.checks[index].start()?;
        hooks.check_started(&run.checks[index]).await;

        let result = match run.checks[index].kind {
            kind if kind.is_builtin() => builtin(hooks, kind).await,
            _ => command(&run.checks[index], runner, hooks, cancel).await,
        };
        run.checks[index].complete(result)?;
        let completed = run.finished_checks();
        hooks
            .check_finished(&run.checks[index], completed, total)
            .await;
    }
    let status = if cancel.is_cancelled() {
        RunStatus::Cancelled
    } else {
        RunStatus::Completed
    };
    let error = (status == RunStatus::Cancelled).then(|| "cancelled by the user".to_owned());
    run.finish(status, error)?;
    Ok(status)
}

async fn builtin<H: RunHooks>(hooks: &H, kind: CheckKind) -> CheckResult {
    let found = hooks.builtin(kind).await;
    CheckResult {
        status: if found.passed {
            CheckStatus::Passed
        } else {
            CheckStatus::Failed
        },
        exit_code: None,
        message: Some(found.message),
        output: CheckOutput {
            stdout_bytes: found.output.len() as u64,
            stdout: found.output,
            ..CheckOutput::default()
        },
    }
}

async fn command<H: RunHooks>(
    check: &VerificationCheck,
    runner: &ProcessRunner,
    hooks: &H,
    cancel: &CancellationToken,
) -> CheckResult {
    let Some(cmd) = check.command.as_ref() else {
        return failed(format!("{} check has no command", check.kind));
    };
    let spec = ProcessSpec::new(&cmd.program, &cmd.working_dir)
        .args(&cmd.args)
        .timeout(Duration::from_secs(u64::from(cmd.timeout_secs)));
    let id = check.id;
    match runner
        .run(&spec, cancel, |stream, text| hooks.output(id, stream, text))
        .await
    {
        Ok(outcome) => from_outcome(outcome, cmd.timeout_secs),
        // It never started: say why, as the check's result.
        Err(err) => failed(err.to_string()),
    }
}

fn from_outcome(out: Outcome, timeout_secs: u32) -> CheckResult {
    let (status, exit_code, message) = match out.termination {
        Termination::Exited { code: 0 } => (CheckStatus::Passed, Some(0), None),
        Termination::Exited { code } => (
            CheckStatus::Failed,
            Some(code),
            Some(format!("exited with code {code}")),
        ),
        Termination::TimedOut => (
            CheckStatus::TimedOut,
            None,
            Some(format!(
                "timed out after {timeout_secs} s; the process tree was ended"
            )),
        ),
        Termination::Cancelled => (
            CheckStatus::Cancelled,
            None,
            Some("cancelled; the process tree was ended".into()),
        ),
    };
    CheckResult {
        status,
        exit_code,
        message,
        output: CheckOutput {
            truncated: out.stdout.truncated || out.stderr.truncated,
            stdout_bytes: out.stdout.total_bytes,
            stderr_bytes: out.stderr.total_bytes,
            stdout: out.stdout.text,
            stderr: out.stderr.text,
        },
    }
}

fn failed(message: String) -> CheckResult {
    CheckResult {
        status: CheckStatus::Failed,
        exit_code: None,
        message: Some(message),
        output: CheckOutput::default(),
    }
}
