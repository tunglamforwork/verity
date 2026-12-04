//! Acceptance criteria against one verification run: which checks the user
//! says support each criterion, a reviewer's decision, and the verdict that
//! follows. Pure functions; the caller gathers the facts.
//!
//! The rules, per criterion:
//!
//! - Every mapped check must have run in this run, passed, and its stored
//!   evidence must still be intact. A mapped check that failed or timed
//!   out fails the criterion; one that passed but whose evidence changed
//!   since capture makes it inconclusive; one that did not run (not in the
//!   run's profile, skipped, cancelled) leaves it unverified.
//! - `Automated` needs at least one mapped check. A review cannot stand in
//!   for one, so a green run never passes a criterion nobody mapped.
//! - `Manual` needs a current `Passed` review; mapped checks are optional.
//! - `EvidenceRequired` needs both: at least one mapped check and a current
//!   `Passed` review.
//! - A `Failed` review fails the criterion whatever the checks say. A
//!   review of a criterion whose text or method changed afterwards does not
//!   count.
//!
//! The worst finding wins: Failed, then Inconclusive, then Unverified; only
//! a criterion with none of them is Passed.

use std::fmt;

use chrono::{DateTime, SubsecRound, Utc};
use serde::{Deserialize, Serialize};
use uuid::Uuid;

use crate::criterion::{AcceptanceCriterion, CriterionStatus, VerificationMethod};
use crate::error::{DomainError, DomainResult};
use crate::profile::CheckKind;
use crate::run::{CheckStatus, RunStatus, VerificationCheck, VerificationRun};

/// At most this many checks can support one criterion.
pub const MAX_CHECK_TARGETS: usize = 32;
/// Characters in a review note.
pub const MAX_REVIEW_NOTE_LEN: usize = 4_000;

/// A check that can support a criterion: a profile command (matched in a
/// run by the command it was planned from) or a built-in Git check.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum CheckTarget {
    Command(Uuid),
    Builtin(CheckKind),
}

impl CheckTarget {
    /// A built-in target. Only the Git checks are built in.
    pub fn builtin(kind: CheckKind) -> DomainResult<Self> {
        if kind.is_builtin() {
            Ok(Self::Builtin(kind))
        } else {
            Err(DomainError::NotABuiltinCheck(kind))
        }
    }

    /// Whether `check`, a check of some run, is this target.
    pub fn matches(&self, check: &VerificationCheck) -> bool {
        match self {
            Self::Command(id) => check.command.as_ref().and_then(|c| c.command_id) == Some(*id),
            Self::Builtin(kind) => check.command.is_none() && check.kind == *kind,
        }
    }
}

/// Validate a criterion's mapping: built-in targets are Git checks, no more
/// than [`MAX_CHECK_TARGETS`]. Duplicates are dropped, keeping the first.
pub fn validate_targets(targets: Vec<CheckTarget>) -> DomainResult<Vec<CheckTarget>> {
    let mut out: Vec<CheckTarget> = Vec::with_capacity(targets.len());
    for t in targets {
        if let CheckTarget::Builtin(kind) = t {
            CheckTarget::builtin(kind)?;
        }
        if !out.contains(&t) {
            out.push(t);
        }
    }
    if out.len() > MAX_CHECK_TARGETS {
        return Err(DomainError::TooManyCheckTargets {
            max: MAX_CHECK_TARGETS,
        });
    }
    Ok(out)
}

/// A reviewer's decision on a criterion.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ReviewOutcome {
    Passed,
    Failed,
}

impl ReviewOutcome {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Passed => "passed",
            Self::Failed => "failed",
        }
    }

    pub fn parse(s: &str) -> Option<Self> {
        [Self::Passed, Self::Failed]
            .into_iter()
            .find(|v| v.as_str() == s)
    }
}

impl fmt::Display for ReviewOutcome {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.as_str())
    }
}

/// A person's decision on one criterion for one finished run, with the
/// reason they gave. It keeps the criterion's text and method as reviewed.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CriterionReview {
    pub id: Uuid,
    pub run_id: Uuid,
    pub criterion_id: Uuid,
    pub outcome: ReviewOutcome,
    pub note: String,
    pub criterion_description: String,
    pub verification_method: VerificationMethod,
    pub reviewed_at: DateTime<Utc>,
}

impl CriterionReview {
    /// Review `criterion` against `run`. The run must have finished, the
    /// criterion must belong to the run's task, and the note is required.
    pub fn new(
        run: &VerificationRun,
        criterion: &AcceptanceCriterion,
        outcome: ReviewOutcome,
        note: impl Into<String>,
    ) -> DomainResult<Self> {
        if !run.status.is_finished() {
            return Err(DomainError::RunNotFinished(run.status));
        }
        if criterion.task_id != run.task_id {
            return Err(DomainError::CriterionNotFound(criterion.id));
        }
        let note = note.into().trim().to_owned();
        if note.is_empty() {
            return Err(DomainError::EmptyReviewNote);
        }
        if note.chars().count() > MAX_REVIEW_NOTE_LEN {
            return Err(DomainError::ReviewNoteTooLong {
                max: MAX_REVIEW_NOTE_LEN,
            });
        }
        Ok(Self {
            id: Uuid::new_v4(),
            run_id: run.id,
            criterion_id: criterion.id,
            outcome,
            note,
            criterion_description: criterion.description.clone(),
            verification_method: criterion.verification_method,
            reviewed_at: Utc::now().trunc_subsecs(6),
        })
    }

    /// Whether this review still applies: the criterion has not been edited
    /// since (same text and method).
    pub fn is_current(&self, criterion: &AcceptanceCriterion) -> bool {
        self.criterion_id == criterion.id
            && self.criterion_description == criterion.description
            && self.verification_method == criterion.verification_method
    }
}

/// A mapped check as found in one run.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FoundCheck {
    pub check_id: Uuid,
    pub status: CheckStatus,
    /// Every artifact stored for the check still hashes to its recorded
    /// value (true when nothing was stored).
    pub evidence_intact: bool,
}

/// One mapped check of a criterion and what the run has for it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CheckSupport {
    pub target: CheckTarget,
    /// The name to show: the check's name in the run, or else the
    /// command's current name.
    pub label: String,
    /// `None` when the run has no such check.
    pub found: Option<FoundCheck>,
}

impl CheckSupport {
    /// Look `target` up in `run`. `evidence_intact` answers for a check id.
    pub fn find(
        target: CheckTarget,
        label: impl Into<String>,
        run: &VerificationRun,
        evidence_intact: impl Fn(Uuid) -> bool,
    ) -> Self {
        let check = run.checks.iter().find(|c| target.matches(c));
        Self {
            target,
            label: check.map_or_else(|| label.into(), |c| c.name.clone()),
            found: check.map(|c| FoundCheck {
                check_id: c.id,
                status: c.status,
                evidence_intact: evidence_intact(c.id),
            }),
        }
    }
}

/// Why a criterion has its status. Positive findings are listed too, so a
/// Passed criterion says what it rests on.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Reason {
    /// The method needs a mapped check and there is none.
    NoCheckMapped,
    /// A mapped check is not in this run, or it never finished.
    CheckNotRun {
        check: String,
    },
    CheckPassed {
        check: String,
    },
    CheckFailed {
        check: String,
        status: CheckStatus,
    },
    /// The check passed, but its stored evidence changed or went missing.
    EvidenceChanged {
        check: String,
    },
    /// The method needs a reviewer's decision and there is none.
    ReviewRequired,
    ReviewPassed,
    ReviewFailed,
    /// The criterion was edited after it was reviewed.
    ReviewOutdated,
}

impl Reason {
    /// A stable code for the UI and reports.
    pub fn code(&self) -> &'static str {
        match self {
            Self::NoCheckMapped => "no_check_mapped",
            Self::CheckNotRun { .. } => "check_not_run",
            Self::CheckPassed { .. } => "check_passed",
            Self::CheckFailed { .. } => "check_failed",
            Self::EvidenceChanged { .. } => "evidence_changed",
            Self::ReviewRequired => "review_required",
            Self::ReviewPassed => "review_passed",
            Self::ReviewFailed => "review_failed",
            Self::ReviewOutdated => "review_outdated",
        }
    }

    /// One sentence for a person to read.
    pub fn describe(&self) -> String {
        match self {
            Self::NoCheckMapped => "No check is mapped to this criterion, so no result \
                                    can count for it."
                .into(),
            Self::CheckNotRun { check } => format!("{check} did not run in this run."),
            Self::CheckPassed { check } => format!("{check} passed."),
            Self::CheckFailed { check, status } => match status {
                CheckStatus::TimedOut => format!("{check} timed out."),
                _ => format!("{check} failed."),
            },
            Self::EvidenceChanged { check } => format!(
                "{check} passed, but its stored evidence changed or went missing since capture."
            ),
            Self::ReviewRequired => "Needs a reviewer's decision.".into(),
            Self::ReviewPassed => "A reviewer marked it passed.".into(),
            Self::ReviewFailed => "A reviewer marked it failed.".into(),
            Self::ReviewOutdated => {
                "The criterion changed after it was reviewed, so that review no longer counts."
                    .into()
            }
        }
    }
}

/// One criterion's result for a run, with every reason behind it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CriterionEvaluation {
    pub criterion_id: Uuid,
    pub status: CriterionStatus,
    pub reasons: Vec<Reason>,
    pub checks: Vec<CheckSupport>,
    /// The latest review, current or not (see [`Reason::ReviewOutdated`]).
    pub review: Option<CriterionReview>,
}

/// Evaluate `criterion` from its mapped checks in a run and its latest
/// review there. See the module documentation for the rules.
pub fn evaluate_criterion(
    criterion: &AcceptanceCriterion,
    checks: Vec<CheckSupport>,
    review: Option<CriterionReview>,
) -> CriterionEvaluation {
    let method = criterion.verification_method;
    let needs_review = matches!(
        method,
        VerificationMethod::Manual | VerificationMethod::EvidenceRequired
    );
    let needs_check = matches!(
        method,
        VerificationMethod::Automated | VerificationMethod::EvidenceRequired
    );
    let review = review.filter(|r| r.criterion_id == criterion.id);

    let mut reasons = Vec::new();
    let (mut failed, mut inconclusive, mut unverified) = (false, false, false);

    let current = match &review {
        Some(r) if r.is_current(criterion) => Some(r.outcome),
        Some(_) => {
            reasons.push(Reason::ReviewOutdated);
            None
        }
        None => None,
    };
    match current {
        Some(ReviewOutcome::Failed) => {
            failed = true;
            reasons.push(Reason::ReviewFailed);
        }
        Some(ReviewOutcome::Passed) => reasons.push(Reason::ReviewPassed),
        None if needs_review => {
            unverified = true;
            reasons.push(Reason::ReviewRequired);
        }
        None => {}
    }

    if checks.is_empty() && needs_check {
        unverified = true;
        reasons.push(Reason::NoCheckMapped);
    }
    for c in &checks {
        let check = c.label.clone();
        let Some(found) = &c.found else {
            unverified = true;
            reasons.push(Reason::CheckNotRun { check });
            continue;
        };
        match found.status {
            CheckStatus::Passed if found.evidence_intact => {
                reasons.push(Reason::CheckPassed { check });
            }
            CheckStatus::Passed => {
                inconclusive = true;
                reasons.push(Reason::EvidenceChanged { check });
            }
            status @ (CheckStatus::Failed | CheckStatus::TimedOut) => {
                failed = true;
                reasons.push(Reason::CheckFailed { check, status });
            }
            CheckStatus::Queued
            | CheckStatus::Running
            | CheckStatus::Skipped
            | CheckStatus::Cancelled => {
                unverified = true;
                reasons.push(Reason::CheckNotRun { check });
            }
        }
    }

    let status = if failed {
        CriterionStatus::Failed
    } else if inconclusive {
        CriterionStatus::Inconclusive
    } else if unverified {
        CriterionStatus::Unverified
    } else {
        CriterionStatus::Passed
    };
    CriterionEvaluation {
        criterion_id: criterion.id,
        status,
        reasons,
        checks,
        review,
    }
}

/// The overall result of a run for its task.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Verdict {
    /// The run completed and every criterion passed.
    Verified,
    /// Some criteria passed and none failed; the rest are unverified or
    /// inconclusive (or the run did not complete).
    PartiallyVerified,
    /// A criterion failed, or none passed.
    NotVerified,
}

impl Verdict {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Verified => "verified",
            Self::PartiallyVerified => "partially_verified",
            Self::NotVerified => "not_verified",
        }
    }

    pub fn parse(s: &str) -> Option<Self> {
        [Self::Verified, Self::PartiallyVerified, Self::NotVerified]
            .into_iter()
            .find(|v| v.as_str() == s)
    }
}

impl fmt::Display for Verdict {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.as_str())
    }
}

/// The verdict of a run from its criteria. Every criterion is required.
/// `Verified` needs a completed run and every criterion passed; any failed
/// criterion, or none passed, is `NotVerified`.
pub fn verdict(run_status: RunStatus, criteria: &[CriterionEvaluation]) -> Verdict {
    let count = |s: CriterionStatus| criteria.iter().filter(|c| c.status == s).count();
    let passed = count(CriterionStatus::Passed);
    if criteria.is_empty() || passed == 0 || count(CriterionStatus::Failed) > 0 {
        Verdict::NotVerified
    } else if passed == criteria.len() && run_status == RunStatus::Completed {
        Verdict::Verified
    } else {
        Verdict::PartiallyVerified
    }
}

#[cfg(test)]
mod tests {
    use std::path::PathBuf;

    use super::*;
    use crate::run::{CheckCommand, IsolationMode, PlannedCheck};
    use crate::{Baseline, CriterionDraft, Task};

    fn task(methods: &[VerificationMethod]) -> Task {
        let drafts = methods
            .iter()
            .enumerate()
            .map(|(i, m)| CriterionDraft::new(format!("criterion {i}"), *m))
            .collect();
        let mut t = Task::new(Uuid::new_v4(), "t", "", drafts).unwrap();
        t.start(Baseline::default()).unwrap();
        t
    }

    const TESTS: Uuid = Uuid::from_u128(1);
    const LINT: Uuid = Uuid::from_u128(2);

    fn command(id: Uuid) -> CheckCommand {
        CheckCommand {
            program: "pnpm".into(),
            args: vec![],
            working_dir: PathBuf::from(r"C:\repo"),
            timeout_secs: 60,
            hash: "h".into(),
            command_id: Some(id),
        }
    }

    /// A finished run: Git diff, Tests and Lint with the given statuses.
    fn run_of(task: &Task, statuses: [CheckStatus; 3]) -> VerificationRun {
        let plan = vec![
            PlannedCheck {
                name: "Git diff".into(),
                kind: CheckKind::GitDiff,
                command: None,
            },
            PlannedCheck {
                name: "Tests".into(),
                kind: CheckKind::Test,
                command: Some(command(TESTS)),
            },
            PlannedCheck {
                name: "Lint".into(),
                kind: CheckKind::Lint,
                command: Some(command(LINT)),
            },
        ];
        let mut run = VerificationRun::queue(
            task,
            None,
            IsolationMode::Worktree,
            PathBuf::from(r"C:\repo"),
            plan,
        )
        .unwrap();
        run.status = RunStatus::Completed;
        for (c, s) in run.checks.iter_mut().zip(statuses) {
            c.status = s;
        }
        run
    }

    fn green(task: &Task) -> VerificationRun {
        run_of(task, [CheckStatus::Passed; 3])
    }

    fn support(run: &VerificationRun, targets: &[CheckTarget]) -> Vec<CheckSupport> {
        targets
            .iter()
            .map(|t| CheckSupport::find(*t, "stored name", run, |_| true))
            .collect()
    }

    fn review(run: &VerificationRun, c: &AcceptanceCriterion, o: ReviewOutcome) -> CriterionReview {
        CriterionReview::new(run, c, o, "looked at it").unwrap()
    }

    fn codes(e: &CriterionEvaluation) -> Vec<&'static str> {
        e.reasons.iter().map(Reason::code).collect()
    }

    // --- mapping -----------------------------------------------------------

    #[test]
    fn targets_match_the_check_they_name() {
        let t = task(&[VerificationMethod::Automated]);
        let run = green(&t);
        assert!(CheckTarget::Command(TESTS).matches(&run.checks[1]));
        assert!(!CheckTarget::Command(TESTS).matches(&run.checks[2]));
        assert!(CheckTarget::Builtin(CheckKind::GitDiff).matches(&run.checks[0]));
        assert!(!CheckTarget::Builtin(CheckKind::ChangedFiles).matches(&run.checks[0]));
        // A check recorded without its command id matches no command.
        let mut old = run.checks[1].clone();
        old.command.as_mut().unwrap().command_id = None;
        assert!(!CheckTarget::Command(TESTS).matches(&old));
    }

    #[test]
    fn only_git_checks_are_builtin_targets() {
        assert!(CheckTarget::builtin(CheckKind::ChangedFiles).is_ok());
        assert_eq!(
            CheckTarget::builtin(CheckKind::Test),
            Err(DomainError::NotABuiltinCheck(CheckKind::Test))
        );
        assert_eq!(
            validate_targets(vec![CheckTarget::Builtin(CheckKind::Build)]),
            Err(DomainError::NotABuiltinCheck(CheckKind::Build))
        );
    }

    #[test]
    fn mappings_drop_duplicates_and_are_bounded() {
        let t = vec![
            CheckTarget::Command(TESTS),
            CheckTarget::Builtin(CheckKind::GitDiff),
            CheckTarget::Command(TESTS),
        ];
        assert_eq!(validate_targets(t).unwrap().len(), 2);
        let many = (0..=MAX_CHECK_TARGETS as u128)
            .map(|i| CheckTarget::Command(Uuid::from_u128(i)))
            .collect();
        assert_eq!(
            validate_targets(many),
            Err(DomainError::TooManyCheckTargets {
                max: MAX_CHECK_TARGETS
            })
        );
    }

    // --- reviews -----------------------------------------------------------

    #[test]
    fn a_review_needs_a_finished_run_of_the_same_task_and_a_note() {
        let t = task(&[VerificationMethod::Manual]);
        let c = &t.criteria[0];
        let mut run = green(&t);
        run.status = RunStatus::Running;
        assert_eq!(
            CriterionReview::new(&run, c, ReviewOutcome::Passed, "ok"),
            Err(DomainError::RunNotFinished(RunStatus::Running))
        );
        run.status = RunStatus::Cancelled;
        assert!(CriterionReview::new(&run, c, ReviewOutcome::Passed, "ok").is_ok());

        let other = task(&[VerificationMethod::Manual]);
        assert_eq!(
            CriterionReview::new(&run, &other.criteria[0], ReviewOutcome::Passed, "ok"),
            Err(DomainError::CriterionNotFound(other.criteria[0].id))
        );
        assert_eq!(
            CriterionReview::new(&run, c, ReviewOutcome::Failed, "  \n "),
            Err(DomainError::EmptyReviewNote)
        );
        assert_eq!(
            CriterionReview::new(&run, c, ReviewOutcome::Failed, "x".repeat(4_001)),
            Err(DomainError::ReviewNoteTooLong {
                max: MAX_REVIEW_NOTE_LEN
            })
        );
        let r = CriterionReview::new(&run, c, ReviewOutcome::Failed, "  broken  ").unwrap();
        assert_eq!(r.note, "broken");
        assert_eq!(r.criterion_description, c.description);
    }

    #[test]
    fn outcomes_and_verdicts_round_trip() {
        for s in ["passed", "failed"] {
            assert_eq!(ReviewOutcome::parse(s).unwrap().as_str(), s);
        }
        for s in ["verified", "partially_verified", "not_verified"] {
            assert_eq!(Verdict::parse(s).unwrap().as_str(), s);
        }
        assert_eq!(ReviewOutcome::parse("unverified"), None);
        assert_eq!(Verdict::parse("ok"), None);
    }

    // --- automated -----------------------------------------------------------

    #[test]
    fn a_green_run_alone_never_passes_an_unmapped_criterion() {
        let t = task(&[VerificationMethod::Automated]);
        let run = green(&t);
        let e = evaluate_criterion(&t.criteria[0], vec![], None);
        assert_eq!(e.status, CriterionStatus::Unverified);
        assert_eq!(codes(&e), ["no_check_mapped"]);

        // A passing review does not stand in for a check either.
        let r = review(&run, &t.criteria[0], ReviewOutcome::Passed);
        let e = evaluate_criterion(&t.criteria[0], vec![], Some(r));
        assert_eq!(e.status, CriterionStatus::Unverified);
    }

    #[test]
    fn an_automated_criterion_passes_when_every_mapped_check_passed() {
        let t = task(&[VerificationMethod::Automated]);
        let run = green(&t);
        let s = support(
            &run,
            &[
                CheckTarget::Command(TESTS),
                CheckTarget::Builtin(CheckKind::GitDiff),
            ],
        );
        let e = evaluate_criterion(&t.criteria[0], s, None);
        assert_eq!(e.status, CriterionStatus::Passed);
        assert_eq!(codes(&e), ["check_passed", "check_passed"]);
        assert_eq!(
            e.reasons[0].describe(),
            "Tests passed.",
            "named as in the run"
        );
    }

    #[test]
    fn a_failed_or_timed_out_mapped_check_fails_the_criterion() {
        let t = task(&[VerificationMethod::Automated]);
        for status in [CheckStatus::Failed, CheckStatus::TimedOut] {
            let run = run_of(&t, [CheckStatus::Passed, status, CheckStatus::Passed]);
            let s = support(
                &run,
                &[CheckTarget::Command(TESTS), CheckTarget::Command(LINT)],
            );
            let e = evaluate_criterion(&t.criteria[0], s, None);
            assert_eq!(e.status, CriterionStatus::Failed);
            assert_eq!(
                e.reasons[0],
                Reason::CheckFailed {
                    check: "Tests".into(),
                    status
                }
            );
        }
        // An unmapped failing check does not matter.
        let run = run_of(
            &t,
            [
                CheckStatus::Passed,
                CheckStatus::Failed,
                CheckStatus::Passed,
            ],
        );
        let e = evaluate_criterion(
            &t.criteria[0],
            support(&run, &[CheckTarget::Command(LINT)]),
            None,
        );
        assert_eq!(e.status, CriterionStatus::Passed);
    }

    #[test]
    fn a_mapped_check_that_did_not_run_leaves_the_criterion_unverified() {
        let t = task(&[VerificationMethod::Automated]);
        for status in [
            CheckStatus::Skipped,
            CheckStatus::Cancelled,
            CheckStatus::Queued,
            CheckStatus::Running,
        ] {
            let run = run_of(&t, [CheckStatus::Passed, status, CheckStatus::Passed]);
            let e = evaluate_criterion(
                &t.criteria[0],
                support(&run, &[CheckTarget::Command(TESTS)]),
                None,
            );
            assert_eq!(e.status, CriterionStatus::Unverified, "{status}");
            assert_eq!(codes(&e), ["check_not_run"]);
        }
        // Not in the run's profile at all: named by its stored label.
        let run = green(&t);
        let missing = Uuid::from_u128(99);
        let e = evaluate_criterion(
            &t.criteria[0],
            support(&run, &[CheckTarget::Command(missing)]),
            None,
        );
        assert_eq!(e.status, CriterionStatus::Unverified);
        assert_eq!(
            e.reasons,
            [Reason::CheckNotRun {
                check: "stored name".into()
            }]
        );
        assert_eq!(e.checks[0].found, None);
    }

    #[test]
    fn changed_evidence_makes_a_passed_check_inconclusive() {
        let t = task(&[VerificationMethod::Automated]);
        let run = green(&t);
        let tests_id = run.checks[1].id;
        let s = vec![
            CheckSupport::find(CheckTarget::Command(TESTS), "", &run, |id| id != tests_id),
            CheckSupport::find(CheckTarget::Command(LINT), "", &run, |id| id != tests_id),
        ];
        let e = evaluate_criterion(&t.criteria[0], s, None);
        assert_eq!(e.status, CriterionStatus::Inconclusive);
        assert_eq!(codes(&e), ["evidence_changed", "check_passed"]);
    }

    // --- manual and evidence required ----------------------------------------

    #[test]
    fn a_manual_criterion_needs_a_passing_review() {
        let t = task(&[VerificationMethod::Manual]);
        let c = &t.criteria[0];
        let run = green(&t);
        let e = evaluate_criterion(c, vec![], None);
        assert_eq!(e.status, CriterionStatus::Unverified);
        assert_eq!(codes(&e), ["review_required"]);

        let e = evaluate_criterion(c, vec![], Some(review(&run, c, ReviewOutcome::Passed)));
        assert_eq!(e.status, CriterionStatus::Passed);
        assert_eq!(codes(&e), ["review_passed"]);

        let e = evaluate_criterion(c, vec![], Some(review(&run, c, ReviewOutcome::Failed)));
        assert_eq!(e.status, CriterionStatus::Failed);
    }

    #[test]
    fn a_passing_review_does_not_override_a_failed_mapped_check() {
        let t = task(&[VerificationMethod::Manual]);
        let c = &t.criteria[0];
        let run = run_of(
            &t,
            [
                CheckStatus::Passed,
                CheckStatus::Failed,
                CheckStatus::Passed,
            ],
        );
        let e = evaluate_criterion(
            c,
            support(&run, &[CheckTarget::Command(TESTS)]),
            Some(review(&run, c, ReviewOutcome::Passed)),
        );
        assert_eq!(e.status, CriterionStatus::Failed);
        assert_eq!(codes(&e), ["review_passed", "check_failed"]);
    }

    #[test]
    fn a_failing_review_fails_any_criterion() {
        let t = task(&[VerificationMethod::Automated]);
        let c = &t.criteria[0];
        let run = green(&t);
        let e = evaluate_criterion(
            c,
            support(&run, &[CheckTarget::Command(TESTS)]),
            Some(review(&run, c, ReviewOutcome::Failed)),
        );
        assert_eq!(e.status, CriterionStatus::Failed);
    }

    #[test]
    fn evidence_required_needs_both_a_mapped_check_and_a_review() {
        let t = task(&[VerificationMethod::EvidenceRequired]);
        let c = &t.criteria[0];
        let run = green(&t);
        let mapped = || support(&run, &[CheckTarget::Builtin(CheckKind::GitDiff)]);
        let passed = || Some(review(&run, c, ReviewOutcome::Passed));

        let e = evaluate_criterion(c, mapped(), None);
        assert_eq!(e.status, CriterionStatus::Unverified);
        assert_eq!(codes(&e), ["review_required", "check_passed"]);

        let e = evaluate_criterion(c, vec![], passed());
        assert_eq!(e.status, CriterionStatus::Unverified);
        assert_eq!(codes(&e), ["review_passed", "no_check_mapped"]);

        assert_eq!(
            evaluate_criterion(c, mapped(), passed()).status,
            CriterionStatus::Passed
        );
    }

    #[test]
    fn a_review_of_an_edited_criterion_no_longer_counts() {
        let mut t = task(&[VerificationMethod::Manual]);
        let run = green(&t);
        let r = review(&run, &t.criteria[0], ReviewOutcome::Passed);
        let id = t.criteria[0].id;
        t.update(
            "t",
            "",
            vec![CriterionDraft {
                id: Some(id),
                description: "reworded".into(),
                verification_method: VerificationMethod::Manual,
            }],
        )
        .unwrap();
        let e = evaluate_criterion(&t.criteria[0], vec![], Some(r.clone()));
        assert_eq!(e.status, CriterionStatus::Unverified);
        assert_eq!(codes(&e), ["review_outdated", "review_required"]);
        assert_eq!(e.review, Some(r), "the stale review is still shown");

        // A review of another criterion is ignored outright.
        let other = task(&[VerificationMethod::Manual]);
        let other_run = green(&other);
        let foreign = review(&other_run, &other.criteria[0], ReviewOutcome::Passed);
        let e = evaluate_criterion(&t.criteria[0], vec![], Some(foreign));
        assert_eq!(e.review, None);
        assert_eq!(codes(&e), ["review_required"]);
    }

    #[test]
    fn the_worst_finding_wins() {
        let t = task(&[VerificationMethod::Automated]);
        let run = run_of(
            &t,
            [
                CheckStatus::Skipped,
                CheckStatus::Passed,
                CheckStatus::Passed,
            ],
        );
        let tests_id = run.checks[1].id;
        // Not run (unverified) + changed evidence (inconclusive): inconclusive.
        let s = vec![
            CheckSupport::find(CheckTarget::Builtin(CheckKind::GitDiff), "", &run, |_| true),
            CheckSupport::find(CheckTarget::Command(TESTS), "", &run, |id| id != tests_id),
        ];
        assert_eq!(
            evaluate_criterion(&t.criteria[0], s, None).status,
            CriterionStatus::Inconclusive
        );
        // ... plus a failure: failed.
        let run = run_of(
            &t,
            [
                CheckStatus::Skipped,
                CheckStatus::Passed,
                CheckStatus::Failed,
            ],
        );
        let s = support(
            &run,
            &[
                CheckTarget::Builtin(CheckKind::GitDiff),
                CheckTarget::Command(TESTS),
                CheckTarget::Command(LINT),
            ],
        );
        assert_eq!(
            evaluate_criterion(&t.criteria[0], s, None).status,
            CriterionStatus::Failed
        );
    }

    #[test]
    fn every_reason_reads_as_a_sentence() {
        let all = [
            Reason::NoCheckMapped,
            Reason::CheckNotRun { check: "A".into() },
            Reason::CheckPassed { check: "A".into() },
            Reason::CheckFailed {
                check: "A".into(),
                status: CheckStatus::Failed,
            },
            Reason::CheckFailed {
                check: "A".into(),
                status: CheckStatus::TimedOut,
            },
            Reason::EvidenceChanged { check: "A".into() },
            Reason::ReviewRequired,
            Reason::ReviewPassed,
            Reason::ReviewFailed,
            Reason::ReviewOutdated,
        ];
        for r in all {
            assert!(r.describe().ends_with('.'), "{r:?}");
            assert!(!r.code().is_empty());
        }
    }

    // --- verdict -------------------------------------------------------------

    fn evaluation(status: CriterionStatus) -> CriterionEvaluation {
        CriterionEvaluation {
            criterion_id: Uuid::new_v4(),
            status,
            reasons: vec![],
            checks: vec![],
            review: None,
        }
    }

    fn verdict_of(run: RunStatus, statuses: &[CriterionStatus]) -> Verdict {
        let e: Vec<_> = statuses.iter().map(|s| evaluation(*s)).collect();
        verdict(run, &e)
    }

    #[test]
    fn verified_needs_every_criterion_passed_in_a_completed_run() {
        use CriterionStatus::*;
        assert_eq!(
            verdict_of(RunStatus::Completed, &[Passed, Passed]),
            Verdict::Verified
        );
        for run in [RunStatus::Cancelled, RunStatus::Failed] {
            assert_eq!(
                verdict_of(run, &[Passed, Passed]),
                Verdict::PartiallyVerified
            );
        }
    }

    #[test]
    fn failed_unverified_and_inconclusive_each_block_verified() {
        use CriterionStatus::*;
        let r = RunStatus::Completed;
        assert_eq!(verdict_of(r, &[Passed, Failed]), Verdict::NotVerified);
        assert_eq!(
            verdict_of(r, &[Passed, Unverified]),
            Verdict::PartiallyVerified
        );
        assert_eq!(
            verdict_of(r, &[Passed, Inconclusive]),
            Verdict::PartiallyVerified
        );
        assert_eq!(
            verdict_of(r, &[Passed, Unverified, Failed]),
            Verdict::NotVerified
        );
    }

    #[test]
    fn nothing_passed_is_not_verified() {
        use CriterionStatus::*;
        let r = RunStatus::Completed;
        assert_eq!(verdict_of(r, &[]), Verdict::NotVerified);
        assert_eq!(verdict_of(r, &[Unverified]), Verdict::NotVerified);
        assert_eq!(
            verdict_of(r, &[Inconclusive, Unverified]),
            Verdict::NotVerified
        );
    }

    /// Every combination of two criterion statuses and every finished run
    /// status, checked against the rule written out independently.
    #[test]
    fn verdict_table_is_exhaustive() {
        use CriterionStatus::*;
        let statuses = [Passed, Failed, Unverified, Inconclusive];
        for run in [
            RunStatus::Completed,
            RunStatus::Failed,
            RunStatus::Cancelled,
        ] {
            for a in statuses {
                for b in statuses {
                    let all = [a, b];
                    let expected = if all.contains(&Failed) || !all.contains(&Passed) {
                        Verdict::NotVerified
                    } else if all == [Passed, Passed] && run == RunStatus::Completed {
                        Verdict::Verified
                    } else {
                        Verdict::PartiallyVerified
                    };
                    assert_eq!(verdict_of(run, &all), expected, "{run} {a:?} {b:?}");
                }
            }
        }
    }
}
