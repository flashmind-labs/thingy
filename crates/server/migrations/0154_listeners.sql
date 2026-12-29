-- Connections the server keeps open to outside event streams (see
-- `crate::routines::listeners`). `source` names the secrets it signs in with
-- and never holds a value; tokens it signs in for stay in memory.
CREATE TABLE listeners (
    id UUID PRIMARY KEY,
    user_id TEXT NOT NULL REFERENCES users (id) ON UPDATE CASCADE ON DELETE CASCADE,
    name TEXT NOT NULL,
    source JSONB NOT NULL,
    rules JSONB NOT NULL,
    -- The event routine its events start; it stays closed while that one is off or gone.
    routine_id TEXT NOT NULL,
    enabled BOOLEAN NOT NULL DEFAULT FALSE,
    -- Hashes of the values last seen, to tell a change across restarts.
    seen JSONB NOT NULL DEFAULT '{}',
    last_event_at TIMESTAMPTZ,
    -- How often it may start its routine in an hour, and when it did in the last one.
    wakes_per_hour INTEGER NOT NULL DEFAULT 6,
    wakes TIMESTAMPTZ[] NOT NULL DEFAULT '{}',
    created_at TIMESTAMPTZ NOT NULL DEFAULT now(),
    -- When its settings last changed, not when it last heard something.
    updated_at TIMESTAMPTZ NOT NULL DEFAULT now()
);

CREATE INDEX listeners_user ON listeners (user_id, created_at);
