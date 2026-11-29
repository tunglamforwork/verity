-- Phase 3.3: how a session was linked and how far its changes can be
-- attributed to the agent.

-- Sessions recorded before this migration were linked by hand in some
-- directory: the safe reading is manual, low confidence.
ALTER TABLE agent_sessions ADD COLUMN attribution TEXT NOT NULL DEFAULT 'low'
    CHECK (attribution IN ('high', 'low'));
ALTER TABLE agent_sessions ADD COLUMN origin TEXT NOT NULL DEFAULT 'manual'
    CHECK (origin IN ('detected', 'manual'));
-- The agent process Verity found, for detected sessions only.
ALTER TABLE agent_sessions ADD COLUMN pid INTEGER
    CHECK ((origin = 'detected') = (pid IS NOT NULL));

CREATE INDEX idx_agent_sessions_running ON agent_sessions (status) WHERE status = 'running';
