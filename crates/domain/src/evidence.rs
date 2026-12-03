//! Evidence: durable, hashed copies of what a check produced or what a change
//! set contained, kept outside the repository so they survive later edits.
//!
//! A hash detects that a stored file changed after it was captured. It does
//! not prove that the command, the machine or the repository it came from
//! were trustworthy.

use std::collections::BTreeMap;
use std::fmt;

use chrono::{DateTime, SubsecRound, Utc};
use serde::{Deserialize, Serialize};
use uuid::Uuid;

use crate::error::{DomainError, DomainResult};

/// Longest stored path accepted, relative to the evidence folder.
const MAX_PATH_LEN: usize = 512;

/// What an evidence file holds.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum EvidenceKind {
    /// A check's retained standard output.
    Stdout,
    /// A check's retained standard error.
    Stderr,
    /// The full patch the Git diff check read.
    GitDiff,
    /// The file list the Changed files check produced.
    ChangedFiles,
    /// A run's `manifest.json`: every check, command and artifact hash.
    Manifest,
    /// The patch a change set recorded, copied out of the repository.
    ChangeSetPatch,
}

impl EvidenceKind {
    pub const ALL: [Self; 6] = [
        Self::Stdout,
        Self::Stderr,
        Self::GitDiff,
        Self::ChangedFiles,
        Self::Manifest,
        Self::ChangeSetPatch,
    ];

    pub fn as_str(self) -> &'static str {
        match self {
            Self::Stdout => "stdout",
            Self::Stderr => "stderr",
            Self::GitDiff => "git_diff",
            Self::ChangedFiles => "changed_files",
            Self::Manifest => "manifest",
            Self::ChangeSetPatch => "change_set_patch",
        }
    }

    pub fn parse(s: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|k| k.as_str() == s)
    }

    /// Whether `source` can produce this kind of evidence.
    fn fits(self, source: &EvidenceSource) -> bool {
        match source {
            EvidenceSource::Check { .. } => matches!(
                self,
                Self::Stdout | Self::Stderr | Self::GitDiff | Self::ChangedFiles
            ),
            EvidenceSource::Run { .. } => self == Self::Manifest,
            EvidenceSource::ChangeSet { .. } => self == Self::ChangeSetPatch,
        }
    }
}

impl fmt::Display for EvidenceKind {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.as_str())
    }
}

/// Where a piece of evidence came from.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case", tag = "type")]
pub enum EvidenceSource {
    /// One check of a verification run.
    Check { run_id: Uuid, check_id: Uuid },
    /// A verification run as a whole (its manifest).
    Run { run_id: Uuid },
    /// A change set captured from an agent session.
    ChangeSet { change_set_id: Uuid },
}

impl EvidenceSource {
    pub fn run_id(&self) -> Option<Uuid> {
        match *self {
            Self::Check { run_id, .. } | Self::Run { run_id } => Some(run_id),
            Self::ChangeSet { .. } => None,
        }
    }

    pub fn check_id(&self) -> Option<Uuid> {
        match *self {
            Self::Check { check_id, .. } => Some(check_id),
            _ => None,
        }
    }

    pub fn change_set_id(&self) -> Option<Uuid> {
        match *self {
            Self::ChangeSet { change_set_id } => Some(change_set_id),
            _ => None,
        }
    }
}

/// A stored artifact: what it is, where it came from, where it lives and
/// the SHA-256 of its bytes when it was captured.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Evidence {
    pub id: Uuid,
    pub task_id: Uuid,
    pub source: EvidenceSource,
    pub kind: EvidenceKind,
    /// Relative to the evidence folder, `/`-separated (so the data folder
    /// can move).
    pub storage_path: String,
    /// Lowercase hexadecimal SHA-256 of the file as written.
    pub sha256: String,
    pub size_bytes: u64,
    /// Facts about the source at capture time, for example the program and
    /// exit code of a check, or the commits a patch was taken between.
    pub metadata: BTreeMap<String, String>,
    pub captured_at: DateTime<Utc>,
}

impl Evidence {
    /// Record a file that was just written.
    pub fn capture(
        task_id: Uuid,
        source: EvidenceSource,
        kind: EvidenceKind,
        storage_path: String,
        sha256: String,
        size_bytes: u64,
        metadata: BTreeMap<String, String>,
    ) -> DomainResult<Self> {
        Self::from_parts(
            Uuid::new_v4(),
            task_id,
            source,
            kind,
            storage_path,
            sha256,
            size_bytes,
            metadata,
            Utc::now().trunc_subsecs(6),
        )
    }

    /// Rebuild evidence from persisted values, re-checking the invariants.
    #[allow(clippy::too_many_arguments)]
    pub fn from_parts(
        id: Uuid,
        task_id: Uuid,
        source: EvidenceSource,
        kind: EvidenceKind,
        storage_path: String,
        sha256: String,
        size_bytes: u64,
        metadata: BTreeMap<String, String>,
        captured_at: DateTime<Utc>,
    ) -> DomainResult<Self> {
        if !kind.fits(&source) {
            return Err(DomainError::EvidenceSourceMismatch(kind));
        }
        validate_storage_path(&storage_path)?;
        validate_sha256(&sha256)?;
        Ok(Self {
            id,
            task_id,
            source,
            kind,
            storage_path,
            sha256,
            size_bytes,
            metadata,
            captured_at,
        })
    }
}

/// Check that `path` is a plain relative path inside the evidence folder:
/// `/`-separated, no empty, `.` or `..` segments, no drive, backslash or
/// other character Windows treats specially.
pub fn validate_storage_path(path: &str) -> DomainResult<()> {
    let bad = || DomainError::InvalidEvidencePath(path.to_owned());
    if path.is_empty() || path.len() > MAX_PATH_LEN {
        return Err(bad());
    }
    for segment in path.split('/') {
        let ok_chars = segment.chars().all(|c| {
            !c.is_control() && !matches!(c, '\\' | ':' | '*' | '?' | '"' | '<' | '>' | '|')
        });
        if segment.is_empty()
            || segment == "."
            || segment == ".."
            || !ok_chars
            // Windows drops trailing dots and spaces, so `a.` and `a` collide.
            || segment.ends_with(['.', ' '])
        {
            return Err(bad());
        }
    }
    Ok(())
}

/// Check that `hash` is a lowercase hexadecimal SHA-256.
pub fn validate_sha256(hash: &str) -> DomainResult<()> {
    if hash.len() == 64 && hash.bytes().all(|b| matches!(b, b'0'..=b'9' | b'a'..=b'f')) {
        Ok(())
    } else {
        Err(DomainError::InvalidSha256(hash.to_owned()))
    }
}

/// What re-hashing a stored artifact found. Says only whether the file is
/// still the one captured; never whether what it records was true.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case", tag = "state")]
pub enum Integrity {
    /// The file hashes to the value recorded at capture.
    Intact,
    /// The file is there but its bytes changed since capture.
    Changed { actual_sha256: String },
    /// The file is gone (or cannot be read).
    Missing { reason: String },
}

impl Integrity {
    pub fn is_intact(&self) -> bool {
        matches!(self, Self::Intact)
    }

    /// One line for a person to read.
    pub fn describe(&self) -> String {
        match self {
            Self::Intact => "unchanged since capture".into(),
            Self::Changed { .. } => {
                "artifact changed since capture: its contents no longer match the recorded hash"
                    .into()
            }
            Self::Missing { reason } => format!("artifact missing: {reason}"),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const HASH: &str = "e3b0c44298fc1c149afbf4c8996fb92427ae41e4649b934ca495991b7852b855";

    fn check() -> EvidenceSource {
        EvidenceSource::Check {
            run_id: Uuid::new_v4(),
            check_id: Uuid::new_v4(),
        }
    }

    fn make(
        source: EvidenceSource,
        kind: EvidenceKind,
        path: &str,
        hash: &str,
    ) -> DomainResult<Evidence> {
        Evidence::capture(
            Uuid::new_v4(),
            source,
            kind,
            path.into(),
            hash.into(),
            0,
            BTreeMap::new(),
        )
    }

    #[test]
    fn valid_evidence_round_trips_its_source() {
        let src = check();
        let e = make(src, EvidenceKind::Stdout, "t/r/01-test.stdout.log", HASH).unwrap();
        assert_eq!(e.source.run_id(), src.run_id());
        assert_eq!(e.source.check_id(), src.check_id());
        assert_eq!(e.source.change_set_id(), None);
        for kind in EvidenceKind::ALL {
            assert_eq!(EvidenceKind::parse(kind.as_str()), Some(kind));
        }
        assert_eq!(EvidenceKind::parse("nope"), None);
    }

    #[test]
    fn kind_must_match_its_source() {
        let run = EvidenceSource::Run {
            run_id: Uuid::new_v4(),
        };
        let cs = EvidenceSource::ChangeSet {
            change_set_id: Uuid::new_v4(),
        };
        assert!(make(run, EvidenceKind::Manifest, "a/manifest.json", HASH).is_ok());
        assert!(make(cs, EvidenceKind::ChangeSetPatch, "a/b.patch", HASH).is_ok());
        assert_eq!(
            make(run, EvidenceKind::Stdout, "a/b", HASH).unwrap_err(),
            DomainError::EvidenceSourceMismatch(EvidenceKind::Stdout)
        );
        assert_eq!(
            make(check(), EvidenceKind::ChangeSetPatch, "a/b", HASH).unwrap_err(),
            DomainError::EvidenceSourceMismatch(EvidenceKind::ChangeSetPatch)
        );
        assert!(make(cs, EvidenceKind::Manifest, "a/b", HASH).is_err());
    }

    #[test]
    fn storage_paths_stay_inside_the_evidence_folder() {
        for good in ["a", "t/r/01-cargo test.stdout.log", "ü/ß.patch"] {
            assert!(validate_storage_path(good).is_ok(), "{good}");
        }
        let long = "a/".repeat(300);
        for bad in [
            "",
            "/a",
            "a/",
            "a//b",
            "../a",
            "a/../b",
            "./a",
            "a\\b",
            "C:/a",
            "a/b.",
            "a/b ",
            "a/b?",
            "a/\u{1}",
            long.as_str(),
        ] {
            assert_eq!(
                make(check(), EvidenceKind::Stdout, bad, HASH).unwrap_err(),
                DomainError::InvalidEvidencePath(bad.to_owned()),
                "{bad:?}"
            );
        }
    }

    #[test]
    fn hashes_must_be_lowercase_sha256_hex() {
        for bad in [
            "",
            "abc",
            &HASH.to_uppercase(),
            &format!("{HASH}0"),
            &HASH.replace('e', "g"),
        ] {
            assert_eq!(
                make(check(), EvidenceKind::Stdout, "a", bad).unwrap_err(),
                DomainError::InvalidSha256(bad.to_owned())
            );
        }
    }

    #[test]
    fn integrity_says_what_changed() {
        assert!(Integrity::Intact.is_intact());
        let changed = Integrity::Changed {
            actual_sha256: HASH.into(),
        };
        assert!(!changed.is_intact());
        assert!(changed.describe().contains("changed since capture"));
        assert!(
            Integrity::Missing {
                reason: "not found".into()
            }
            .describe()
            .contains("not found")
        );
    }
}
