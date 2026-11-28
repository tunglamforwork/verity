-- Phase 2: tasks and acceptance criteria.

CREATE TABLE tasks (
    id           TEXT NOT NULL PRIMARY KEY,
    -- A project with tasks cannot be deleted out from under them.
    project_id   TEXT NOT NULL REFERENCES projects (id) ON DELETE RESTRICT,
    title        TEXT NOT NULL,
    description  TEXT NOT NULL,
    status       TEXT NOT NULL CHECK (status IN ('draft', 'active', 'completed', 'archived')),
    created_at   TEXT NOT NULL,
    updated_at   TEXT NOT NULL,
    started_at   TEXT,
    completed_at TEXT
) STRICT;

CREATE INDEX idx_tasks_project_updated ON tasks (project_id, updated_at DESC);

CREATE TABLE acceptance_criteria (
    id                  TEXT NOT NULL PRIMARY KEY,
    task_id             TEXT NOT NULL REFERENCES tasks (id) ON DELETE CASCADE,
    -- Display order within the task.
    position            INTEGER NOT NULL,
    description         TEXT NOT NULL,
    verification_method TEXT NOT NULL
        CHECK (verification_method IN ('automated', 'manual', 'evidence_required')),
    status              TEXT NOT NULL
        CHECK (status IN ('passed', 'failed', 'unverified', 'inconclusive'))
) STRICT;

CREATE INDEX idx_criteria_task_position ON acceptance_criteria (task_id, position);
