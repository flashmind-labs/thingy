-- Who called each webhook and what came of it, deleted after 7 days.
CREATE TABLE webhook_calls (
    id BIGSERIAL PRIMARY KEY,
    webhook_id TEXT NOT NULL REFERENCES webhooks (id) ON DELETE CASCADE,
    at TIMESTAMPTZ NOT NULL DEFAULT NOW(),
    address TEXT,
    agent TEXT,
    event TEXT,
    outcome TEXT NOT NULL
);

CREATE INDEX webhook_calls_webhook ON webhook_calls (webhook_id, id DESC);
CREATE INDEX webhook_calls_at ON webhook_calls (at);
