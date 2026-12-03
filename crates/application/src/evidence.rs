use std::collections::BTreeMap;

use uuid::Uuid;
use verity_domain::{
    ChangeSet, CheckKind, Evidence, EvidenceKind, EvidenceSource, Integrity, VerificationCheck,
    VerificationRun,
};
use verity_evidence::{EvidenceStore, Manifest, StoredFile};
use verity_storage::EvidenceRepository;

use crate::error::{ApplicationError, ApplicationResult};

/// A stored artifact with what re-hashing it found just now.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct VerifiedEvidence {
    pub evidence: Evidence,
    pub integrity: Integrity,
}

/// Evidence files and their records: written once when a check finishes,
/// a run ends or a change set is captured, and re-hashed on every read.
#[derive(Debug, Clone)]
pub struct EvidenceService {
    repo: EvidenceRepository,
    store: EvidenceStore,
}

impl EvidenceService {
    pub fn new(repo: EvidenceRepository, store: EvidenceStore) -> Self {
        Self { repo, store }
    }

    /// One artifact, re-hashed. `None` when there is no such record.
    pub async fn get(&self, id: Uuid) -> ApplicationResult<Option<VerifiedEvidence>> {
        match self.repo.get(id).await? {
            Some(e) => Ok(Some(self.verify(e).await?)),
            None => Ok(None),
        }
    }

    /// Everything a run produced, each re-hashed.
    pub async fn list_for_run(&self, run_id: Uuid) -> ApplicationResult<Vec<VerifiedEvidence>> {
        self.verify_all(self.repo.list_by_run(run_id).await?).await
    }

    /// The stored patch of a change set, re-hashed.
    pub async fn list_for_change_set(
        &self,
        change_set_id: Uuid,
    ) -> ApplicationResult<Vec<VerifiedEvidence>> {
        self.verify_all(self.repo.list_by_change_set(change_set_id).await?)
            .await
    }

    /// The bytes of a stored artifact, and whether they are still the ones
    /// captured. `None` for the bytes when the file cannot be read.
    pub async fn read(&self, e: &Evidence) -> ApplicationResult<(Option<Vec<u8>>, Integrity)> {
        let store = self.store.clone();
        let (path, hash) = (e.storage_path.clone(), e.sha256.clone());
        Ok(blocking(move || store.read(&path, &hash)).await??)
    }

    /// Store what a finished check produced: the full patch for the Git diff
    /// check (`full_patch`, not the bounded copy kept as its output), the
    /// file list for Changed files, and each non-empty output stream of a
    /// command. Returns the records written.
    pub(crate) async fn record_check(
        &self,
        run: &RunContext,
        check: &VerificationCheck,
        full_patch: Option<&str>,
    ) -> ApplicationResult<Vec<Evidence>> {
        let source = EvidenceSource::Check {
            run_id: run.run_id,
            check_id: check.id,
        };
        let output = check.output.clone().unwrap_or_default();
        let files: Vec<(EvidenceKind, &str, Vec<u8>)> = match check.kind {
            // An empty patch is evidence of "no differences", but only when
            // the checkout was actually read.
            CheckKind::GitDiff if full_patch.is_none() && output.stdout.is_empty() => vec![],
            CheckKind::GitDiff => {
                let patch = full_patch.unwrap_or(&output.stdout);
                vec![(EvidenceKind::GitDiff, "patch", patch.as_bytes().to_vec())]
            }
            CheckKind::ChangedFiles => vec![(
                EvidenceKind::ChangedFiles,
                "txt",
                output.stdout.into_bytes(),
            )],
            _ => [
                (EvidenceKind::Stdout, "stdout.log", output.stdout),
                (EvidenceKind::Stderr, "stderr.log", output.stderr),
            ]
            .into_iter()
            .filter(|(_, _, text)| !text.is_empty())
            .map(|(kind, suffix, text)| (kind, suffix, text.into_bytes()))
            .collect(),
        };

        let mut metadata = check_metadata(run, check);
        if check.kind == CheckKind::GitDiff && full_patch.is_none() {
            metadata.insert(
                "note".into(),
                "the full patch was unavailable; this is the check's retained output".into(),
            );
        }
        let mut written = Vec::new();
        for (kind, suffix, bytes) in files {
            let path = verity_evidence::check_file(
                run.task_id,
                run.run_id,
                check.position,
                &check.name,
                suffix,
            );
            let e = self
                .write(run.task_id, source, kind, path, bytes, metadata.clone())
                .await?;
            self.repo.insert(&e).await?;
            written.push(e);
        }
        Ok(written)
    }

    /// Write the run's `manifest.json`, listing every check and the hash of
    /// every artifact already stored for it.
    pub(crate) async fn record_manifest(
        &self,
        run: &VerificationRun,
        baseline_commit: Option<&str>,
    ) -> ApplicationResult<Evidence> {
        let artifacts = self.repo.list_by_run(run.id).await?;
        let json = Manifest::for_run(run, baseline_commit, &artifacts).to_json();
        let metadata = BTreeMap::from([
            ("runStatus".to_owned(), run.status.as_str().to_owned()),
            ("artifacts".to_owned(), artifacts.len().to_string()),
        ]);
        let e = self
            .write(
                run.task_id,
                EvidenceSource::Run { run_id: run.id },
                EvidenceKind::Manifest,
                verity_evidence::manifest_file(run.task_id, run.id),
                json,
                metadata,
            )
            .await?;
        self.repo.insert(&e).await?;
        Ok(e)
    }

    /// Write a change set's patch to disk. The record is returned unsaved:
    /// the change set row it points at must be inserted first
    /// ([`Self::save`]).
    pub(crate) async fn write_change_set_patch(
        &self,
        task_id: Uuid,
        change_set: &ChangeSet,
        patch: &str,
    ) -> ApplicationResult<Evidence> {
        let mut metadata = BTreeMap::from([
            ("sessionId".to_owned(), change_set.session_id.to_string()),
            ("snapshotTree".to_owned(), change_set.snapshot_tree.clone()),
            ("files".to_owned(), change_set.files.len().to_string()),
        ]);
        if let Some(base) = &change_set.base_commit {
            metadata.insert("baseCommit".into(), base.clone());
        }
        self.write(
            task_id,
            EvidenceSource::ChangeSet {
                change_set_id: change_set.id,
            },
            EvidenceKind::ChangeSetPatch,
            verity_evidence::change_set_patch(task_id, change_set.id),
            patch.as_bytes().to_vec(),
            metadata,
        )
        .await
    }

    pub(crate) async fn save(&self, e: &Evidence) -> ApplicationResult<()> {
        Ok(self.repo.insert(e).await?)
    }

    async fn write(
        &self,
        task_id: Uuid,
        source: EvidenceSource,
        kind: EvidenceKind,
        path: String,
        bytes: Vec<u8>,
        metadata: BTreeMap<String, String>,
    ) -> ApplicationResult<Evidence> {
        let store = self.store.clone();
        let StoredFile {
            storage_path,
            sha256,
            size_bytes,
        } = blocking(move || store.write(&path, &bytes)).await??;
        Ok(Evidence::capture(
            task_id,
            source,
            kind,
            storage_path,
            sha256,
            size_bytes,
            metadata,
        )?)
    }

    async fn verify(&self, evidence: Evidence) -> ApplicationResult<VerifiedEvidence> {
        let store = self.store.clone();
        let (path, hash) = (evidence.storage_path.clone(), evidence.sha256.clone());
        let integrity = blocking(move || store.verify(&path, &hash)).await??;
        Ok(VerifiedEvidence {
            evidence,
            integrity,
        })
    }

    async fn verify_all(&self, all: Vec<Evidence>) -> ApplicationResult<Vec<VerifiedEvidence>> {
        let mut out = Vec::with_capacity(all.len());
        for e in all {
            out.push(self.verify(e).await?);
        }
        Ok(out)
    }
}

/// What evidence records about the run a check belongs to.
#[derive(Debug, Clone)]
pub(crate) struct RunContext {
    pub task_id: Uuid,
    pub run_id: Uuid,
    pub checkout: String,
    pub baseline_commit: Option<String>,
}

fn check_metadata(run: &RunContext, check: &VerificationCheck) -> BTreeMap<String, String> {
    let mut m = BTreeMap::from([
        ("check".to_owned(), check.name.clone()),
        ("checkKind".to_owned(), check.kind.as_str().to_owned()),
        ("status".to_owned(), check.status.as_str().to_owned()),
        ("checkout".to_owned(), run.checkout.clone()),
    ]);
    if let Some(base) = &run.baseline_commit {
        m.insert("baselineCommit".into(), base.clone());
    }
    if let Some(code) = check.exit_code {
        m.insert("exitCode".into(), code.to_string());
    }
    if let Some(cmd) = &check.command {
        m.insert("program".into(), cmd.program.clone());
        // A JSON array, so a space inside one argument stays visible.
        let args = serde_json::to_string(&cmd.args).unwrap_or_default();
        m.insert("args".into(), args);
        m.insert("workingDir".into(), cmd.working_dir.display().to_string());
        m.insert("commandHash".into(), cmd.hash.clone());
    }
    if let Some(out) = &check.output {
        m.insert("stdoutBytes".into(), out.stdout_bytes.to_string());
        m.insert("stderrBytes".into(), out.stderr_bytes.to_string());
        if out.truncated {
            m.insert(
                "truncated".into(),
                "the middle of the output was dropped; the stream sizes above are the totals seen"
                    .into(),
            );
        }
    }
    m
}

async fn blocking<T: Send + 'static>(
    f: impl FnOnce() -> T + Send + 'static,
) -> ApplicationResult<T> {
    tokio::task::spawn_blocking(f)
        .await
        .map_err(|e| ApplicationError::Internal(format!("evidence task failed: {e}")))
}
