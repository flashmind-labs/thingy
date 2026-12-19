-- How a user's calls to a model pick among OpenRouter's providers, when they
-- saved their own (`ProviderRouting` as JSON). Without a row the server's
-- routing from its config applies.
CREATE TABLE provider_routing (
    user_id TEXT NOT NULL REFERENCES users (id) ON UPDATE CASCADE ON DELETE CASCADE,
    model TEXT NOT NULL,
    routing JSONB NOT NULL,
    updated_at TIMESTAMPTZ NOT NULL DEFAULT now(),
    PRIMARY KEY (user_id, model)
);
