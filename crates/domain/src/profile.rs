//! Verification profiles: the commands a project's checks run, and the
//! user's approval of each one.

use std::fmt;
use std::path::{Component, Path};

use chrono::{DateTime, SubsecRound, Utc};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use uuid::Uuid;

use crate::error::{DomainError, DomainResult};

pub const MAX_PROFILE_NAME_LEN: usize = 100;
pub const MAX_COMMANDS: usize = 32;
pub const MAX_COMMAND_NAME_LEN: usize = 100;
pub const MAX_PROGRAM_LEN: usize = 1024;
pub const MAX_ARGS: usize = 100;
pub const MAX_ARG_LEN: usize = 8192;
pub const MAX_WORKING_DIR_LEN: usize = 1024;
pub const MIN_TIMEOUT_SECS: u32 = 1;
/// Six hours: long enough for any honest test suite.
pub const MAX_TIMEOUT_SECS: u32 = 6 * 60 * 60;

/// What a check is for. The two Git kinds are built in and run no process;
/// the rest are profile commands. Plans run them in this order.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum CheckKind {
    GitDiff,
    ChangedFiles,
    Typecheck,
    Lint,
    Test,
    Build,
    Custom,
}

impl CheckKind {
    pub const ALL: [CheckKind; 7] = [
        Self::GitDiff,
        Self::ChangedFiles,
        Self::Typecheck,
        Self::Lint,
        Self::Test,
        Self::Build,
        Self::Custom,
    ];

    /// Built-in checks Verity performs itself, without running a command.
    pub fn is_builtin(self) -> bool {
        matches!(self, Self::GitDiff | Self::ChangedFiles)
    }

    pub fn as_str(self) -> &'static str {
        match self {
            Self::GitDiff => "git_diff",
            Self::ChangedFiles => "changed_files",
            Self::Typecheck => "typecheck",
            Self::Lint => "lint",
            Self::Test => "test",
            Self::Build => "build",
            Self::Custom => "custom",
        }
    }

    pub fn parse(s: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|k| k.as_str() == s)
    }
}

impl fmt::Display for CheckKind {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.as_str())
    }
}

/// Command content from the user. `id` names an existing command when
/// editing, so its approval can survive an edit that changes nothing it
/// executes.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CommandDraft {
    pub id: Option<Uuid>,
    pub name: String,
    pub kind: CheckKind,
    /// A bare name looked up on `PATH`, a path relative to the working
    /// directory, or an absolute path.
    pub program: String,
    pub args: Vec<String>,
    /// Relative to the checkout the run uses; `None` is its top level.
    pub working_dir: Option<String>,
    pub timeout_secs: u32,
}

/// The user's approval of one exact command.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Approval {
    /// [`ProfileCommand::hash`] at the moment of approval.
    pub hash: String,
    pub approved_at: DateTime<Utc>,
}

/// One command of a profile. It runs only while approved: approval records
/// the hash of what executes (program, arguments, working directory), so
/// any change to those needs a new approval.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ProfileCommand {
    pub id: Uuid,
    pub name: String,
    pub kind: CheckKind,
    pub program: String,
    pub args: Vec<String>,
    pub working_dir: Option<String>,
    pub timeout_secs: u32,
    pub approval: Option<Approval>,
}

impl ProfileCommand {
    /// Validate a draft into a command. A new command is never approved.
    pub fn from_draft(draft: CommandDraft) -> DomainResult<Self> {
        let name = draft.name.trim().to_owned();
        if name.is_empty() {
            return Err(DomainError::EmptyCommandName);
        }
        if name.chars().count() > MAX_COMMAND_NAME_LEN {
            return Err(DomainError::CommandNameTooLong {
                max: MAX_COMMAND_NAME_LEN,
            });
        }
        if draft.kind.is_builtin() {
            return Err(DomainError::BuiltinCheckKind(draft.kind));
        }
        let program = validate_program(&draft.program)?;
        if draft.args.len() > MAX_ARGS {
            return Err(DomainError::TooManyArguments { max: MAX_ARGS });
        }
        for (index, arg) in draft.args.iter().enumerate() {
            if arg.chars().count() > MAX_ARG_LEN || arg.chars().any(|c| c.is_control() && c != '\t')
            {
                return Err(DomainError::InvalidArgument { index });
            }
        }
        let working_dir = validate_working_dir(draft.working_dir.as_deref())?;
        if !(MIN_TIMEOUT_SECS..=MAX_TIMEOUT_SECS).contains(&draft.timeout_secs) {
            return Err(DomainError::InvalidTimeout {
                min: MIN_TIMEOUT_SECS,
                max: MAX_TIMEOUT_SECS,
            });
        }
        Ok(Self {
            id: draft.id.unwrap_or_else(Uuid::new_v4),
            name,
            kind: draft.kind,
            program,
            args: draft.args,
            working_dir,
            timeout_secs: draft.timeout_secs,
            approval: None,
        })
    }

    /// SHA-256 (hex) of what this command executes: program, working
    /// directory and arguments, each length-prefixed so no two different
    /// commands encode alike. Name and timeout are not part of it.
    pub fn hash(&self) -> String {
        command_hash(&self.program, &self.args, self.working_dir.as_deref())
    }

    /// Approved, and nothing it executes changed since.
    pub fn is_approved(&self) -> bool {
        self.approval
            .as_ref()
            .is_some_and(|a| a.hash == self.hash())
    }
}

/// See [`ProfileCommand::hash`].
pub fn command_hash(program: &str, args: &[String], working_dir: Option<&str>) -> String {
    let mut h = Sha256::new();
    h.update(b"verity-command-v1");
    let mut field = |bytes: &[u8]| {
        h.update((bytes.len() as u64).to_le_bytes());
        h.update(bytes);
    };
    field(program.as_bytes());
    field(working_dir.unwrap_or("").as_bytes());
    field(&(args.len() as u64).to_le_bytes());
    for arg in args {
        field(arg.as_bytes());
    }
    h.finalize().iter().map(|b| format!("{b:02x}")).collect()
}

/// A project's named set of check commands.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct VerificationProfile {
    pub id: Uuid,
    pub project_id: Uuid,
    pub name: String,
    /// In the order the user listed them; plans order them by kind.
    pub commands: Vec<ProfileCommand>,
    pub created_at: DateTime<Utc>,
    pub updated_at: DateTime<Utc>,
}

impl VerificationProfile {
    /// A new profile. None of its commands is approved.
    pub fn new(
        project_id: Uuid,
        name: impl Into<String>,
        drafts: Vec<CommandDraft>,
    ) -> DomainResult<Self> {
        let now = Utc::now().trunc_subsecs(6);
        let mut profile = Self {
            id: Uuid::new_v4(),
            project_id,
            name: String::new(),
            commands: Vec::new(),
            created_at: now,
            updated_at: now,
        };
        profile.replace(name.into(), drafts)?;
        Ok(profile)
    }

    /// Replace the name and the full command list. A command keeps its id,
    /// and its approval only while nothing it executes changed.
    pub fn update(
        &mut self,
        name: impl Into<String>,
        drafts: Vec<CommandDraft>,
    ) -> DomainResult<()> {
        self.replace(name.into(), drafts)?;
        self.updated_at = Utc::now().trunc_subsecs(6);
        Ok(())
    }

    fn replace(&mut self, name: String, drafts: Vec<CommandDraft>) -> DomainResult<()> {
        let name = name.trim().to_owned();
        if name.is_empty() {
            return Err(DomainError::EmptyProfileName);
        }
        if name.chars().count() > MAX_PROFILE_NAME_LEN {
            return Err(DomainError::ProfileNameTooLong {
                max: MAX_PROFILE_NAME_LEN,
            });
        }
        if drafts.len() > MAX_COMMANDS {
            return Err(DomainError::TooManyCommands { max: MAX_COMMANDS });
        }
        let mut commands = Vec::with_capacity(drafts.len());
        for draft in drafts {
            let previous = match draft.id {
                Some(id) => Some(
                    self.commands
                        .iter()
                        .find(|c| c.id == id)
                        .ok_or(DomainError::CommandNotFound(id))?,
                ),
                None => None,
            };
            if let Some(id) = draft.id
                && commands.iter().any(|c: &ProfileCommand| c.id == id)
            {
                return Err(DomainError::CommandNotFound(id));
            }
            let mut command = ProfileCommand::from_draft(draft)?;
            if let Some(prev) = previous
                && prev.is_approved()
                && prev.hash() == command.hash()
            {
                command.approval = prev.approval.clone();
            }
            commands.push(command);
        }
        self.name = name;
        self.commands = commands;
        Ok(())
    }

    /// Approve one command, as the user saw it: `expected_hash` is the hash
    /// shown with the exact program and arguments. If the command changed
    /// since, the approval is refused.
    pub fn approve(&mut self, command_id: Uuid, expected_hash: &str) -> DomainResult<()> {
        let command = self
            .commands
            .iter_mut()
            .find(|c| c.id == command_id)
            .ok_or(DomainError::CommandNotFound(command_id))?;
        if command.hash() != expected_hash {
            return Err(DomainError::ApprovalOutdated(command_id));
        }
        command.approval = Some(Approval {
            hash: expected_hash.to_owned(),
            approved_at: Utc::now().trunc_subsecs(6),
        });
        self.updated_at = Utc::now().trunc_subsecs(6);
        Ok(())
    }

    /// Commands that need (new) approval before the profile can run.
    pub fn unapproved(&self) -> Vec<&ProfileCommand> {
        self.commands.iter().filter(|c| !c.is_approved()).collect()
    }
}

fn validate_program(program: &str) -> DomainResult<String> {
    let program = program.trim();
    if program.is_empty() {
        return Err(DomainError::EmptyProgram);
    }
    let bad = || DomainError::InvalidProgram(program.to_owned());
    if program.chars().count() > MAX_PROGRAM_LEN || program.chars().any(char::is_control) {
        return Err(bad());
    }
    // A relative path must not climb out of the checkout. (Absolute paths
    // name an installed tool; they are approved as written.)
    let path = Path::new(program);
    if !is_absolute(program) && path.components().any(|c| matches!(c, Component::ParentDir)) {
        return Err(bad());
    }
    Ok(program.to_owned())
}

/// `None` for the checkout's top level; otherwise a relative path with no
/// `..`, normalized to `/` separators.
fn validate_working_dir(dir: Option<&str>) -> DomainResult<Option<String>> {
    let Some(dir) = dir.map(str::trim) else {
        return Ok(None);
    };
    if dir.is_empty() || dir == "." {
        return Ok(None);
    }
    let bad = || DomainError::InvalidWorkingDirectory(dir.to_owned());
    if dir.chars().count() > MAX_WORKING_DIR_LEN || dir.chars().any(char::is_control) {
        return Err(bad());
    }
    if is_absolute(dir) || dir.starts_with(['/', '\\']) {
        return Err(bad());
    }
    let mut parts = Vec::new();
    for part in dir.split(['/', '\\']) {
        match part {
            "" | "." => {}
            ".." => return Err(bad()),
            p if p.contains(':') => return Err(bad()),
            p => parts.push(p),
        }
    }
    Ok((!parts.is_empty()).then(|| parts.join("/")))
}

/// Absolute on Windows: a drive (`C:\`, also the drive-relative `C:x`, which
/// is never inside the checkout) or a UNC/device path.
fn is_absolute(s: &str) -> bool {
    let b = s.as_bytes();
    (b.len() >= 2 && b[0].is_ascii_alphabetic() && b[1] == b':')
        || s.starts_with("\\\\")
        || s.starts_with("//")
        || Path::new(s).is_absolute()
}

#[cfg(test)]
mod tests {
    use super::*;

    pub(crate) fn draft(name: &str, program: &str, args: &[&str]) -> CommandDraft {
        CommandDraft {
            id: None,
            name: name.into(),
            kind: CheckKind::Test,
            program: program.into(),
            args: args.iter().map(|s| (*s).to_owned()).collect(),
            working_dir: None,
            timeout_secs: 600,
        }
    }

    fn profile() -> VerificationProfile {
        VerificationProfile::new(
            Uuid::new_v4(),
            "Default",
            vec![
                draft("Tests", "pnpm", &["test"]),
                draft("Lint", "pnpm", &["lint"]),
            ],
        )
        .unwrap()
    }

    #[test]
    fn new_commands_are_never_approved() {
        let p = profile();
        assert_eq!(p.unapproved().len(), 2);
        assert!(p.commands.iter().all(|c| c.approval.is_none()));
    }

    #[test]
    fn approval_is_bound_to_the_hash_the_user_saw() {
        let mut p = profile();
        let id = p.commands[0].id;
        let hash = p.commands[0].hash();
        assert_eq!(
            p.approve(id, "0000"),
            Err(DomainError::ApprovalOutdated(id))
        );
        p.approve(id, &hash).unwrap();
        assert!(p.commands[0].is_approved());
        assert_eq!(p.unapproved().len(), 1);

        let missing = Uuid::new_v4();
        assert_eq!(
            p.approve(missing, &hash),
            Err(DomainError::CommandNotFound(missing))
        );
    }

    #[test]
    fn changing_what_executes_drops_the_approval() {
        let mut p = profile();
        let (id, hash) = (p.commands[0].id, p.commands[0].hash());
        p.approve(id, &hash).unwrap();

        // Renaming or a new timeout keeps it.
        let mut same = draft("Unit tests", "pnpm", &["test"]);
        same.id = Some(id);
        same.timeout_secs = 1200;
        p.update("Default", vec![same.clone()]).unwrap();
        assert!(p.commands[0].is_approved());
        assert_eq!(p.commands[0].id, id);

        for change in [
            CommandDraft {
                args: vec!["test".into(), "--watch".into()],
                ..same.clone()
            },
            CommandDraft {
                program: "npm".into(),
                ..same.clone()
            },
            CommandDraft {
                working_dir: Some("web".into()),
                ..same.clone()
            },
        ] {
            let mut q = p.clone();
            q.update("Default", vec![change]).unwrap();
            assert!(!q.commands[0].is_approved());
            assert!(q.commands[0].approval.is_none());
        }
    }

    #[test]
    fn hashes_do_not_collide_across_field_boundaries() {
        let a = command_hash("a", &["b c".into()], None);
        let b = command_hash("a", &["b".into(), "c".into()], None);
        let c = command_hash("a b", &["c".into()], None);
        let d = command_hash("a", &["b".into()], Some("c"));
        let all = [&a, &b, &c, &d];
        for (i, x) in all.iter().enumerate() {
            assert_eq!(x.len(), 64);
            for y in &all[i + 1..] {
                assert_ne!(x, y);
            }
        }
    }

    #[test]
    fn a_stale_stored_approval_does_not_count() {
        let mut c = ProfileCommand::from_draft(draft("t", "cargo", &["test"])).unwrap();
        c.approval = Some(Approval {
            hash: command_hash("cargo", &["build".into()], None),
            approved_at: Utc::now(),
        });
        assert!(!c.is_approved());
    }

    #[test]
    fn profile_names_are_required_and_bounded() {
        let id = Uuid::new_v4();
        assert_eq!(
            VerificationProfile::new(id, "  ", vec![]),
            Err(DomainError::EmptyProfileName)
        );
        assert_eq!(
            VerificationProfile::new(id, "x".repeat(MAX_PROFILE_NAME_LEN + 1), vec![]),
            Err(DomainError::ProfileNameTooLong {
                max: MAX_PROFILE_NAME_LEN
            })
        );
        let too_many = vec![draft("t", "x", &[]); MAX_COMMANDS + 1];
        assert_eq!(
            VerificationProfile::new(id, "p", too_many),
            Err(DomainError::TooManyCommands { max: MAX_COMMANDS })
        );
        // A profile with only the built-in Git checks is fine.
        assert!(VerificationProfile::new(id, "p", vec![]).is_ok());
    }

    #[test]
    fn command_fields_are_validated() {
        let check = |d: CommandDraft| ProfileCommand::from_draft(d).unwrap_err();
        let ok = draft("t", "pnpm", &["test"]);

        assert_eq!(
            check(CommandDraft {
                name: " ".into(),
                ..ok.clone()
            }),
            DomainError::EmptyCommandName
        );
        assert_eq!(
            check(CommandDraft {
                name: "n".repeat(MAX_COMMAND_NAME_LEN + 1),
                ..ok.clone()
            }),
            DomainError::CommandNameTooLong {
                max: MAX_COMMAND_NAME_LEN
            }
        );
        assert_eq!(
            check(CommandDraft {
                kind: CheckKind::GitDiff,
                ..ok.clone()
            }),
            DomainError::BuiltinCheckKind(CheckKind::GitDiff)
        );
        assert_eq!(
            check(CommandDraft {
                program: "".into(),
                ..ok.clone()
            }),
            DomainError::EmptyProgram
        );
        for program in [r"..\evil.exe", "../x", "a\nb", r"scripts\..\..\x"] {
            assert!(
                matches!(
                    check(CommandDraft {
                        program: program.into(),
                        ..ok.clone()
                    }),
                    DomainError::InvalidProgram(_)
                ),
                "{program:?}"
            );
        }
        assert_eq!(
            check(CommandDraft {
                args: vec!["a".into(); MAX_ARGS + 1],
                ..ok.clone()
            }),
            DomainError::TooManyArguments { max: MAX_ARGS }
        );
        assert_eq!(
            check(CommandDraft {
                args: vec!["ok".into(), "line\nbreak".into()],
                ..ok.clone()
            }),
            DomainError::InvalidArgument { index: 1 }
        );
        assert_eq!(
            check(CommandDraft {
                args: vec!["x".repeat(MAX_ARG_LEN + 1)],
                ..ok.clone()
            }),
            DomainError::InvalidArgument { index: 0 }
        );
        for dir in [
            r"C:\elsewhere",
            "/abs",
            r"\\server\share",
            "..",
            r"web\..\..",
            "D:rel",
            "a/../b",
        ] {
            assert!(
                matches!(
                    check(CommandDraft {
                        working_dir: Some(dir.into()),
                        ..ok.clone()
                    }),
                    DomainError::InvalidWorkingDirectory(_)
                ),
                "{dir:?}"
            );
        }
        for secs in [0, MAX_TIMEOUT_SECS + 1] {
            assert_eq!(
                check(CommandDraft {
                    timeout_secs: secs,
                    ..ok.clone()
                }),
                DomainError::InvalidTimeout {
                    min: MIN_TIMEOUT_SECS,
                    max: MAX_TIMEOUT_SECS
                }
            );
        }
    }

    #[test]
    fn allowed_programs_and_folders_are_normalized() {
        let c = ProfileCommand::from_draft(CommandDraft {
            program: r" C:\Program Files\nodejs\node.exe ".into(),
            working_dir: Some(r".\packages\web\".into()),
            ..draft("t", "x", &[])
        })
        .unwrap();
        assert_eq!(c.program, r"C:\Program Files\nodejs\node.exe");
        assert_eq!(c.working_dir.as_deref(), Some("packages/web"));
        let c = ProfileCommand::from_draft(CommandDraft {
            program: r"scripts\check.cmd".into(),
            working_dir: Some(" . ".into()),
            ..draft("t", "x", &[])
        })
        .unwrap();
        assert_eq!(c.working_dir, None);
    }

    #[test]
    fn edits_name_only_commands_of_this_profile_once() {
        let mut p = profile();
        let stranger = Uuid::new_v4();
        let mut d = draft("t", "x", &[]);
        d.id = Some(stranger);
        assert_eq!(
            p.update("p", vec![d]),
            Err(DomainError::CommandNotFound(stranger))
        );

        let mut twice = draft("t", "x", &[]);
        twice.id = Some(p.commands[0].id);
        assert!(matches!(
            p.update("p", vec![twice.clone(), twice]),
            Err(DomainError::CommandNotFound(_))
        ));
    }

    #[test]
    fn kinds_round_trip_and_order_builtins_first() {
        for k in CheckKind::ALL {
            assert_eq!(CheckKind::parse(k.as_str()), Some(k));
        }
        assert_eq!(CheckKind::parse("deploy"), None);
        let mut kinds = vec![
            CheckKind::Custom,
            CheckKind::Test,
            CheckKind::GitDiff,
            CheckKind::Lint,
        ];
        kinds.sort();
        assert_eq!(
            kinds,
            [
                CheckKind::GitDiff,
                CheckKind::Lint,
                CheckKind::Test,
                CheckKind::Custom
            ]
        );
    }
}
