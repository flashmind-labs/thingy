-- Secrets the user saves for the assistant's commands. The value is sealed
-- like a credential's, for its user, name and id, and never leaves the
-- server; commands get a placeholder the secrets proxy swaps on the hosts
-- in `hosts`.
CREATE TABLE secrets (
    id TEXT PRIMARY KEY,
    user_id TEXT NOT NULL REFERENCES users (id) ON UPDATE CASCADE ON DELETE CASCADE,
    -- Also its environment variable, such as GITHUB_TOKEN.
    name TEXT NOT NULL,
    -- Host names such as api.github.com or *.github.com.
    hosts TEXT[] NOT NULL,
    secret BYTEA NOT NULL,
    created_at TIMESTAMPTZ NOT NULL DEFAULT now(),
    updated_at TIMESTAMPTZ NOT NULL DEFAULT now(),
    UNIQUE (user_id, name)
);
