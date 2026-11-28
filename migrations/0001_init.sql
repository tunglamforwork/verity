-- Phase 1: project registration.
-- Remaining tables from the architecture doc (tasks, criteria, sessions, ...)
-- are added by the phase that introduces them.

CREATE TABLE projects (
    id             TEXT NOT NULL PRIMARY KEY,
    name           TEXT NOT NULL,
    -- Windows paths are case-insensitive, so the uniqueness check must be too.
    root_path      TEXT NOT NULL COLLATE NOCASE UNIQUE,
    default_branch TEXT,
    created_at     TEXT NOT NULL
) STRICT;

CREATE INDEX idx_projects_created_at ON projects (created_at DESC);
