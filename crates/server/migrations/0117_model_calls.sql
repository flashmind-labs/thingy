-- Every model call: which model and which upstream provider served it, for
-- finding the provider behind a bad reply. `chat_id` and `run_id` are set
-- when the call worked for a chat (run_id '' for its background work).
CREATE TABLE model_calls (
    id BIGSERIAL PRIMARY KEY,
    user_id TEXT NOT NULL REFERENCES users (id) ON UPDATE CASCADE ON DELETE CASCADE,
    chat_id UUID REFERENCES chats (id) ON DELETE CASCADE,
    run_id TEXT,
    model TEXT NOT NULL,
    -- The model id the provider answered as, when it said.
    response_model TEXT,
    -- NULL when the router did not say.
    provider TEXT,
    prompt_tokens BIGINT NOT NULL DEFAULT 0,
    completion_tokens BIGINT NOT NULL DEFAULT 0,
    cost DOUBLE PRECISION NOT NULL DEFAULT 0,
    created_at TIMESTAMPTZ NOT NULL DEFAULT now()
);
CREATE INDEX model_calls_chat ON model_calls (chat_id, created_at);
CREATE INDEX model_calls_user ON model_calls (user_id, created_at);
