-- Which agent made each model call, and the prompt tokens it read from the
-- provider's cache. Calls from before this have no agent.
ALTER TABLE model_calls ADD COLUMN agent TEXT;
ALTER TABLE model_calls ADD COLUMN cached_tokens BIGINT NOT NULL DEFAULT 0;

-- What background agents changed, for Settings > Usage; kept for 7 days.
-- `chat_id` has no foreign key, so a deleted chat still reads as one that was.
CREATE TABLE agent_log (
    id BIGSERIAL PRIMARY KEY,
    user_id TEXT NOT NULL REFERENCES users (id) ON UPDATE CASCADE ON DELETE CASCADE,
    agent TEXT NOT NULL,
    action TEXT NOT NULL,
    chat_id UUID,
    detail TEXT,
    created_at TIMESTAMPTZ NOT NULL DEFAULT now()
);
CREATE INDEX agent_log_user ON agent_log (user_id, id DESC);
