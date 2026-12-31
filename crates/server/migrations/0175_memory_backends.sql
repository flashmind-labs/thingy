-- Per-user runtime memory backend selection and Honcho connection settings.
-- The Honcho API key itself is stored sealed in user_integrations (provider = 'honcho').
CREATE TABLE user_memory_backends (
    user_id TEXT PRIMARY KEY REFERENCES users (id) ON UPDATE CASCADE ON DELETE CASCADE,
    backend TEXT NOT NULL DEFAULT 'native' CHECK (backend IN ('native', 'honcho')),
    honcho_base_url TEXT NOT NULL DEFAULT 'https://api.honcho.dev',
    honcho_workspace_prefix TEXT NOT NULL DEFAULT 'thingy',
    honcho_save_messages BOOLEAN NOT NULL DEFAULT TRUE,
    honcho_timeout_ms INTEGER NOT NULL DEFAULT 5000 CHECK (honcho_timeout_ms BETWEEN 250 AND 60000),
    honcho_max_cosine_distance DOUBLE PRECISION NOT NULL DEFAULT 0.65
        CHECK (honcho_max_cosine_distance > 0.0 AND honcho_max_cosine_distance <= 1.0),
    honcho_targets JSONB NOT NULL DEFAULT '[]'::jsonb,
    updated_at TIMESTAMPTZ NOT NULL DEFAULT NOW()
);
