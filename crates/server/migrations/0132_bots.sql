-- User-defined custom bots with their own persona, goal, and scoped tools.
CREATE TABLE bots (
    id TEXT PRIMARY KEY,
    user_id TEXT NOT NULL REFERENCES users (id) ON UPDATE CASCADE ON DELETE CASCADE,
    name TEXT NOT NULL,
    description TEXT NOT NULL DEFAULT '',
    instructions TEXT NOT NULL DEFAULT '',
    avatar_color TEXT NOT NULL DEFAULT 'sky',
    model TEXT,
    apps TEXT[] NOT NULL DEFAULT '{}',
    mcp_servers TEXT[] NOT NULL DEFAULT '{}',
    builtin_tools TEXT[] NOT NULL DEFAULT '{}',
    enabled BOOLEAN NOT NULL DEFAULT TRUE,
    created_at TIMESTAMPTZ NOT NULL DEFAULT now(),
    updated_at TIMESTAMPTZ NOT NULL DEFAULT now()
);

CREATE INDEX bots_user_idx ON bots (user_id, name);

ALTER TABLE chats ADD COLUMN IF NOT EXISTS bot_id TEXT REFERENCES bots(id) ON DELETE SET NULL;
CREATE INDEX IF NOT EXISTS chats_bot_idx ON chats (bot_id) WHERE bot_id IS NOT NULL;

ALTER TABLE crons ADD COLUMN IF NOT EXISTS bot_id TEXT REFERENCES bots(id) ON DELETE SET NULL;
CREATE INDEX IF NOT EXISTS crons_bot_idx ON crons (user_id, bot_id) WHERE bot_id IS NOT NULL;

ALTER TABLE webhooks ADD COLUMN IF NOT EXISTS bot_id TEXT REFERENCES bots(id) ON DELETE SET NULL;
CREATE INDEX IF NOT EXISTS webhooks_bot_idx ON webhooks (user_id, bot_id) WHERE bot_id IS NOT NULL;
