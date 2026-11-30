-- Phase 4: verification profiles, their approved commands, and the runs
-- and checks executed from them.

-- A project's named set of check commands.
CREATE TABLE verification_profiles (
    id         TEXT NOT NULL PRIMARY KEY,
    project_id TEXT NOT NULL REFERENCES projects (id) ON DELETE RESTRICT,
    name       TEXT NOT NULL COLLATE NOCASE,
    created_at TEXT NOT NULL,
    updated_at TEXT NOT NULL,
    UNIQUE (project_id, name)
) STRICT;

-- One command of a profile. It may run only while `approved_hash` equals
-- the hash of its program, arguments and working directory (computed in
-- the domain); a change to any of those needs a new approval.
CREATE TABLE profile_commands (
    id            TEXT NOT NULL PRIMARY KEY,
    profile_id    TEXT NOT NULL REFERENCES verification_profiles (id) ON DELETE CASCADE,
    -- Display order within the profile.
    position      INTEGER NOT NULL,
    name          TEXT NOT NULL,
    kind          TEXT NOT NULL CHECK (kind IN ('typecheck', 'lint', 'test', 'build', 'custom')),
    program       TEXT NOT NULL,
    -- JSON array of strings, passed to the process as an argument array.
    args          TEXT NOT NULL,
    -- Relative to the checkout; NULL is its top level.
    working_dir   TEXT,
    timeout_secs  INTEGER NOT NULL CHECK (timeout_secs > 0),
    approved_hash TEXT,
    approved_at   TEXT,
    CHECK ((approved_hash IS NULL) = (approved_at IS NULL)),
    UNIQUE (profile_id, position)
) STRICT;

-- One independent attempt to verify a task.
CREATE TABLE verification_runs (
    id                TEXT NOT NULL PRIMARY KEY,
    task_id           TEXT NOT NULL REFERENCES tasks (id) ON DELETE RESTRICT,
    -- The profile may be deleted later; its name at run time is kept.
    profile_id        TEXT REFERENCES verification_profiles (id) ON DELETE SET NULL,
    profile_name      TEXT NOT NULL,
    isolation_mode    TEXT NOT NULL CHECK (isolation_mode IN ('worktree', 'current_directory')),
    -- Absolute top level of the checkout the checks ran in.
    working_directory TEXT NOT NULL,
    status            TEXT NOT NULL
        CHECK (status IN ('queued', 'running', 'completed', 'failed', 'cancelled')),
    -- Why a run failed (it could not run its checks), or was cancelled.
    error             TEXT,
    created_at        TEXT NOT NULL,
    started_at        TEXT,
    finished_at       TEXT
) STRICT;

CREATE INDEX idx_verification_runs_task ON verification_runs (task_id, created_at DESC);
CREATE INDEX idx_verification_runs_active ON verification_runs (status)
    WHERE status IN ('queued', 'running');

-- One step of a run: a built-in Git check, or a snapshot of the exact
-- command that ran (so history stays true after the profile changes).
CREATE TABLE verification_checks (
    id               TEXT NOT NULL PRIMARY KEY,
    run_id           TEXT NOT NULL REFERENCES verification_runs (id) ON DELETE CASCADE,
    position         INTEGER NOT NULL,
    name             TEXT NOT NULL,
    kind             TEXT NOT NULL CHECK (kind IN
        ('git_diff', 'changed_files', 'typecheck', 'lint', 'test', 'build', 'custom')),
    -- NULL for built-in checks; otherwise all four are set.
    program          TEXT,
    args             TEXT,
    working_dir      TEXT,
    timeout_secs     INTEGER,
    command_hash     TEXT,
    status           TEXT NOT NULL CHECK (status IN
        ('queued', 'running', 'passed', 'failed', 'skipped', 'timed_out', 'cancelled')),
    exit_code        INTEGER,
    message          TEXT,
    -- Retained output (bounded; see output_truncated) and total bytes seen.
    stdout           TEXT NOT NULL DEFAULT '',
    stderr           TEXT NOT NULL DEFAULT '',
    stdout_bytes     INTEGER NOT NULL DEFAULT 0,
    stderr_bytes     INTEGER NOT NULL DEFAULT 0,
    output_truncated INTEGER NOT NULL DEFAULT 0 CHECK (output_truncated IN (0, 1)),
    started_at       TEXT,
    finished_at      TEXT,
    CHECK ((program IS NULL) = (args IS NULL)
       AND (program IS NULL) = (working_dir IS NULL)
       AND (program IS NULL) = (timeout_secs IS NULL)
       AND (program IS NULL) = (command_hash IS NULL)),
    UNIQUE (run_id, position)
) STRICT;
