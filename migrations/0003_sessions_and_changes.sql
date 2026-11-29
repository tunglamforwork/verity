-- Phase 3: task baselines, agent sessions and captured change sets.

-- The repository state recorded when a task starts. Both stay NULL for drafts
-- and for tasks started before this migration; `baseline_dirty` is set
-- whenever a baseline was captured, even when `baseline_commit` is NULL
-- (a repository with no commits).
ALTER TABLE tasks ADD COLUMN baseline_commit TEXT;
ALTER TABLE tasks ADD COLUMN baseline_dirty INTEGER CHECK (baseline_dirty IN (0, 1));

CREATE TABLE agent_sessions (
    id                TEXT NOT NULL PRIMARY KEY,
    task_id           TEXT NOT NULL REFERENCES tasks (id) ON DELETE CASCADE,
    agent_type        TEXT NOT NULL CHECK (agent_type IN ('claude_code', 'open_code', 'other')),
    working_directory TEXT NOT NULL,
    -- The agent's own session identifier, when it exposes one.
    external_id       TEXT,
    status            TEXT NOT NULL
        CHECK (status IN ('running', 'completed', 'failed', 'interrupted')),
    started_at        TEXT NOT NULL,
    ended_at          TEXT
) STRICT;

CREATE INDEX idx_agent_sessions_task_started ON agent_sessions (task_id, started_at DESC);

CREATE TABLE change_sets (
    id            TEXT NOT NULL PRIMARY KEY,
    session_id    TEXT NOT NULL REFERENCES agent_sessions (id) ON DELETE CASCADE,
    -- NULL when the baseline was an empty repository.
    base_commit   TEXT,
    -- Git tree recording the whole work tree at capture time.
    snapshot_tree TEXT NOT NULL,
    captured_at   TEXT NOT NULL
) STRICT;

CREATE INDEX idx_change_sets_session_captured ON change_sets (session_id, captured_at DESC);

CREATE TABLE changed_files (
    change_set_id TEXT NOT NULL REFERENCES change_sets (id) ON DELETE CASCADE,
    -- Relative to the repository root, `/`-separated, as Git reports it.
    -- Git paths are case-sensitive even on Windows, so no NOCASE here.
    path          TEXT NOT NULL,
    old_path      TEXT,
    kind          TEXT NOT NULL
        CHECK (kind IN ('added', 'modified', 'deleted', 'renamed', 'copied', 'type_changed')),
    -- NULL for binary files.
    additions     INTEGER CHECK (additions >= 0),
    deletions     INTEGER CHECK (deletions >= 0),
    PRIMARY KEY (change_set_id, path)
) STRICT;
