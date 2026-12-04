-- Phase 5.2: which checks support each acceptance criterion, and the
-- reviewer's decisions on criteria for a run.

-- The profile command a check was planned from. NULL for the built-in Git
-- checks and for checks recorded before this column existed. Not a foreign
-- key: a run's history outlives edits to the profile.
ALTER TABLE verification_checks ADD COLUMN command_id TEXT;

-- The checks the user says support a criterion: a profile command of the
-- task's project, or one of the built-in Git checks. Only these can make an
-- automated criterion pass; a green run with no mapping proves nothing about
-- a criterion.
CREATE TABLE criterion_checks (
    criterion_id TEXT NOT NULL REFERENCES acceptance_criteria (id) ON DELETE CASCADE,
    -- Removing the command removes the mapping.
    command_id   TEXT REFERENCES profile_commands (id) ON DELETE CASCADE,
    builtin      TEXT CHECK (builtin IN ('git_diff', 'changed_files')),
    -- Display order within the criterion.
    position     INTEGER NOT NULL,
    CHECK ((command_id IS NULL) <> (builtin IS NULL)),
    UNIQUE (criterion_id, command_id),
    UNIQUE (criterion_id, builtin)
) STRICT;

CREATE INDEX idx_criterion_checks_command ON criterion_checks (command_id)
    WHERE command_id IS NOT NULL;

-- A person's decision on one criterion for one finished run. Append-only:
-- the latest row per (run, criterion) counts, earlier ones stay as history.
-- The criterion's text and method are copied so a review of a criterion
-- that was edited afterwards no longer counts.
CREATE TABLE criterion_reviews (
    id                    TEXT NOT NULL PRIMARY KEY,
    run_id                TEXT NOT NULL REFERENCES verification_runs (id) ON DELETE CASCADE,
    criterion_id          TEXT NOT NULL REFERENCES acceptance_criteria (id) ON DELETE CASCADE,
    outcome               TEXT NOT NULL CHECK (outcome IN ('passed', 'failed')),
    note                  TEXT NOT NULL CHECK (length(trim(note)) > 0),
    criterion_description TEXT NOT NULL,
    verification_method   TEXT NOT NULL
        CHECK (verification_method IN ('automated', 'manual', 'evidence_required')),
    reviewed_at           TEXT NOT NULL
) STRICT;

CREATE INDEX idx_criterion_reviews_run ON criterion_reviews (run_id, criterion_id, reviewed_at);
