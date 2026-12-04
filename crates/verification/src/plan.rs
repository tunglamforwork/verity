//! Turning a profile into the ordered checks of one run.

use std::path::Path;

use thiserror::Error;
use uuid::Uuid;
use verity_domain::{CheckCommand, CheckKind, PlannedCheck, VerificationProfile};

use crate::paths::{PathError, check_program, resolve_working_dir};

#[derive(Debug, Error, PartialEq, Eq)]
pub enum PlanError {
    /// These commands were never approved, or changed since approval.
    #[error("{} command(s) need approval before they can run", .0.len())]
    Unapproved(Vec<Uuid>),

    #[error(transparent)]
    Path(#[from] PathError),
}

/// The checks of a run in `checkout`: the built-in Git checks first, then
/// the profile's commands ordered by kind (typecheck, lint, test, build,
/// custom), keeping the profile's order within a kind.
///
/// Refuses if any command is not approved as it stands now, and resolves
/// each working directory and relative program against the real
/// filesystem, refusing anything outside `checkout`.
pub fn build_plan(
    profile: Option<&VerificationProfile>,
    checkout: &Path,
) -> Result<Vec<PlannedCheck>, PlanError> {
    let mut plan = vec![
        PlannedCheck {
            name: "Git diff".into(),
            kind: CheckKind::GitDiff,
            command: None,
        },
        PlannedCheck {
            name: "Changed files".into(),
            kind: CheckKind::ChangedFiles,
            command: None,
        },
    ];
    resolve_working_dir(checkout, None)?;
    let Some(profile) = profile else {
        return Ok(plan);
    };

    let unapproved: Vec<Uuid> = profile.unapproved().iter().map(|c| c.id).collect();
    if !unapproved.is_empty() {
        return Err(PlanError::Unapproved(unapproved));
    }

    let mut commands: Vec<_> = profile.commands.iter().collect();
    commands.sort_by_key(|c| c.kind);
    for c in commands {
        let cwd = resolve_working_dir(checkout, c.working_dir.as_deref())?;
        check_program(checkout, &cwd, &c.program)?;
        plan.push(PlannedCheck {
            name: c.name.clone(),
            kind: c.kind,
            command: Some(CheckCommand {
                program: c.program.clone(),
                args: c.args.clone(),
                working_dir: cwd,
                timeout_secs: c.timeout_secs,
                hash: c.hash(),
                command_id: Some(c.id),
            }),
        });
    }
    Ok(plan)
}

#[cfg(test)]
mod tests {
    use std::fs;

    use verity_domain::CommandDraft;

    use super::*;

    fn draft(name: &str, kind: CheckKind, dir: Option<&str>) -> CommandDraft {
        CommandDraft {
            id: None,
            name: name.into(),
            kind,
            program: "pnpm".into(),
            args: vec!["run".into(), name.into()],
            working_dir: dir.map(Into::into),
            timeout_secs: 60,
        }
    }

    fn approved(drafts: Vec<CommandDraft>) -> VerificationProfile {
        let mut p = VerificationProfile::new(Uuid::new_v4(), "p", drafts).unwrap();
        for (id, hash) in p
            .commands
            .iter()
            .map(|c| (c.id, c.hash()))
            .collect::<Vec<_>>()
        {
            p.approve(id, &hash).unwrap();
        }
        p
    }

    #[test]
    fn builtins_first_then_commands_by_kind() {
        let dir = tempfile::tempdir().unwrap();
        fs::create_dir_all(dir.path().join("web")).unwrap();
        let p = approved(vec![
            draft("build", CheckKind::Build, None),
            draft("unit", CheckKind::Test, Some("web")),
            draft("lint", CheckKind::Lint, None),
            draft("e2e", CheckKind::Test, None),
        ]);

        let plan = build_plan(Some(&p), dir.path()).unwrap();
        let names: Vec<&str> = plan.iter().map(|c| c.name.as_str()).collect();
        assert_eq!(
            names,
            ["Git diff", "Changed files", "lint", "unit", "e2e", "build"]
        );
        let unit = plan[3].command.as_ref().unwrap();
        assert_eq!(unit.working_dir, dir.path().join("web"));
        assert_eq!(unit.hash, p.commands[1].hash());
        assert!(plan[0].command.is_none());
    }

    #[test]
    fn no_profile_means_only_the_git_checks() {
        let dir = tempfile::tempdir().unwrap();
        assert_eq!(build_plan(None, dir.path()).unwrap().len(), 2);
        assert!(matches!(
            build_plan(None, &dir.path().join("gone")),
            Err(PlanError::Path(PathError::CheckoutMissing(_)))
        ));
    }

    #[test]
    fn unapproved_or_changed_commands_block_the_plan() {
        let dir = tempfile::tempdir().unwrap();
        let mut p = approved(vec![draft("a", CheckKind::Test, None)]);
        let fresh =
            VerificationProfile::new(p.project_id, "p", vec![draft("b", CheckKind::Lint, None)])
                .unwrap();
        assert_eq!(
            build_plan(Some(&fresh), dir.path()),
            Err(PlanError::Unapproved(vec![fresh.commands[0].id]))
        );

        // Tampering with what runs (bypassing `update`) voids the approval.
        p.commands[0].args.push("--and-more".into());
        assert_eq!(
            build_plan(Some(&p), dir.path()),
            Err(PlanError::Unapproved(vec![p.commands[0].id]))
        );
    }

    #[test]
    fn missing_working_directories_are_refused() {
        let dir = tempfile::tempdir().unwrap();
        let p = approved(vec![draft("a", CheckKind::Test, Some("nope"))]);
        assert_eq!(
            build_plan(Some(&p), dir.path()),
            Err(PlanError::Path(PathError::WorkingDirectoryMissing(
                "nope".into()
            )))
        );
    }
}
