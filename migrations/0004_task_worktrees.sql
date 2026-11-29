-- Phase 3.1: the Git worktree Verity created for a task.

-- At most one per task. The row is deleted when the worktree is removed.
CREATE TABLE task_worktrees (
    task_id    TEXT NOT NULL PRIMARY KEY REFERENCES tasks (id) ON DELETE CASCADE,
    -- Absolute path. Windows paths compare case-insensitively.
    path       TEXT NOT NULL UNIQUE COLLATE NOCASE,
    branch     TEXT NOT NULL,
    created_at TEXT NOT NULL
) STRICT;
