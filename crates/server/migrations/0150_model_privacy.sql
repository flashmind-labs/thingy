-- What a user asks of every OpenRouter provider (`ModelPrivacy`). Without a
-- row the server's routing from its config applies.
CREATE TABLE model_privacy (
    user_id TEXT PRIMARY KEY REFERENCES users (id) ON UPDATE CASCADE ON DELETE CASCADE,
    zdr BOOLEAN NOT NULL,
    deny_data_collection BOOLEAN NOT NULL,
    updated_at TIMESTAMPTZ NOT NULL DEFAULT now()
);
