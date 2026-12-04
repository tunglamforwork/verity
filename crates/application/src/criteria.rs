use std::collections::HashMap;

use uuid::Uuid;
use verity_domain::{
    AcceptanceCriterion, CheckKind, CheckSupport, CheckTarget, CriterionEvaluation,
    CriterionReview, DomainError, ReviewOutcome, Task, TaskStatus, Verdict, VerificationRun,
    evaluate_criterion, validate_targets, verdict,
};
use verity_storage::{CriterionRepository, ProfileRepository, RunRepository, TaskRepository};

use crate::error::{ApplicationError, ApplicationResult};
use crate::evidence::EvidenceService;

/// A run's criteria evaluated, in the task's criterion order, and the
/// verdict they add up to.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RunEvaluation {
    pub run_id: Uuid,
    pub task_id: Uuid,
    pub verdict: Verdict,
    pub criteria: Vec<CriterionEvaluation>,
}

/// Acceptance criteria against verification runs: the user's mapping of
/// checks to criteria, reviewers' decisions, and each run's evaluation.
/// Nothing here decides a mapping on its own; every link is the user's.
#[derive(Debug, Clone)]
pub struct CriteriaService {
    criteria: CriterionRepository,
    tasks: TaskRepository,
    profiles: ProfileRepository,
    runs: RunRepository,
    evidence: EvidenceService,
}

impl CriteriaService {
    pub fn new(
        criteria: CriterionRepository,
        tasks: TaskRepository,
        profiles: ProfileRepository,
        runs: RunRepository,
        evidence: EvidenceService,
    ) -> Self {
        Self {
            criteria,
            tasks,
            profiles,
            runs,
            evidence,
        }
    }

    /// The checks mapped to each criterion of a task, in criterion order
    /// (criteria without any map to an empty list).
    pub async fn list_checks(
        &self,
        task_id: Uuid,
    ) -> ApplicationResult<Vec<(Uuid, Vec<CheckTarget>)>> {
        let task = self.task(task_id).await?;
        let mut mapped = self.criteria.checks_by_task(task_id).await?;
        Ok(task
            .criteria
            .iter()
            .map(|c| (c.id, mapped.remove(&c.id).unwrap_or_default()))
            .collect())
    }

    /// Replace the checks that support one criterion. Each command must
    /// belong to a verification profile of the task's project. Refused for
    /// an archived task.
    pub async fn set_checks(
        &self,
        task_id: Uuid,
        criterion_id: Uuid,
        targets: Vec<CheckTarget>,
    ) -> ApplicationResult<Vec<CheckTarget>> {
        let task = self.task(task_id).await?;
        refuse_archived(&task)?;
        criterion(&task, criterion_id)?;
        let targets = validate_targets(targets)?;
        let known = self.command_names(task.project_id).await?;
        if let Some(CheckTarget::Command(id)) = targets
            .iter()
            .find(|t| matches!(t, CheckTarget::Command(id) if !known.contains_key(id)))
        {
            return Err(ApplicationError::CheckTargetNotFound(*id));
        }
        self.criteria.set_checks(criterion_id, &targets).await?;
        Ok(targets)
    }

    /// Record a reviewer's decision on a criterion for a finished run. The
    /// note is required. Refused for an archived task.
    pub async fn review(
        &self,
        run_id: Uuid,
        criterion_id: Uuid,
        outcome: ReviewOutcome,
        note: String,
    ) -> ApplicationResult<CriterionReview> {
        let run = self.run(run_id).await?;
        let task = self.task(run.task_id).await?;
        refuse_archived(&task)?;
        let review = CriterionReview::new(&run, criterion(&task, criterion_id)?, outcome, note)?;
        self.criteria.insert_review(&review).await?;
        Ok(review)
    }

    /// Every review of a run, oldest first.
    pub async fn reviews(&self, run_id: Uuid) -> ApplicationResult<Vec<CriterionReview>> {
        self.run(run_id).await?;
        Ok(self.criteria.reviews_by_run(run_id).await?)
    }

    /// Evaluate every criterion of the run's task against the run, using
    /// the current mapping, the latest review per criterion, and the
    /// run's stored evidence re-hashed now.
    pub async fn evaluate(&self, run_id: Uuid) -> ApplicationResult<RunEvaluation> {
        let run = self.run(run_id).await?;
        let task = self.task(run.task_id).await?;
        let mut mapped = self.criteria.checks_by_task(task.id).await?;
        let mut reviews = self.criteria.latest_reviews(run_id).await?;
        let names = self.command_names(task.project_id).await?;

        // A check's evidence is intact when every artifact stored for it
        // still hashes to its recorded value.
        let mut intact: HashMap<Uuid, bool> = HashMap::new();
        for e in self.evidence.list_for_run(run_id).await? {
            if let Some(check) = e.evidence.source.check_id() {
                *intact.entry(check).or_insert(true) &= e.integrity.is_intact();
            }
        }

        let criteria: Vec<CriterionEvaluation> = task
            .criteria
            .iter()
            .map(|c| {
                let supports = mapped
                    .remove(&c.id)
                    .unwrap_or_default()
                    .into_iter()
                    .map(|t| {
                        CheckSupport::find(t, label(&t, &names), &run, |id| {
                            intact.get(&id).copied().unwrap_or(true)
                        })
                    })
                    .collect();
                evaluate_criterion(c, supports, reviews.remove(&c.id))
            })
            .collect();
        Ok(RunEvaluation {
            run_id,
            task_id: task.id,
            verdict: verdict(run.status, &criteria),
            criteria,
        })
    }

    /// Every command of every profile of a project, by id.
    async fn command_names(&self, project_id: Uuid) -> ApplicationResult<HashMap<Uuid, String>> {
        Ok(self
            .profiles
            .list_by_project(project_id)
            .await?
            .into_iter()
            .flat_map(|p| p.commands)
            .map(|c| (c.id, c.name))
            .collect())
    }

    async fn task(&self, id: Uuid) -> ApplicationResult<Task> {
        self.tasks
            .get(id)
            .await?
            .ok_or(ApplicationError::TaskNotFound(id))
    }

    async fn run(&self, id: Uuid) -> ApplicationResult<VerificationRun> {
        self.runs
            .get(id)
            .await?
            .ok_or(ApplicationError::RunNotFound(id))
    }
}

fn refuse_archived(task: &Task) -> ApplicationResult<()> {
    if task.status == TaskStatus::Archived {
        return Err(DomainError::TaskNotEditable(task.status).into());
    }
    Ok(())
}

fn criterion(task: &Task, id: Uuid) -> ApplicationResult<&AcceptanceCriterion> {
    Ok(task
        .criteria
        .iter()
        .find(|c| c.id == id)
        .ok_or(DomainError::CriterionNotFound(id))?)
}

/// What to call a target that is not in the run.
fn label(target: &CheckTarget, names: &HashMap<Uuid, String>) -> String {
    match target {
        CheckTarget::Command(id) => names
            .get(id)
            .cloned()
            .unwrap_or_else(|| "A removed command".into()),
        CheckTarget::Builtin(CheckKind::GitDiff) => "Git diff".into(),
        CheckTarget::Builtin(CheckKind::ChangedFiles) => "Changed files".into(),
        CheckTarget::Builtin(kind) => kind.to_string(),
    }
}

#[cfg(test)]
mod tests {
    use std::fs;

    use verity_domain::{
        CheckStatus, CriterionDraft, CriterionStatus, IsolationMode, Reason, RunStatus,
        VerificationMethod, VerificationProfile,
    };
    use verity_storage::{CriterionRepository, ProfileRepository, RunRepository, TaskRepository};

    use super::*;
    use crate::verification::tests::{Env, cmd, env, profile, wait_finished};

    fn service(e: &Env) -> CriteriaService {
        CriteriaService::new(
            CriterionRepository::new(&e.db),
            TaskRepository::new(&e.db),
            ProfileRepository::new(&e.db),
            RunRepository::new(&e.db),
            e.f.evidence.clone(),
        )
    }

    /// Give the env's task these criteria (it is active, so editable).
    async fn with_criteria(e: &Env, criteria: &[(&str, VerificationMethod)]) -> Task {
        e.f.tasks
            .update(
                e.task.id,
                "t".into(),
                String::new(),
                criteria
                    .iter()
                    .map(|(d, m)| CriterionDraft::new(*d, *m))
                    .collect(),
            )
            .await
            .unwrap()
    }

    /// A profile with a passing and a failing command, run to the end.
    async fn finished_run(e: &Env) -> (VerificationProfile, VerificationRun) {
        fs::write(e.f.root.join("a.txt"), "changed\n").unwrap();
        let p = profile(
            e,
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
        let run = wait_finished(e, run.id).await;
        assert_eq!(run.status, RunStatus::Completed);
        (p, run)
    }

    fn status_of(ev: &RunEvaluation, task: &Task, i: usize) -> CriterionStatus {
        assert_eq!(ev.criteria[i].criterion_id, task.criteria[i].id);
        ev.criteria[i].status
    }

    #[tokio::test]
    async fn an_agent_claiming_success_with_a_failing_criterion_is_not_verified() {
        let e = env().await;
        let task = with_criteria(
            &e,
            &[
                ("version is reported", VerificationMethod::Automated),
                ("the build works", VerificationMethod::Automated),
                ("UI matches the design", VerificationMethod::Manual),
                (
                    "diff touches only a.txt",
                    VerificationMethod::EvidenceRequired,
                ),
                ("nobody mapped this", VerificationMethod::Automated),
            ],
        )
        .await;
        let (p, run) = finished_run(&e).await;
        let svc = service(&e);
        let (version, broken) = (p.commands[0].id, p.commands[1].id);
        let c = |i: usize| task.criteria[i].id;
        svc.set_checks(task.id, c(0), vec![CheckTarget::Command(version)])
            .await
            .unwrap();
        svc.set_checks(task.id, c(1), vec![CheckTarget::Command(broken)])
            .await
            .unwrap();
        svc.set_checks(
            task.id,
            c(3),
            vec![CheckTarget::Builtin(CheckKind::GitDiff)],
        )
        .await
        .unwrap();

        let ev = svc.evaluate(run.id).await.unwrap();
        assert_eq!(status_of(&ev, &task, 0), CriterionStatus::Passed);
        assert_eq!(status_of(&ev, &task, 1), CriterionStatus::Failed);
        assert_eq!(
            ev.criteria[1].reasons,
            [Reason::CheckFailed {
                check: "broken".into(),
                status: CheckStatus::Failed
            }]
        );
        assert_eq!(status_of(&ev, &task, 2), CriterionStatus::Unverified);
        assert_eq!(status_of(&ev, &task, 3), CriterionStatus::Unverified);
        // Every check of the run except `broken` passed; still unmapped.
        assert_eq!(status_of(&ev, &task, 4), CriterionStatus::Unverified);
        assert_eq!(ev.criteria[4].reasons, [Reason::NoCheckMapped]);
        assert_eq!(ev.verdict, Verdict::NotVerified);

        // Reviews settle the manual and evidence criteria; the failure stays.
        for i in [2, 3] {
            svc.review(
                run.id,
                c(i),
                ReviewOutcome::Passed,
                "checked by hand".into(),
            )
            .await
            .unwrap();
        }
        let ev = svc.evaluate(run.id).await.unwrap();
        assert_eq!(status_of(&ev, &task, 2), CriterionStatus::Passed);
        assert_eq!(status_of(&ev, &task, 3), CriterionStatus::Passed);
        assert_eq!(ev.verdict, Verdict::NotVerified);

        // Drop the failing and the unmapped criteria: partially, then fully.
        svc.set_checks(task.id, c(1), vec![]).await.unwrap();
        let ev = svc.evaluate(run.id).await.unwrap();
        assert_eq!(ev.verdict, Verdict::PartiallyVerified);
        svc.set_checks(task.id, c(1), vec![CheckTarget::Command(version)])
            .await
            .unwrap();
        svc.set_checks(
            task.id,
            c(4),
            vec![CheckTarget::Builtin(CheckKind::ChangedFiles)],
        )
        .await
        .unwrap();
        let ev = svc.evaluate(run.id).await.unwrap();
        assert!(
            ev.criteria
                .iter()
                .all(|c| c.status == CriterionStatus::Passed)
        );
        assert_eq!(ev.verdict, Verdict::Verified);
    }

    #[tokio::test]
    async fn tampered_evidence_makes_a_passing_criterion_inconclusive() {
        let e = env().await;
        let task = with_criteria(&e, &[("version", VerificationMethod::Automated)]).await;
        let (p, run) = finished_run(&e).await;
        let svc = service(&e);
        svc.set_checks(
            task.id,
            task.criteria[0].id,
            vec![CheckTarget::Command(p.commands[0].id)],
        )
        .await
        .unwrap();
        assert_eq!(
            svc.evaluate(run.id).await.unwrap().verdict,
            Verdict::Verified
        );

        let check = run.checks.iter().find(|c| c.name == "version").unwrap();
        let stored = e.f.evidence.list_for_run(run.id).await.unwrap();
        let out = stored
            .iter()
            .find(|v| v.evidence.source.check_id() == Some(check.id))
            .expect("the version check stored its output");
        let path =
            e.f._db_dir
                .path()
                .join("evidence")
                .join(&out.evidence.storage_path);
        fs::write(&path, "git version 99 (edited)\n").unwrap();

        let ev = svc.evaluate(run.id).await.unwrap();
        assert_eq!(ev.criteria[0].status, CriterionStatus::Inconclusive);
        assert_eq!(
            ev.criteria[0].reasons,
            [Reason::EvidenceChanged {
                check: "version".into()
            }]
        );
        assert_eq!(ev.verdict, Verdict::NotVerified);
    }

    #[tokio::test]
    async fn a_command_outside_the_run_profile_leaves_its_criterion_unverified() {
        let e = env().await;
        let task = with_criteria(&e, &[("lint", VerificationMethod::Automated)]).await;
        let (_, run) = finished_run(&e).await;
        // Another profile's command, never part of this run.
        let other = VerificationProfile::new(
            e.f.project.id,
            "other",
            vec![cmd("eslint", CheckKind::Lint, "git", &["status"], 60)],
        )
        .unwrap();
        e.profiles.insert(&other).await.unwrap();
        let svc = service(&e);
        svc.set_checks(
            task.id,
            task.criteria[0].id,
            vec![CheckTarget::Command(other.commands[0].id)],
        )
        .await
        .unwrap();
        let ev = svc.evaluate(run.id).await.unwrap();
        assert_eq!(ev.criteria[0].status, CriterionStatus::Unverified);
        assert_eq!(
            ev.criteria[0].reasons,
            [Reason::CheckNotRun {
                check: "eslint".into()
            }]
        );
    }

    #[tokio::test]
    async fn mappings_are_validated_against_the_task_and_project() {
        let e = env().await;
        let svc = service(&e);
        let task = e.task.clone();
        let c = task.criteria[0].id;
        assert!(matches!(
            svc.set_checks(task.id, Uuid::new_v4(), vec![]).await,
            Err(ApplicationError::Domain(DomainError::CriterionNotFound(_)))
        ));
        let stray = Uuid::new_v4();
        assert!(matches!(
            svc.set_checks(task.id, c, vec![CheckTarget::Command(stray)]).await,
            Err(ApplicationError::CheckTargetNotFound(id)) if id == stray
        ));
        assert!(matches!(
            svc.set_checks(task.id, c, vec![CheckTarget::Builtin(CheckKind::Test)])
                .await,
            Err(ApplicationError::Domain(DomainError::NotABuiltinCheck(_)))
        ));
        assert!(matches!(
            svc.set_checks(Uuid::new_v4(), c, vec![]).await,
            Err(ApplicationError::TaskNotFound(_))
        ));
        svc.set_checks(task.id, c, vec![CheckTarget::Builtin(CheckKind::GitDiff)])
            .await
            .unwrap();
        assert_eq!(
            svc.list_checks(task.id).await.unwrap(),
            [(c, vec![CheckTarget::Builtin(CheckKind::GitDiff)])]
        );

        e.f.tasks.archive(task.id).await.unwrap();
        assert!(matches!(
            svc.set_checks(task.id, c, vec![]).await,
            Err(ApplicationError::Domain(DomainError::TaskNotEditable(
                TaskStatus::Archived
            )))
        ));
    }

    #[tokio::test]
    async fn reviews_need_a_finished_run_a_known_criterion_and_a_note() {
        let e = env().await;
        let svc = service(&e);
        let (_, run) = finished_run(&e).await;
        let c = e.task.criteria[0].id;
        assert!(matches!(
            svc.review(Uuid::new_v4(), c, ReviewOutcome::Passed, "x".into())
                .await,
            Err(ApplicationError::RunNotFound(_))
        ));
        assert!(matches!(
            svc.review(run.id, Uuid::new_v4(), ReviewOutcome::Passed, "x".into())
                .await,
            Err(ApplicationError::Domain(DomainError::CriterionNotFound(_)))
        ));
        assert!(matches!(
            svc.review(run.id, c, ReviewOutcome::Passed, " ".into())
                .await,
            Err(ApplicationError::Domain(DomainError::EmptyReviewNote))
        ));
        let first = svc
            .review(run.id, c, ReviewOutcome::Failed, "wrong".into())
            .await
            .unwrap();
        let second = svc
            .review(run.id, c, ReviewOutcome::Passed, "fixed".into())
            .await
            .unwrap();
        assert_eq!(svc.reviews(run.id).await.unwrap(), [first, second.clone()]);
        let ev = svc.evaluate(run.id).await.unwrap();
        assert_eq!(ev.criteria[0].review, Some(second));
    }
}
