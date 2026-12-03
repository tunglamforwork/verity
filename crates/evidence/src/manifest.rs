//! `manifest.json`: a run's checks, the commands they ran, and the hash of
//! every artifact it produced, in one file next to them.

use chrono::{DateTime, Utc};
use serde::Serialize;
use uuid::Uuid;
use verity_domain::{Evidence, VerificationRun};

/// Stated in every manifest, so the file is not read as more than it is.
pub const MANIFEST_NOTE: &str = "Hashes detect later changes to these files. They do not prove that \
     the commands, the repository or the machine they ran on were trustworthy.";

const FORMAT_VERSION: u32 = 1;

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Manifest {
    pub format_version: u32,
    pub note: &'static str,
    pub task_id: Uuid,
    pub run_id: Uuid,
    pub profile_name: String,
    pub isolation_mode: &'static str,
    pub working_directory: String,
    /// The commit the checkout's changes were measured against.
    pub baseline_commit: Option<String>,
    pub status: &'static str,
    pub error: Option<String>,
    pub created_at: DateTime<Utc>,
    pub started_at: Option<DateTime<Utc>>,
    pub finished_at: Option<DateTime<Utc>>,
    pub checks: Vec<ManifestCheck>,
    pub artifacts: Vec<ManifestArtifact>,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ManifestCheck {
    pub id: Uuid,
    pub position: u32,
    pub name: String,
    pub kind: &'static str,
    pub status: &'static str,
    pub exit_code: Option<i32>,
    pub message: Option<String>,
    pub command: Option<ManifestCommand>,
    pub stdout_bytes: Option<u64>,
    pub stderr_bytes: Option<u64>,
    /// Bytes were dropped from the middle of the retained output.
    pub output_truncated: Option<bool>,
    pub started_at: Option<DateTime<Utc>>,
    pub finished_at: Option<DateTime<Utc>>,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ManifestCommand {
    pub program: String,
    pub args: Vec<String>,
    pub working_dir: String,
    pub timeout_secs: u32,
    /// The approved command hash it ran under.
    pub approved_hash: String,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ManifestArtifact {
    /// Relative to the run's folder.
    pub file: String,
    pub kind: &'static str,
    pub check_id: Option<Uuid>,
    pub sha256: String,
    pub size_bytes: u64,
    pub captured_at: DateTime<Utc>,
}

impl Manifest {
    /// Describe `run` and the artifacts already stored for it.
    pub fn for_run(
        run: &VerificationRun,
        baseline_commit: Option<&str>,
        artifacts: &[Evidence],
    ) -> Self {
        let checks = run
            .checks
            .iter()
            .map(|c| ManifestCheck {
                id: c.id,
                position: c.position,
                name: c.name.clone(),
                kind: c.kind.as_str(),
                status: c.status.as_str(),
                exit_code: c.exit_code,
                message: c.message.clone(),
                command: c.command.as_ref().map(|cmd| ManifestCommand {
                    program: cmd.program.clone(),
                    args: cmd.args.clone(),
                    working_dir: cmd.working_dir.display().to_string(),
                    timeout_secs: cmd.timeout_secs,
                    approved_hash: cmd.hash.clone(),
                }),
                stdout_bytes: c.output.as_ref().map(|o| o.stdout_bytes),
                stderr_bytes: c.output.as_ref().map(|o| o.stderr_bytes),
                output_truncated: c.output.as_ref().map(|o| o.truncated),
                started_at: c.started_at,
                finished_at: c.finished_at,
            })
            .collect();
        let artifacts = artifacts
            .iter()
            .filter(|e| e.source.run_id() == Some(run.id))
            .map(|e| ManifestArtifact {
                file: e
                    .storage_path
                    .rsplit_once('/')
                    .map_or(e.storage_path.as_str(), |(_, name)| name)
                    .to_owned(),
                kind: e.kind.as_str(),
                check_id: e.source.check_id(),
                sha256: e.sha256.clone(),
                size_bytes: e.size_bytes,
                captured_at: e.captured_at,
            })
            .collect();
        Self {
            format_version: FORMAT_VERSION,
            note: MANIFEST_NOTE,
            task_id: run.task_id,
            run_id: run.id,
            profile_name: run.profile_name.clone(),
            isolation_mode: run.isolation_mode.as_str(),
            working_directory: run.working_directory.display().to_string(),
            baseline_commit: baseline_commit.map(str::to_owned),
            status: run.status.as_str(),
            error: run.error.clone(),
            created_at: run.created_at,
            started_at: run.started_at,
            finished_at: run.finished_at,
            checks,
            artifacts,
        }
    }

    /// Pretty-printed JSON, as written to disk.
    pub fn to_json(&self) -> Vec<u8> {
        // Plain data with string keys: serialization cannot fail.
        serde_json::to_vec_pretty(self).expect("manifest serializes")
    }
}
