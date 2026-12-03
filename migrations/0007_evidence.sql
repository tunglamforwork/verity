-- Phase 5: evidence. Each row is one file under the evidence folder
-- (`%LOCALAPPDATA%/Verity/evidence`), with the SHA-256 it had when written.
-- The hash detects later changes to the file; it does not prove that what
-- produced it was trustworthy.

CREATE TABLE evidence (
    id            TEXT NOT NULL PRIMARY KEY,
    task_id       TEXT NOT NULL REFERENCES tasks (id) ON DELETE RESTRICT,
    -- Exactly one source: a run (its manifest), a check of that run, or a
    -- change set.
    run_id        TEXT REFERENCES verification_runs (id) ON DELETE CASCADE,
    check_id      TEXT REFERENCES verification_checks (id) ON DELETE CASCADE,
    change_set_id TEXT REFERENCES change_sets (id) ON DELETE CASCADE,
    kind          TEXT NOT NULL CHECK (kind IN
        ('stdout', 'stderr', 'git_diff', 'changed_files', 'manifest', 'change_set_patch')),
    -- Relative to the evidence folder, `/`-separated.
    storage_path  TEXT NOT NULL UNIQUE,
    sha256        TEXT NOT NULL CHECK (length(sha256) = 64),
    size_bytes    INTEGER NOT NULL CHECK (size_bytes >= 0),
    -- JSON object of strings: facts about the source at capture time.
    metadata      TEXT NOT NULL DEFAULT '{}',
    captured_at   TEXT NOT NULL,
    CHECK ((run_id IS NULL) <> (change_set_id IS NULL)),
    CHECK (check_id IS NULL OR run_id IS NOT NULL)
) STRICT;

CREATE INDEX idx_evidence_task ON evidence (task_id);
CREATE INDEX idx_evidence_run ON evidence (run_id) WHERE run_id IS NOT NULL;
CREATE INDEX idx_evidence_check ON evidence (check_id) WHERE check_id IS NOT NULL;
CREATE INDEX idx_evidence_change_set ON evidence (change_set_id) WHERE change_set_id IS NOT NULL;
