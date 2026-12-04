use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use tokio::sync::{Notify, OnceCell, Semaphore};
use tokio_util::sync::CancellationToken;
use uuid::Uuid;
use verity_domain::{
    CheckKind, CheckResult, CheckStatus, IsolationMode, Project, RunStatus, Task,
    VerificationCheck, VerificationRun,
};
use verity_git::{ChangeSnapshot, FileChangeKind, GitInspector};
use verity_process_runner::ProcessRunner;
use verity_storage::{
    ProfileRepository, ProjectRepository, RunRepository, TaskRepository, WorktreeRepository,
};
use verity_verification::{
    BuiltinOutcome, LogBatcher, LogChunk, PlanError, RunHooks, Stream, build_plan, execute,
};

use crate::error::{ApplicationError, ApplicationResult};
use crate::evidence::{EvidenceService, RunContext};

/// Bytes of the patch kept as the Git diff check's output.
const PATCH_LIMIT: usize = 1024 * 1024;
/// How often live output is sent to the UI.
const LOG_FLUSH_INTERVAL: Duration = Duration::from_millis(100);

/// Where a run's progress goes (the desktop shell turns these into Tauri
/// events). Called from background tasks; keep each call cheap.
pub trait VerificationEvents: Send + Sync + 'static {
    fn started(&self, run: &VerificationRun);
    fn progress(&self, run_id: Uuid, step: &str, completed: usize, total: usize);
    fn check_started(&self, run_id: Uuid, check: &VerificationCheck);
    fn check_completed(&self, run_id: Uuid, check: &VerificationCheck);
    /// A batch of live output, in arrival order.
    fn log(&self, run_id: Uuid, chunks: Vec<LogChunk>);
    /// The run ended: `Completed` or `Cancelled`.
    fn completed(&self, run: &VerificationRun);
    /// The run could not proceed.
    fn failed(&self, run: &VerificationRun, error: &str);
}

/// Independent verification of a task: queue a run of a profile's checks
/// against the task's worktree or the project checkout, execute it in the
/// background one run at a time, and persist every check as it finishes.
#[derive(Clone)]
pub struct VerificationService<G> {
    runs: RunRepository,
    profiles: ProfileRepository,
    tasks: TaskRepository,
    projects: ProjectRepository,
    worktrees: WorktreeRepository,
    git: G,
    runner: ProcessRunner,
    events: Arc<dyn VerificationEvents>,
    evidence: EvidenceService,
    /// Cancel handles of queued and running runs.
    active: Arc<Mutex<HashMap<Uuid, CancellationToken>>>,
    /// One run executes at a time; the rest wait `Queued`.
    gate: Arc<Semaphore>,
    /// Serializes the "is a run already active for this task?" check with
    /// the insert that follows it.
    starting: Arc<tokio::sync::Mutex<()>>,
}

impl<G> std::fmt::Debug for VerificationService<G> {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("VerificationService")
            .finish_non_exhaustive()
    }
}

impl<G: GitInspector + Clone + 'static> VerificationService<G> {
    #[allow(clippy::too_many_arguments)]
    pub fn new(
        runs: RunRepository,
        profiles: ProfileRepository,
        tasks: TaskRepository,
        projects: ProjectRepository,
        worktrees: WorktreeRepository,
        git: G,
        runner: ProcessRunner,
        events: Arc<dyn VerificationEvents>,
        evidence: EvidenceService,
    ) -> Self {
        Self {
            runs,
            profiles,
            tasks,
            projects,
            worktrees,
            git,
            runner,
            events,
            evidence,
            active: Arc::default(),
            gate: Arc::new(Semaphore::new(1)),
            starting: Arc::default(),
        }
    }

    /// Validate and queue a run, then return at once; the checks execute in
    /// the background.
    ///
    /// Refuses when Verity is elevated, when the task already has a run in
    /// progress, when a profile command is not approved as it stands now
    /// ([`ApplicationError::ApprovalRequired`]), or when a command's folder
    /// or program resolves outside the checkout.
    pub async fn start(
        &self,
        task_id: Uuid,
        profile_id: Option<Uuid>,
        isolation: IsolationMode,
    ) -> ApplicationResult<VerificationRun> {
        let task = self.task(task_id).await?;
        let project = self.project(task.project_id).await?;
        let profile = match profile_id {
            Some(id) => {
                let p = self
                    .profiles
                    .get(id)
                    .await?
                    .filter(|p| p.project_id == task.project_id)
                    .ok_or(ApplicationError::ProfileNotFound(id))?;
                Some(p)
            }
            None => None,
        };
        if self.runner.refuses_elevated() {
            return Err(ApplicationError::Elevated);
        }
        let checkout = match isolation {
            IsolationMode::Worktree => {
                self.worktrees
                    .get(task_id)
                    .await?
                    .ok_or(ApplicationError::WorktreeNotFound(task_id))?
                    .path
            }
            IsolationMode::CurrentDirectory => project.root_path.clone(),
        };

        let planned = {
            let profile = profile.clone();
            let checkout = checkout.clone();
            tokio::task::spawn_blocking(move || build_plan(profile.as_ref(), &checkout))
                .await
                .map_err(|e| ApplicationError::Internal(format!("planning failed: {e}")))?
        };
        let plan = match planned {
            Ok(plan) => plan,
            Err(PlanError::Unapproved(commands)) => {
                return Err(ApplicationError::ApprovalRequired {
                    profile_id: profile_id.unwrap_or_default(),
                    commands,
                });
            }
            Err(PlanError::Path(err)) => return Err(ApplicationError::Path(err)),
        };
        let run = VerificationRun::queue(
            &task,
            profile.map(|p| (p.id, p.name)),
            isolation,
            checkout,
            plan,
        )?;

        {
            let _guard = self.starting.lock().await;
            if let Some(active) = self
                .runs
                .list_active()
                .await?
                .into_iter()
                .find(|r| r.task_id == task_id)
            {
                return Err(ApplicationError::RunInProgress(active.id));
            }
            self.runs.insert(&run).await?;
        }

        let cancel = CancellationToken::new();
        self.lock_active().insert(run.id, cancel.clone());
        let this = self.clone();
        let baseline = task.baseline.and_then(|b| b.commit);
        let queued = run.clone();
        tokio::spawn(async move { this.drive(queued, baseline, cancel).await });
        Ok(run)
    }

    /// Ask a queued or running run to stop. The process tree of the running
    /// check is ended; the run then finishes as `Cancelled`.
    pub async fn cancel(&self, run_id: Uuid) -> ApplicationResult<()> {
        if let Some(token) = self.lock_active().get(&run_id) {
            token.cancel();
            return Ok(());
        }
        let run = self.get(run_id).await?;
        Err(ApplicationError::RunFinished(run.id))
    }

    /// A run with every check and its retained output.
    pub async fn get(&self, run_id: Uuid) -> ApplicationResult<VerificationRun> {
        self.runs
            .get(run_id)
            .await?
            .ok_or(ApplicationError::RunNotFound(run_id))
    }

    /// A task's runs, newest first, without check output.
    pub async fn list(&self, task_id: Uuid) -> ApplicationResult<Vec<VerificationRun>> {
        self.task(task_id).await?;
        Ok(self.runs.list_by_task(task_id).await?)
    }

    /// At startup: runs left queued or running by a previous session can
    /// never finish (their processes died with it, through the job
    /// object). Mark them failed. Returns how many.
    pub async fn recover(&self) -> ApplicationResult<usize> {
        let mut recovered = 0;
        for mut run in self.runs.list_active().await? {
            if self.lock_active().contains_key(&run.id) {
                continue;
            }
            for check in &mut run.checks {
                if check.status == CheckStatus::Running {
                    check.complete(CheckResult {
                        status: CheckStatus::Cancelled,
                        exit_code: None,
                        message: Some("Verity closed while this check was running".into()),
                        output: check.output.clone().unwrap_or_default(),
                    })?;
                }
            }
            run.finish(
                RunStatus::Failed,
                Some("Verity closed before the run finished".into()),
            )?;
            self.runs.save(&run).await?;
            recovered += 1;
        }
        Ok(recovered)
    }

    async fn drive(
        &self,
        mut run: VerificationRun,
        baseline: Option<String>,
        cancel: CancellationToken,
    ) {
        let permit = tokio::select! {
            permit = self.gate.clone().acquire_owned() => permit.ok(),
            _ = cancel.cancelled() => None,
        };
        let outcome = match permit {
            None => {
                self.end(
                    &mut run,
                    RunStatus::Cancelled,
                    "cancelled before it started",
                )
                .await
            }
            Some(_permit) => self.execute(&mut run, baseline.clone(), &cancel).await,
        };
        if let Err(err) = outcome {
            tracing::error!(%err, run = %run.id, "verification run could not be recorded");
        }
        // A run that started gets a manifest of its checks and artifacts.
        if run.started_at.is_some()
            && let Err(err) = self
                .evidence
                .record_manifest(&run, baseline.as_deref())
                .await
        {
            tracing::error!(%err, run = %run.id, "could not write the run's evidence manifest");
        }
        self.lock_active().remove(&run.id);
    }

    async fn execute(
        &self,
        run: &mut VerificationRun,
        baseline: Option<String>,
        cancel: &CancellationToken,
    ) -> ApplicationResult<()> {
        if !run.working_directory.is_dir() {
            let msg = format!(
                "the checkout {} no longer exists",
                run.working_directory.display()
            );
            return self.end(run, RunStatus::Failed, &msg).await;
        }
        run.start()?;
        self.runs.save(run).await?;
        self.events.started(run);
        self.events
            .progress(run.id, "starting", 0, run.checks.len());

        let hooks = Hooks {
            svc: self,
            run_id: run.id,
            context: RunContext {
                task_id: run.task_id,
                run_id: run.id,
                checkout: run.working_directory.display().to_string(),
                baseline_commit: baseline.clone(),
            },
            checkout: run.working_directory.clone(),
            baseline,
            snapshot: OnceCell::new(),
            logs: Mutex::new(LogBatcher::default()),
            flush_now: Notify::new(),
        };
        // Run the checks, sending live output every tick (or sooner when a
        // batch fills up).
        let result = {
            let work = execute(run, &self.runner, &hooks, cancel);
            tokio::pin!(work);
            let mut tick = tokio::time::interval(LOG_FLUSH_INTERVAL);
            tick.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Delay);
            loop {
                tokio::select! {
                    result = &mut work => break result,
                    _ = tick.tick() => hooks.flush(),
                    () = hooks.flush_now.notified() => hooks.flush(),
                }
            }
        };
        hooks.flush();

        match result {
            Ok(_) => {
                self.runs.save(run).await?;
                self.events.completed(run);
                Ok(())
            }
            Err(err) => {
                tracing::error!(%err, run = %run.id, "verification run broke its status machine");
                self.end(run, RunStatus::Failed, &err.to_string()).await
            }
        }
    }

    /// Finish a run that did not complete normally and report it.
    async fn end(
        &self,
        run: &mut VerificationRun,
        status: RunStatus,
        reason: &str,
    ) -> ApplicationResult<()> {
        if !run.status.is_finished() {
            run.finish(status, Some(reason.to_owned()))?;
        }
        self.runs.save(run).await?;
        match status {
            RunStatus::Failed => self.events.failed(run, reason),
            _ => self.events.completed(run),
        }
        Ok(())
    }

    fn lock_active(&self) -> std::sync::MutexGuard<'_, HashMap<Uuid, CancellationToken>> {
        self.active.lock().unwrap_or_else(|e| e.into_inner())
    }

    async fn task(&self, id: Uuid) -> ApplicationResult<Task> {
        self.tasks
            .get(id)
            .await?
            .ok_or(ApplicationError::TaskNotFound(id))
    }

    async fn project(&self, id: Uuid) -> ApplicationResult<Project> {
        self.projects
            .get(id)
            .await?
            .ok_or(ApplicationError::ProjectNotFound(id))
    }
}

/// Persistence, events, live output and the Git checks for one run.
struct Hooks<'a, G> {
    svc: &'a VerificationService<G>,
    run_id: Uuid,
    context: RunContext,
    checkout: PathBuf,
    baseline: Option<String>,
    /// Both Git checks read one snapshot of the checkout.
    snapshot: OnceCell<Result<(ChangeSnapshot, String), String>>,
    logs: Mutex<LogBatcher>,
    flush_now: Notify,
}

impl<G: GitInspector + Clone + 'static> Hooks<'_, G> {
    fn flush(&self) {
        let chunks = self.logs.lock().unwrap_or_else(|e| e.into_inner()).take();
        if !chunks.is_empty() {
            self.svc.events.log(self.run_id, chunks);
        }
    }

    async fn save(&self, check: &VerificationCheck) {
        if let Err(err) = self.svc.runs.save_check(check).await {
            tracing::error!(%err, check = %check.id, "could not save check");
        }
    }

    /// Copy what the check produced into the evidence folder. A failure is
    /// logged, not fatal: the check's result stands, and a report shows the
    /// missing evidence.
    async fn record_evidence(&self, check: &VerificationCheck) {
        let full_patch = match (check.kind, self.snapshot.get()) {
            (CheckKind::GitDiff, Some(Ok((_, patch)))) => Some(patch.as_str()),
            _ => None,
        };
        if let Err(err) = self
            .svc
            .evidence
            .record_check(&self.context, check, full_patch)
            .await
        {
            tracing::error!(%err, check = %check.id, "could not store the check's evidence");
        }
    }

    async fn snapshot(&self) -> &Result<(ChangeSnapshot, String), String> {
        self.snapshot
            .get_or_init(|| async {
                let git = &self.svc.git;
                let base = self.baseline.as_deref();
                let snap = git
                    .snapshot(&self.checkout, base)
                    .await
                    .map_err(|e| e.to_string())?;
                let patch = git
                    .diff(&self.checkout, base, &snap.tree)
                    .await
                    .map_err(|e| e.to_string())?;
                Ok((snap, patch))
            })
            .await
    }
}

impl<G: GitInspector + Clone + 'static> RunHooks for Hooks<'_, G> {
    async fn check_started(&self, check: &VerificationCheck) {
        self.save(check).await;
        self.svc.events.check_started(self.run_id, check);
    }

    fn output(&self, check_id: Uuid, stream: Stream, text: &str) {
        let full = self
            .logs
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .push(check_id, stream, text);
        if full {
            self.flush_now.notify_one();
        }
    }

    async fn check_finished(&self, check: &VerificationCheck, completed: usize, total: usize) {
        // Output first, so the UI never sees a check end before its last lines.
        self.flush();
        self.save(check).await;
        self.record_evidence(check).await;
        self.svc.events.check_completed(self.run_id, check);
        self.svc
            .events
            .progress(self.run_id, &check.name, completed, total);
    }

    async fn builtin(&self, kind: CheckKind) -> BuiltinOutcome {
        let (snap, patch) = match self.snapshot().await {
            Ok(found) => found,
            Err(err) => {
                return BuiltinOutcome {
                    passed: false,
                    message: format!("could not read the checkout's changes: {err}"),
                    output: String::new(),
                };
            }
        };
        let against = match &self.baseline {
            Some(c) => format!("baseline {}", &c[..c.len().min(10)]),
            None => "the empty repository".to_owned(),
        };
        match kind {
            CheckKind::GitDiff => {
                let (adds, dels) = snap.files.iter().fold((0, 0), |(a, d), f| {
                    (a + f.additions.unwrap_or(0), d + f.deletions.unwrap_or(0))
                });
                let message = if snap.files.is_empty() {
                    format!("no differences from {against}")
                } else {
                    format!(
                        "{} file(s) changed, +{adds} −{dels} against {against}",
                        snap.files.len()
                    )
                };
                BuiltinOutcome {
                    passed: true,
                    message,
                    output: bounded(patch.clone(), PATCH_LIMIT),
                }
            }
            _ => {
                let listing: String = snap
                    .files
                    .iter()
                    .map(|f| {
                        let kind = match f.kind {
                            FileChangeKind::Added => "added",
                            FileChangeKind::Modified => "modified",
                            FileChangeKind::Deleted => "deleted",
                            FileChangeKind::Renamed => "renamed",
                            FileChangeKind::Copied => "copied",
                            FileChangeKind::TypeChanged => "type changed",
                        };
                        let counts = match (f.additions, f.deletions) {
                            (Some(a), Some(d)) => format!(" (+{a} −{d})"),
                            _ => " (binary)".into(),
                        };
                        match &f.old_path {
                            Some(old) => format!("{kind}\t{old} → {}{counts}\n", f.path),
                            None => format!("{kind}\t{}{counts}\n", f.path),
                        }
                    })
                    .collect();
                if snap.files.is_empty() {
                    BuiltinOutcome {
                        passed: false,
                        message: format!("no files differ from {against}: nothing was changed"),
                        output: String::new(),
                    }
                } else {
                    BuiltinOutcome {
                        passed: true,
                        message: format!("{} file(s) differ from {against}", snap.files.len()),
                        output: listing,
                    }
                }
            }
        }
    }
}

fn bounded(mut text: String, limit: usize) -> String {
    if text.len() <= limit {
        return text;
    }
    let total = text.len();
    let mut cut = limit;
    while !text.is_char_boundary(cut) {
        cut -= 1;
    }
    text.truncate(cut);
    text.push_str(&format!(
        "\n[… patch truncated by Verity: {} of {total} bytes kept …]\n",
        cut
    ));
    text
}

#[cfg(test)]
pub(crate) mod tests {
    use std::fs;
    use std::time::Instant;

    use verity_domain::{CommandDraft, DomainError, VerificationProfile};
    use verity_git::GitCli;
    use verity_process_runner::ElevationPolicy;
    use verity_storage::Database;

    use super::*;
    use crate::sessions::tests::{Fixture, active_task, fixture, new_repo};

    #[derive(Default)]
    pub(crate) struct Recorder {
        events: Mutex<Vec<String>>,
        logs: Mutex<String>,
    }

    impl Recorder {
        fn seen(&self) -> Vec<String> {
            self.events.lock().unwrap().clone()
        }
        fn push(&self, e: String) {
            self.events.lock().unwrap().push(e);
        }
    }

    impl VerificationEvents for Recorder {
        fn started(&self, _: &VerificationRun) {
            self.push("started".into());
        }
        fn progress(&self, _: Uuid, _: &str, completed: usize, total: usize) {
            self.push(format!("progress {completed}/{total}"));
        }
        fn check_started(&self, _: Uuid, c: &VerificationCheck) {
            self.push(format!("check_started {}", c.name));
        }
        fn check_completed(&self, _: Uuid, c: &VerificationCheck) {
            self.push(format!("check_completed {} {}", c.name, c.status));
        }
        fn log(&self, _: Uuid, chunks: Vec<LogChunk>) {
            let mut logs = self.logs.lock().unwrap();
            for c in chunks {
                logs.push_str(&c.text);
            }
        }
        fn completed(&self, r: &VerificationRun) {
            self.push(format!("completed {}", r.status));
        }
        fn failed(&self, _: &VerificationRun, error: &str) {
            self.push(format!("failed {error}"));
        }
    }

    pub(crate) struct Env {
        pub(crate) f: Fixture,
        pub(crate) db: Database,
        pub(crate) svc: VerificationService<GitCli>,
        pub(crate) profiles: ProfileRepository,
        events: Arc<Recorder>,
        pub(crate) task: Task,
    }

    async fn env_with(runner: ProcessRunner) -> Env {
        let f = fixture().await;
        let db = Database::open(&f._db_dir.path().join("app.db"))
            .await
            .unwrap();
        let events = Arc::new(Recorder::default());
        let svc = VerificationService::new(
            RunRepository::new(&db),
            ProfileRepository::new(&db),
            TaskRepository::new(&db),
            ProjectRepository::new(&db),
            WorktreeRepository::new(&db),
            GitCli::new(),
            runner,
            events.clone(),
            f.evidence.clone(),
        );
        let task = active_task(&f).await;
        Env {
            profiles: ProfileRepository::new(&db),
            db,
            f,
            svc,
            events,
            task,
        }
    }

    /// CI runners are elevated by design; the refusal has its own test.
    pub(crate) async fn env() -> Env {
        env_with(ProcessRunner::new().with_elevation_policy(ElevationPolicy::Allow)).await
    }

    pub(crate) fn cmd(
        name: &str,
        kind: CheckKind,
        program: &str,
        args: &[&str],
        timeout: u32,
    ) -> CommandDraft {
        CommandDraft {
            id: None,
            name: name.into(),
            kind,
            program: program.into(),
            args: args.iter().map(|s| (*s).to_owned()).collect(),
            working_dir: None,
            timeout_secs: timeout,
        }
    }

    pub(crate) async fn profile(
        e: &Env,
        commands: Vec<CommandDraft>,
        approve: bool,
    ) -> VerificationProfile {
        let mut p = VerificationProfile::new(e.f.project.id, "p", commands).unwrap();
        if approve {
            let all: Vec<_> = p.commands.iter().map(|c| (c.id, c.hash())).collect();
            for (id, hash) in all {
                p.approve(id, &hash).unwrap();
            }
        }
        e.profiles.insert(&p).await.unwrap();
        p
    }

    pub(crate) async fn wait_finished(e: &Env, run: Uuid) -> VerificationRun {
        let until = Instant::now() + Duration::from_secs(60);
        loop {
            let r = e.svc.get(run).await.unwrap();
            if r.status.is_finished() {
                // Let the last events land.
                tokio::time::sleep(Duration::from_millis(50)).await;
                return r;
            }
            assert!(Instant::now() < until, "run did not finish: {r:?}");
            tokio::time::sleep(Duration::from_millis(50)).await;
        }
    }

    async fn wait_started(e: &Env, check: &str) {
        let until = Instant::now() + Duration::from_secs(30);
        while !e.events.seen().contains(&format!("check_started {check}")) {
            assert!(Instant::now() < until, "{check} never started");
            tokio::time::sleep(Duration::from_millis(20)).await;
        }
    }

    #[tokio::test]
    async fn a_run_executes_every_check_and_persists_results() {
        let e = env().await;
        fs::write(e.f.root.join("a.txt"), "two\n").unwrap();
        let p = profile(
            &e,
            vec![
                cmd("broken", CheckKind::Build, "git", &["no-such-command"], 60),
                cmd("version", CheckKind::Test, "git", &["--version"], 60),
            ],
            true,
        )
        .await;

        let run = e
            .svc
            .start(e.task.id, Some(p.id), IsolationMode::CurrentDirectory)
            .await
            .unwrap();
        assert_eq!(
            run.status,
            RunStatus::Queued,
            "start returns before running"
        );

        let done = wait_finished(&e, run.id).await;
        assert_eq!(done.status, RunStatus::Completed);
        let by_name = |n: &str| done.checks.iter().find(|c| c.name == n).unwrap().clone();
        let names: Vec<&str> = done.checks.iter().map(|c| c.name.as_str()).collect();
        assert_eq!(names, ["Git diff", "Changed files", "version", "broken"]);

        let diff = by_name("Git diff");
        assert_eq!(diff.status, CheckStatus::Passed);
        assert!(diff.output.as_ref().unwrap().stdout.contains("+two"));
        assert!(
            diff.message
                .as_deref()
                .unwrap()
                .starts_with("1 file(s) changed")
        );
        assert_eq!(by_name("Changed files").status, CheckStatus::Passed);

        let version = by_name("version");
        assert_eq!(version.status, CheckStatus::Passed);
        assert!(version.output.unwrap().stdout.starts_with("git version"));
        assert_eq!(version.command.unwrap().hash, p.commands[1].hash());

        let broken = by_name("broken");
        assert_eq!(broken.status, CheckStatus::Failed);
        assert_ne!(broken.exit_code, Some(0));
        assert!(!broken.output.unwrap().stderr.is_empty());

        let seen = e.events.seen();
        assert_eq!(seen.first().map(String::as_str), Some("started"));
        assert_eq!(seen.last().map(String::as_str), Some("completed completed"));
        assert!(seen.contains(&"progress 4/4".to_owned()));
        assert!(e.events.logs.lock().unwrap().contains("git version"));
        assert_eq!(e.svc.list(e.task.id).await.unwrap().len(), 1);
    }

    #[tokio::test]
    async fn a_run_stores_hashed_evidence_and_a_manifest() {
        use verity_domain::{EvidenceKind, Integrity};

        let e = env().await;
        // Bigger than the patch kept as the check's output.
        let big = "x".repeat(99)
            + "
";
        fs::write(e.f.root.join("big.txt"), big.repeat(PATCH_LIMIT / 100 + 50)).unwrap();
        let p = profile(
            &e,
            vec![
                cmd("version", CheckKind::Test, "git", &["--version"], 60),
                cmd("broken", CheckKind::Build, "git", &["no-such-command"], 60),
            ],
            true,
        )
        .await;
        let run = e
            .svc
            .start(e.task.id, Some(p.id), IsolationMode::CurrentDirectory)
            .await
            .unwrap();
        let done = wait_finished(&e, run.id).await;
        let stored = e.f.evidence.list_for_run(run.id).await.unwrap();
        assert!(stored.iter().all(|s| s.integrity.is_intact()), "{stored:?}");
        let of = |check: &str, kind: EvidenceKind| {
            let check = done.checks.iter().find(|c| c.name == check).unwrap();
            stored
                .iter()
                .find(|s| s.evidence.source.check_id() == Some(check.id) && s.evidence.kind == kind)
                .map(|s| s.evidence.clone())
        };

        // The diff evidence is the whole patch, not the bounded output.
        let diff = of("Git diff", EvidenceKind::GitDiff).unwrap();
        assert!(diff.size_bytes > PATCH_LIMIT as u64);
        let (bytes, _) = e.f.evidence.read(&diff).await.unwrap();
        assert!(
            !String::from_utf8(bytes.unwrap())
                .unwrap()
                .contains("truncated by Verity")
        );
        assert!(of("Changed files", EvidenceKind::ChangedFiles).is_some());

        let version = of("version", EvidenceKind::Stdout).unwrap();
        assert_eq!(version.metadata["program"], "git");
        assert_eq!(version.metadata["args"], r#"["--version"]"#);
        assert_eq!(version.metadata["exitCode"], "0");
        assert_eq!(version.metadata["commandHash"], p.commands[0].hash());
        assert!(
            of("version", EvidenceKind::Stderr).is_none(),
            "empty streams are not stored"
        );
        assert!(of("broken", EvidenceKind::Stderr).is_some());

        // The manifest lists every other artifact with its hash.
        let manifest = stored
            .iter()
            .find(|s| s.evidence.kind == EvidenceKind::Manifest)
            .unwrap();
        let (bytes, _) = e.f.evidence.read(&manifest.evidence).await.unwrap();
        let json: serde_json::Value = serde_json::from_slice(&bytes.unwrap()).unwrap();
        assert_eq!(json["runId"], run.id.to_string());
        assert_eq!(json["status"], "completed");
        assert_eq!(json["checks"].as_array().unwrap().len(), 4);
        let artifacts = json["artifacts"].as_array().unwrap();
        assert_eq!(artifacts.len(), stored.len() - 1);
        for s in stored
            .iter()
            .filter(|s| s.evidence.kind != EvidenceKind::Manifest)
        {
            assert!(
                artifacts
                    .iter()
                    .any(|a| a["sha256"] == s.evidence.sha256.as_str())
            );
        }
        assert!(json["note"].as_str().unwrap().contains("do not prove"));

        // Editing a stored file afterwards is detected on the next read.
        let path =
            e.f._db_dir
                .path()
                .join("evidence")
                .join(version.storage_path.split('/').collect::<PathBuf>());
        fs::write(
            path,
            "git version 99
",
        )
        .unwrap();
        let again = e.f.evidence.get(version.id).await.unwrap().unwrap();
        assert!(matches!(again.integrity, Integrity::Changed { .. }));
    }

    #[tokio::test]
    async fn no_changes_fail_the_changed_files_check() {
        let e = env().await;
        let run = e
            .svc
            .start(e.task.id, None, IsolationMode::CurrentDirectory)
            .await
            .unwrap();
        let done = wait_finished(&e, run.id).await;
        assert_eq!(done.profile_name, verity_domain::BUILTIN_ONLY);
        assert_eq!(done.checks[0].status, CheckStatus::Passed);
        assert_eq!(done.checks[1].status, CheckStatus::Failed);
        assert!(
            done.checks[1]
                .message
                .as_deref()
                .unwrap()
                .contains("nothing was changed")
        );
    }

    #[tokio::test]
    async fn unapproved_commands_never_run() {
        let e = env().await;
        let marker = e.f.root.join("made-by-check");
        let p = profile(
            &e,
            vec![cmd(
                "init",
                CheckKind::Custom,
                "git",
                &["init", marker.to_str().unwrap()],
                60,
            )],
            false,
        )
        .await;
        let err = e
            .svc
            .start(e.task.id, Some(p.id), IsolationMode::CurrentDirectory)
            .await
            .unwrap_err();
        assert!(
            matches!(&err, ApplicationError::ApprovalRequired { commands, .. } if commands == &[p.commands[0].id])
        );
        assert!(e.svc.list(e.task.id).await.unwrap().is_empty());
        assert!(!marker.exists());
    }

    #[tokio::test]
    async fn a_timeout_ends_the_check_and_the_run_carries_on() {
        let e = env().await;
        let p = profile(
            &e,
            vec![
                cmd(
                    "slow",
                    CheckKind::Test,
                    "ping",
                    &["-n", "30", "127.0.0.1"],
                    1,
                ),
                cmd("after", CheckKind::Build, "git", &["--version"], 60),
            ],
            true,
        )
        .await;
        let started = Instant::now();
        let run = e
            .svc
            .start(e.task.id, Some(p.id), IsolationMode::CurrentDirectory)
            .await
            .unwrap();
        let done = wait_finished(&e, run.id).await;
        assert!(started.elapsed() < Duration::from_secs(20));
        assert_eq!(done.status, RunStatus::Completed);
        assert_eq!(done.checks[2].status, CheckStatus::TimedOut);
        assert!(
            done.checks[2]
                .message
                .as_deref()
                .unwrap()
                .contains("timed out after 1 s")
        );
        assert_eq!(done.checks[3].status, CheckStatus::Passed);
    }

    #[tokio::test]
    async fn cancel_stops_the_running_check_and_skips_the_rest() {
        let e = env().await;
        let p = profile(
            &e,
            vec![
                cmd(
                    "slow",
                    CheckKind::Test,
                    "ping",
                    &["-n", "60", "127.0.0.1"],
                    600,
                ),
                cmd("after", CheckKind::Build, "git", &["--version"], 60),
            ],
            true,
        )
        .await;
        let run = e
            .svc
            .start(e.task.id, Some(p.id), IsolationMode::CurrentDirectory)
            .await
            .unwrap();
        wait_started(&e, "slow").await;
        let started = Instant::now();
        e.svc.cancel(run.id).await.unwrap();

        let done = wait_finished(&e, run.id).await;
        assert!(started.elapsed() < Duration::from_secs(15));
        assert_eq!(done.status, RunStatus::Cancelled);
        assert_eq!(done.checks[2].status, CheckStatus::Cancelled);
        assert_eq!(done.checks[3].status, CheckStatus::Skipped);
        assert!(matches!(
            e.svc.cancel(run.id).await.unwrap_err(),
            ApplicationError::RunFinished(_)
        ));
        assert!(matches!(
            e.svc.cancel(Uuid::new_v4()).await.unwrap_err(),
            ApplicationError::RunNotFound(_)
        ));
    }

    #[tokio::test]
    async fn one_run_per_task_at_a_time() {
        let e = env().await;
        let p = profile(
            &e,
            vec![cmd(
                "slow",
                CheckKind::Test,
                "ping",
                &["-n", "60", "127.0.0.1"],
                600,
            )],
            true,
        )
        .await;
        let first = e
            .svc
            .start(e.task.id, Some(p.id), IsolationMode::CurrentDirectory)
            .await
            .unwrap();
        let err = e
            .svc
            .start(e.task.id, None, IsolationMode::CurrentDirectory)
            .await
            .unwrap_err();
        assert!(matches!(err, ApplicationError::RunInProgress(id) if id == first.id));
        e.svc.cancel(first.id).await.unwrap();
        wait_finished(&e, first.id).await;
    }

    #[tokio::test]
    async fn worktree_mode_runs_in_the_task_worktree() {
        let e = env().await;
        assert!(matches!(
            e.svc
                .start(e.task.id, None, IsolationMode::Worktree)
                .await
                .unwrap_err(),
            ApplicationError::WorktreeNotFound(_)
        ));
        let wt = e.f.worktrees.create(e.task.id).await.unwrap();
        fs::write(wt.path.join("agent.txt"), "work\n").unwrap();
        let run = e
            .svc
            .start(e.task.id, None, IsolationMode::Worktree)
            .await
            .unwrap();
        assert_eq!(run.working_directory, wt.path);
        let done = wait_finished(&e, run.id).await;
        assert_eq!(done.checks[1].status, CheckStatus::Passed);
        assert!(
            done.checks[1]
                .output
                .as_ref()
                .unwrap()
                .stdout
                .contains("agent.txt")
        );
    }

    #[tokio::test]
    async fn profiles_of_other_projects_and_closed_tasks_are_refused() {
        let e = env().await;
        let other = crate::ProjectService::new(ProjectRepository::new(&e.db), GitCli::new())
            .register(&new_repo(e.f._db_dir.path(), "other"), None)
            .await
            .unwrap();
        let foreign = VerificationProfile::new(other.id, "p", vec![]).unwrap();
        e.profiles.insert(&foreign).await.unwrap();
        assert!(matches!(
            e.svc
                .start(e.task.id, Some(foreign.id), IsolationMode::CurrentDirectory)
                .await
                .unwrap_err(),
            ApplicationError::ProfileNotFound(_)
        ));

        e.f.tasks.archive(e.task.id).await.unwrap();
        assert!(matches!(
            e.svc
                .start(e.task.id, None, IsolationMode::CurrentDirectory)
                .await
                .unwrap_err(),
            ApplicationError::Domain(DomainError::TaskNotVerifiable(_))
        ));
    }

    #[tokio::test]
    async fn nothing_starts_while_elevated() {
        let e = env_with(ProcessRunner::new().with_elevation_probe(|| Ok(true))).await;
        assert!(matches!(
            e.svc
                .start(e.task.id, None, IsolationMode::CurrentDirectory)
                .await
                .unwrap_err(),
            ApplicationError::Elevated
        ));
        assert!(e.svc.list(e.task.id).await.unwrap().is_empty());
    }

    #[tokio::test]
    async fn runs_left_over_from_a_previous_session_are_marked_failed() {
        let e = env().await;
        let task = e.f.tasks.get(e.task.id).await.unwrap();
        let mut run = VerificationRun::queue(
            &task,
            None,
            IsolationMode::CurrentDirectory,
            e.f.root.clone(),
            build_plan(None, &e.f.root).unwrap(),
        )
        .unwrap();
        run.start().unwrap();
        run.checks[0].start().unwrap();
        e.svc.runs.insert(&run).await.unwrap();
        e.svc.runs.save(&run).await.unwrap();

        assert_eq!(e.svc.recover().await.unwrap(), 1);
        let back = e.svc.get(run.id).await.unwrap();
        assert_eq!(back.status, RunStatus::Failed);
        assert_eq!(back.checks[0].status, CheckStatus::Cancelled);
        assert_eq!(back.checks[1].status, CheckStatus::Skipped);
        assert_eq!(e.svc.recover().await.unwrap(), 0);
    }
}
