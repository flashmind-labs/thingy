-- People the server's admin invited. The admin is the account that owns the
-- instance and has no row here; accounts with neither cannot sign in.
CREATE TABLE server_members (
    user_id TEXT PRIMARY KEY REFERENCES users (id) ON UPDATE CASCADE ON DELETE CASCADE,
    -- What the admin called them in the invitation.
    name TEXT NOT NULL,
    joined_at TIMESTAMPTZ NOT NULL DEFAULT now(),
    -- Set once the admin removed them. Their data stays until it is deleted.
    removed_at TIMESTAMPTZ
);

-- Invitations nobody used yet. Only the hash of a code is kept.
CREATE TABLE member_invites (
    id UUID PRIMARY KEY DEFAULT gen_random_uuid(),
    code_hash BYTEA NOT NULL UNIQUE,
    name TEXT NOT NULL,
    created_at TIMESTAMPTZ NOT NULL DEFAULT now(),
    expires_at TIMESTAMPTZ NOT NULL
);

-- What the admin lets members use with the server's keys. No row, not shared.
CREATE TABLE shared_uses (
    use TEXT PRIMARY KEY,
    shared_at TIMESTAMPTZ NOT NULL DEFAULT now()
);

-- A member's own values of the settings the admin's are in `server_settings`,
-- such as model picks and the sealed ChatGPT sign-in.
CREATE TABLE member_settings (
    user_id TEXT NOT NULL REFERENCES users (id) ON UPDATE CASCADE ON DELETE CASCADE,
    key TEXT NOT NULL,
    value JSONB NOT NULL,
    updated_at TIMESTAMPTZ NOT NULL DEFAULT now(),
    PRIMARY KEY (user_id, key)
);
