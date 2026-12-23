-- Failed tries at a chat title, so the next one waits longer, also across restarts.
ALTER TABLE chats
    ADD COLUMN title_tries INTEGER NOT NULL DEFAULT 0,
    ADD COLUMN title_tried_at TIMESTAMPTZ;

-- `label_tries` counts failed namings. A schedule of `event:<topic>` starts the routine on an
-- app event instead of at a time. `source_check` is the read a scheduled routine makes first
-- (`tool`, `arguments`); `source_seen` is the hash of what it read when a run last started, at
-- `source_run_at`. The run is skipped while the hash stays the same.
ALTER TABLE crons
    ADD COLUMN label_tries INTEGER NOT NULL DEFAULT 0,
    ADD COLUMN event_topic TEXT GENERATED ALWAYS AS (
        CASE WHEN schedule LIKE 'event:%' THEN split_part(schedule, ':', 2) END
    ) STORED,
    ADD COLUMN source_check JSONB,
    ADD COLUMN source_seen TEXT,
    ADD COLUMN source_run_at TIMESTAMPTZ;
CREATE INDEX crons_event ON crons (user_id, event_topic) WHERE event_topic IS NOT NULL;

-- When the profile curator last failed; it waits for a memory to change after that.
-- `relation_changes` counts edits to memory relations since the last curation.
ALTER TABLE profile_curation
    ADD COLUMN failed_at TIMESTAMPTZ,
    ADD COLUMN relation_changes INTEGER NOT NULL DEFAULT 0;

-- Each agent wake, triage run and starters refresh of the last hour, for their limits.
CREATE TABLE event_agent_runs (
    id BIGSERIAL PRIMARY KEY,
    user_id TEXT NOT NULL REFERENCES users (id) ON UPDATE CASCADE ON DELETE CASCADE,
    kind TEXT NOT NULL,
    started_at TIMESTAMPTZ NOT NULL DEFAULT now()
);
CREATE INDEX event_agent_runs_user ON event_agent_runs (user_id, kind, started_at);
