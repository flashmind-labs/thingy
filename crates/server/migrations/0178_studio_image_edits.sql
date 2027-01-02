CREATE TABLE studio_image_edits (
    id UUID PRIMARY KEY,
    user_id TEXT NOT NULL REFERENCES users(id) ON DELETE CASCADE,
    chat_id UUID NOT NULL,
    file_id TEXT NOT NULL REFERENCES files(id) ON DELETE CASCADE,
    tool_arguments JSONB NOT NULL,
    tool_output JSONB NOT NULL,
    created_at TIMESTAMPTZ NOT NULL DEFAULT now()
);

CREATE INDEX idx_studio_image_edits_user_chat
    ON studio_image_edits (user_id, chat_id, created_at);
