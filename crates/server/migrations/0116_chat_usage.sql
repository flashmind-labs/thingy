-- Tokens and cost of the model calls each chat's work made: one row per turn
-- (its run id) and one for the chat's background work (run_id ''), such as
-- compacting it and writing its title. They go with the chat.
CREATE TABLE chat_usage (
    user_id TEXT NOT NULL REFERENCES users (id) ON UPDATE CASCADE ON DELETE CASCADE,
    chat_id UUID NOT NULL REFERENCES chats (id) ON DELETE CASCADE,
    run_id TEXT NOT NULL,
    calls BIGINT NOT NULL DEFAULT 0,
    prompt_tokens BIGINT NOT NULL DEFAULT 0,
    cached_tokens BIGINT NOT NULL DEFAULT 0,
    cache_write_tokens BIGINT NOT NULL DEFAULT 0,
    completion_tokens BIGINT NOT NULL DEFAULT 0,
    -- NULL while the provider reports none.
    reasoning_tokens BIGINT,
    -- USD, as billed or from list prices; unpriced calls add nothing.
    cost DOUBLE PRECISION NOT NULL DEFAULT 0,
    created_at TIMESTAMPTZ NOT NULL DEFAULT now(),
    PRIMARY KEY (user_id, chat_id, run_id)
);
CREATE INDEX chat_usage_chat ON chat_usage (chat_id, created_at);
