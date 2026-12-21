-- Per-user app integration keys (e.g. Composio Platform API key), sealed with CredentialKey.
CREATE TABLE user_integrations (
    user_id TEXT NOT NULL REFERENCES users (id) ON UPDATE CASCADE ON DELETE CASCADE,
    provider TEXT NOT NULL,
    secret BYTEA NOT NULL,
    last4 TEXT NOT NULL,
    updated_at TIMESTAMPTZ NOT NULL DEFAULT NOW(),
    PRIMARY KEY (user_id, provider)
);
