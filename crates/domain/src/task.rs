use std::collections::HashMap;
use std::fmt;

use chrono::{DateTime, SubsecRound, Utc};
use serde::{Deserialize, Serialize};
use uuid::Uuid;

use crate::change_set::Baseline;
use crate::criterion::{AcceptanceCriterion, CriterionDraft, CriterionStatus};
use crate::error::{DomainError, DomainResult};

const MAX_TITLE_LEN: usize = 200;
const MAX_DESCRIPTION_LEN: usize = 10_000;
const MAX_CRITERION_LEN: usize = 2_000;
const MAX_CRITERIA: usize = 50;

/// Task lifecycle.
///
/// ```text
/// Draft ──start──▶ Active ──complete──▶ Completed
///   │                 │                     │
///   └─────────────────┴──────archive────────┴──▶ Archived (terminal)
/// ```
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum TaskStatus {
    Draft,
    Active,
    Completed,
    Archived,
}

impl TaskStatus {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Draft => "draft",
            Self::Active => "active",
            Self::Completed => "completed",
            Self::Archived => "archived",
        }
    }

    pub fn parse(s: &str) -> Option<Self> {
        match s {
            "draft" => Some(Self::Draft),
            "active" => Some(Self::Active),
            "completed" => Some(Self::Completed),
            "archived" => Some(Self::Archived),
            _ => None,
        }
    }
}

impl fmt::Display for TaskStatus {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.as_str())
    }
}

/// A unit of work registered before an agent is asked to implement it,
/// together with the criteria that define "done".
///
/// Invariants (enforced by every constructor and mutator):
/// - the title is non-empty and trimmed; text fields respect their limits;
/// - an `Active` or `Completed` task has at least one criterion;
/// - criteria only change while the task is `Draft` or `Active`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Task {
    pub id: Uuid,
    pub project_id: Uuid,
    pub title: String,
    pub description: String,
    pub status: TaskStatus,
    /// In display order.
    pub criteria: Vec<AcceptanceCriterion>,
    pub created_at: DateTime<Utc>,
    pub updated_at: DateTime<Utc>,
    pub started_at: Option<DateTime<Utc>>,
    pub completed_at: Option<DateTime<Utc>>,
    /// What the task's changes are measured against, recorded by
    /// [`Task::start`]. `None` for drafts, and for tasks started before
    /// baselines were recorded.
    pub baseline: Option<Baseline>,
}

impl Task {
    /// Create a draft task. Any `id` on a draft is rejected: there is nothing
    /// to refer to yet.
    pub fn new(
        project_id: Uuid,
        title: impl Into<String>,
        description: impl Into<String>,
        criteria: Vec<CriterionDraft>,
    ) -> DomainResult<Self> {
        let id = Uuid::new_v4();
        // Storage keeps microseconds; truncate so a new task equals its stored copy.
        let now = Utc::now().trunc_subsecs(6);
        Ok(Self {
            id,
            project_id,
            title: validate_title(title.into())?,
            description: validate_description(description.into())?,
            status: TaskStatus::Draft,
            criteria: merge_criteria(id, &[], criteria)?,
            created_at: now,
            updated_at: now,
            started_at: None,
            completed_at: None,
            baseline: None,
        })
    }

    /// Rebuild a task from persisted values, re-checking the invariants.
    #[allow(clippy::too_many_arguments)]
    pub fn from_parts(
        id: Uuid,
        project_id: Uuid,
        title: String,
        description: String,
        status: TaskStatus,
        criteria: Vec<AcceptanceCriterion>,
        created_at: DateTime<Utc>,
        updated_at: DateTime<Utc>,
        started_at: Option<DateTime<Utc>>,
        completed_at: Option<DateTime<Utc>>,
        baseline: Option<Baseline>,
    ) -> DomainResult<Self> {
        let title = validate_title(title)?;
        let description = validate_description(description)?;
        if criteria.len() > MAX_CRITERIA {
            return Err(DomainError::TooManyCriteria { max: MAX_CRITERIA });
        }
        for c in &criteria {
            validate_criterion(c.description.clone())?;
            if c.task_id != id {
                return Err(DomainError::CriterionNotFound(c.id));
            }
        }
        if matches!(status, TaskStatus::Active | TaskStatus::Completed) && criteria.is_empty() {
            return Err(DomainError::NoCriteria);
        }
        let baseline = baseline
            .map(|b| Baseline::new(b.commit, b.was_dirty))
            .transpose()?;
        Ok(Self {
            id,
            project_id,
            title,
            description,
            status,
            criteria,
            created_at,
            updated_at,
            started_at,
            completed_at,
            baseline,
        })
    }

    pub fn is_editable(&self) -> bool {
        matches!(self.status, TaskStatus::Draft | TaskStatus::Active)
    }

    /// Replace the task's content. `criteria` is the complete desired list in
    /// display order: drafts naming an existing id keep that criterion (and
    /// its status, unless its text or method changed, which resets it to
    /// `Unverified`); drafts without an id are added; omitted criteria are
    /// removed. Nothing changes if any part is invalid.
    pub fn update(
        &mut self,
        title: impl Into<String>,
        description: impl Into<String>,
        criteria: Vec<CriterionDraft>,
    ) -> DomainResult<()> {
        if !self.is_editable() {
            return Err(DomainError::TaskNotEditable(self.status));
        }
        let title = validate_title(title.into())?;
        let description = validate_description(description.into())?;
        let criteria = merge_criteria(self.id, &self.criteria, criteria)?;
        if self.status == TaskStatus::Active && criteria.is_empty() {
            return Err(DomainError::NoCriteria);
        }

        self.title = title;
        self.description = description;
        self.criteria = criteria;
        self.touch();
        Ok(())
    }

    /// `Draft → Active`. Requires at least one acceptance criterion, and
    /// records the repository state the task's changes will be measured
    /// against.
    pub fn start(&mut self, baseline: Baseline) -> DomainResult<()> {
        self.expect_status(TaskStatus::Draft, TaskStatus::Active)?;
        if self.criteria.is_empty() {
            return Err(DomainError::NoCriteria);
        }
        self.status = TaskStatus::Active;
        self.baseline = Some(baseline);
        self.started_at = Some(self.touch());
        Ok(())
    }

    /// `Active → Completed`. This records the developer's decision that the
    /// work is done; it does not claim the criteria were verified.
    pub fn complete(&mut self) -> DomainResult<()> {
        self.expect_status(TaskStatus::Active, TaskStatus::Completed)?;
        self.status = TaskStatus::Completed;
        self.completed_at = Some(self.touch());
        Ok(())
    }

    /// Any non-archived status `→ Archived`. Archiving is final.
    pub fn archive(&mut self) -> DomainResult<()> {
        if self.status == TaskStatus::Archived {
            return Err(DomainError::InvalidTaskTransition {
                from: self.status,
                to: TaskStatus::Archived,
            });
        }
        self.status = TaskStatus::Archived;
        self.touch();
        Ok(())
    }

    fn expect_status(&self, from: TaskStatus, to: TaskStatus) -> DomainResult<()> {
        if self.status == from {
            Ok(())
        } else {
            Err(DomainError::InvalidTaskTransition {
                from: self.status,
                to,
            })
        }
    }

    /// Bump `updated_at` and return the new value.
    fn touch(&mut self) -> DateTime<Utc> {
        // Never move backwards, even if the clock does.
        let now = Utc::now().trunc_subsecs(6).max(self.updated_at);
        self.updated_at = now;
        now
    }
}

/// Resolve `drafts` against the `existing` criteria of task `task_id`.
fn merge_criteria(
    task_id: Uuid,
    existing: &[AcceptanceCriterion],
    drafts: Vec<CriterionDraft>,
) -> DomainResult<Vec<AcceptanceCriterion>> {
    if drafts.len() > MAX_CRITERIA {
        return Err(DomainError::TooManyCriteria { max: MAX_CRITERIA });
    }

    // Each existing criterion can be claimed once; a repeated id falls through
    // to `CriterionNotFound`.
    let mut unclaimed: HashMap<Uuid, &AcceptanceCriterion> =
        existing.iter().map(|c| (c.id, c)).collect();

    drafts
        .into_iter()
        .map(|draft| {
            let description = validate_criterion(draft.description)?;
            match draft.id {
                None => Ok(AcceptanceCriterion {
                    id: Uuid::new_v4(),
                    task_id,
                    description,
                    verification_method: draft.verification_method,
                    status: CriterionStatus::Unverified,
                }),
                Some(id) => {
                    let current = unclaimed
                        .remove(&id)
                        .ok_or(DomainError::CriterionNotFound(id))?;
                    let changed = current.description != description
                        || current.verification_method != draft.verification_method;
                    Ok(AcceptanceCriterion {
                        id,
                        task_id,
                        description,
                        verification_method: draft.verification_method,
                        // A verdict about the old wording says nothing about the new.
                        status: if changed {
                            CriterionStatus::Unverified
                        } else {
                            current.status
                        },
                    })
                }
            }
        })
        .collect()
}

fn validate_title(title: String) -> DomainResult<String> {
    let title = title.trim().to_owned();
    if title.is_empty() {
        return Err(DomainError::EmptyTaskTitle);
    }
    if title.chars().count() > MAX_TITLE_LEN {
        return Err(DomainError::TaskTitleTooLong { max: MAX_TITLE_LEN });
    }
    Ok(title)
}

fn validate_description(description: String) -> DomainResult<String> {
    let description = description.trim().to_owned();
    if description.chars().count() > MAX_DESCRIPTION_LEN {
        return Err(DomainError::TaskDescriptionTooLong {
            max: MAX_DESCRIPTION_LEN,
        });
    }
    Ok(description)
}

fn validate_criterion(description: String) -> DomainResult<String> {
    let description = description.trim().to_owned();
    if description.is_empty() {
        return Err(DomainError::EmptyCriterionDescription);
    }
    if description.chars().count() > MAX_CRITERION_LEN {
        return Err(DomainError::CriterionDescriptionTooLong {
            max: MAX_CRITERION_LEN,
        });
    }
    Ok(description)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::criterion::VerificationMethod::{Automated, Manual};

    fn draft(text: &str) -> CriterionDraft {
        CriterionDraft::new(text, Automated)
    }

    fn task(criteria: &[&str]) -> Task {
        Task::new(
            Uuid::new_v4(),
            "Add login",
            "",
            criteria.iter().map(|c| draft(c)).collect(),
        )
        .unwrap()
    }

    fn keep(c: &AcceptanceCriterion) -> CriterionDraft {
        CriterionDraft {
            id: Some(c.id),
            description: c.description.clone(),
            verification_method: c.verification_method,
        }
    }

    #[test]
    fn new_task_is_a_trimmed_draft_with_unverified_ordered_criteria() {
        let t = Task::new(
            Uuid::new_v4(),
            "  Add login  ",
            "  details ",
            vec![draft(" first "), CriterionDraft::new("second", Manual)],
        )
        .unwrap();

        assert_eq!(t.title, "Add login");
        assert_eq!(t.description, "details");
        assert_eq!(t.status, TaskStatus::Draft);
        let texts: Vec<_> = t.criteria.iter().map(|c| c.description.as_str()).collect();
        assert_eq!(texts, ["first", "second"]);
        assert!(t.criteria.iter().all(|c| c.task_id == t.id));
        assert!(
            t.criteria
                .iter()
                .all(|c| c.status == CriterionStatus::Unverified)
        );
        assert_eq!(t.created_at, t.updated_at);
    }

    #[test]
    fn rejects_invalid_text() {
        let p = Uuid::new_v4();
        assert_eq!(
            Task::new(p, "  ", "", vec![]).unwrap_err(),
            DomainError::EmptyTaskTitle
        );
        assert_eq!(
            Task::new(p, "x".repeat(MAX_TITLE_LEN + 1), "", vec![]).unwrap_err(),
            DomainError::TaskTitleTooLong { max: MAX_TITLE_LEN }
        );
        assert_eq!(
            Task::new(p, "t", "x".repeat(MAX_DESCRIPTION_LEN + 1), vec![]).unwrap_err(),
            DomainError::TaskDescriptionTooLong {
                max: MAX_DESCRIPTION_LEN
            }
        );
        assert_eq!(
            Task::new(p, "t", "", vec![draft("  ")]).unwrap_err(),
            DomainError::EmptyCriterionDescription
        );
        assert_eq!(
            Task::new(p, "t", "", vec![draft(&"x".repeat(MAX_CRITERION_LEN + 1))]).unwrap_err(),
            DomainError::CriterionDescriptionTooLong {
                max: MAX_CRITERION_LEN
            }
        );
        let many = (0..=MAX_CRITERIA).map(|i| draft(&i.to_string())).collect();
        assert_eq!(
            Task::new(p, "t", "", many).unwrap_err(),
            DomainError::TooManyCriteria { max: MAX_CRITERIA }
        );
    }

    #[test]
    fn new_task_rejects_criterion_ids() {
        let id = Uuid::new_v4();
        let mut d = draft("a");
        d.id = Some(id);
        assert_eq!(
            Task::new(Uuid::new_v4(), "t", "", vec![d]).unwrap_err(),
            DomainError::CriterionNotFound(id)
        );
    }

    #[test]
    fn happy_path_lifecycle_records_timestamps() {
        let mut t = task(&["works"]);
        t.start(Baseline::default()).unwrap();
        assert_eq!(t.status, TaskStatus::Active);
        assert!(t.started_at.is_some());
        assert!(t.completed_at.is_none());

        t.complete().unwrap();
        assert_eq!(t.status, TaskStatus::Completed);
        assert!(t.completed_at.unwrap() >= t.started_at.unwrap());

        t.archive().unwrap();
        assert_eq!(t.status, TaskStatus::Archived);
    }

    #[test]
    fn cannot_start_without_criteria() {
        let mut t = task(&[]);
        assert_eq!(
            t.start(Baseline::default()).unwrap_err(),
            DomainError::NoCriteria
        );
        assert_eq!(t.status, TaskStatus::Draft);
        assert!(t.started_at.is_none());
    }

    #[test]
    fn rejects_invalid_transitions() {
        let mut t = task(&["a"]);
        assert_eq!(
            t.complete().unwrap_err(),
            DomainError::InvalidTaskTransition {
                from: TaskStatus::Draft,
                to: TaskStatus::Completed
            }
        );
        t.start(Baseline::default()).unwrap();
        assert!(t.start(Baseline::default()).is_err());

        t.archive().unwrap();
        assert!(t.archive().is_err());
        assert!(t.start(Baseline::default()).is_err());
        assert!(t.complete().is_err());
    }

    #[test]
    fn draft_can_be_archived_directly() {
        let mut t = task(&[]);
        t.archive().unwrap();
        assert_eq!(t.status, TaskStatus::Archived);
    }

    #[test]
    fn update_keeps_ids_adds_removes_and_reorders() {
        let mut t = task(&["a", "b", "c"]);
        let (a, b, c) = (
            t.criteria[0].clone(),
            t.criteria[1].clone(),
            t.criteria[2].clone(),
        );

        t.update(
            "Renamed",
            "new desc",
            vec![keep(&c), draft("d"), keep(&a)], // drop b, reorder, add d
        )
        .unwrap();

        assert_eq!(t.title, "Renamed");
        assert_eq!(t.description, "new desc");
        assert_eq!(t.criteria[0].id, c.id);
        assert_eq!(t.criteria[1].description, "d");
        assert_eq!(t.criteria[2].id, a.id);
        assert!(t.criteria.iter().all(|x| x.id != b.id));
        assert_eq!(t.criteria.len(), 3);
    }

    #[test]
    fn editing_a_criterion_resets_its_status_but_untouched_ones_keep_theirs() {
        let mut t = task(&["a", "b"]);
        t.criteria[0].status = CriterionStatus::Passed;
        t.criteria[1].status = CriterionStatus::Failed;

        let mut edited = keep(&t.criteria[0]);
        edited.description = "a, reworded".into();
        let untouched = keep(&t.criteria[1]);
        t.update("Add login", "", vec![edited, untouched]).unwrap();

        assert_eq!(t.criteria[0].status, CriterionStatus::Unverified);
        assert_eq!(t.criteria[1].status, CriterionStatus::Failed);
    }

    #[test]
    fn changing_only_the_method_resets_status() {
        let mut t = task(&["a"]);
        t.criteria[0].status = CriterionStatus::Passed;
        let mut d = keep(&t.criteria[0]);
        d.verification_method = Manual;
        t.update("Add login", "", vec![d]).unwrap();
        assert_eq!(t.criteria[0].status, CriterionStatus::Unverified);
    }

    #[test]
    fn failed_update_changes_nothing() {
        let mut t = task(&["a"]);
        let before = t.clone();

        let stranger = Uuid::new_v4();
        let mut bad = draft("x");
        bad.id = Some(stranger);
        assert_eq!(
            t.update("New title", "", vec![bad]).unwrap_err(),
            DomainError::CriterionNotFound(stranger)
        );
        assert_eq!(t, before);

        assert_eq!(
            t.update("", "", vec![keep(&t.criteria[0].clone())])
                .unwrap_err(),
            DomainError::EmptyTaskTitle
        );
        assert_eq!(t, before);
    }

    #[test]
    fn duplicate_criterion_id_is_rejected() {
        let mut t = task(&["a"]);
        let k = keep(&t.criteria[0]);
        let id = k.id.unwrap();
        assert_eq!(
            t.update("t", "", vec![k.clone(), k]).unwrap_err(),
            DomainError::CriterionNotFound(id)
        );
    }

    #[test]
    fn active_task_cannot_lose_all_criteria() {
        let mut t = task(&["a"]);
        t.start(Baseline::default()).unwrap();
        assert_eq!(
            t.update("t", "", vec![]).unwrap_err(),
            DomainError::NoCriteria
        );
        assert_eq!(t.criteria.len(), 1);
    }

    #[test]
    fn draft_may_have_no_criteria_and_active_task_stays_editable() {
        let mut t = task(&[]);
        t.update("t", "", vec![]).unwrap();
        t.update("t", "", vec![draft("a")]).unwrap();
        t.start(Baseline::default()).unwrap();
        t.update("t2", "", vec![keep(&t.criteria[0].clone()), draft("b")])
            .unwrap();
        assert_eq!(t.criteria.len(), 2);
    }

    #[test]
    fn completed_and_archived_tasks_are_read_only() {
        let mut t = task(&["a"]);
        t.start(Baseline::default()).unwrap();
        t.complete().unwrap();
        assert_eq!(
            t.update("t", "", vec![keep(&t.criteria[0].clone())])
                .unwrap_err(),
            DomainError::TaskNotEditable(TaskStatus::Completed)
        );
        t.archive().unwrap();
        assert_eq!(
            t.update("t", "", vec![]).unwrap_err(),
            DomainError::TaskNotEditable(TaskStatus::Archived)
        );
    }

    #[test]
    fn mutations_advance_updated_at_monotonically() {
        let mut t = task(&["a"]);
        let created = t.updated_at;
        t.start(Baseline::default()).unwrap();
        assert!(t.updated_at >= created);
        assert_eq!(t.started_at, Some(t.updated_at));
    }

    #[test]
    fn from_parts_rechecks_invariants() {
        let t = task(&["a"]);
        let rebuild = |status, criteria: Vec<AcceptanceCriterion>| {
            Task::from_parts(
                t.id,
                t.project_id,
                t.title.clone(),
                t.description.clone(),
                status,
                criteria,
                t.created_at,
                t.updated_at,
                None,
                None,
                None,
            )
        };
        assert!(rebuild(TaskStatus::Draft, t.criteria.clone()).is_ok());
        assert_eq!(
            rebuild(TaskStatus::Active, vec![]).unwrap_err(),
            DomainError::NoCriteria
        );

        let mut foreign = t.criteria.clone();
        foreign[0].task_id = Uuid::new_v4();
        assert!(matches!(
            rebuild(TaskStatus::Draft, foreign).unwrap_err(),
            DomainError::CriterionNotFound(_)
        ));
    }

    #[test]
    fn start_records_the_baseline_and_from_parts_rechecks_it() {
        let mut t = task(&["a"]);
        let baseline = Baseline::new(Some("ab".repeat(20)), true).unwrap();
        t.start(baseline.clone()).unwrap();
        assert_eq!(t.baseline, Some(baseline));

        let corrupt = Baseline {
            commit: Some("HEAD".into()),
            was_dirty: false,
        };
        assert_eq!(
            Task::from_parts(
                t.id,
                t.project_id,
                t.title.clone(),
                t.description.clone(),
                t.status,
                t.criteria.clone(),
                t.created_at,
                t.updated_at,
                t.started_at,
                None,
                Some(corrupt),
            )
            .unwrap_err(),
            DomainError::InvalidObjectId("HEAD".into())
        );
    }

    #[test]
    fn failed_start_records_no_baseline() {
        let mut t = task(&[]);
        assert!(t.start(Baseline::default()).is_err());
        assert_eq!(t.baseline, None);
    }

    #[test]
    fn status_strings_round_trip() {
        for s in [
            TaskStatus::Draft,
            TaskStatus::Active,
            TaskStatus::Completed,
            TaskStatus::Archived,
        ] {
            assert_eq!(TaskStatus::parse(s.as_str()), Some(s));
        }
        assert_eq!(TaskStatus::parse("nope"), None);
    }
}
