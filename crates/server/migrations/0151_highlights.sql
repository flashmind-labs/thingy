-- Words a user marked in a chat. `message_id` is a message of the marked turn, so deleting the
-- turn removes its highlights.
CREATE TABLE highlights (
    id UUID PRIMARY KEY,
    user_id TEXT NOT NULL REFERENCES users (id) ON UPDATE CASCADE ON DELETE CASCADE,
    message_id BIGINT NOT NULL REFERENCES messages (id) ON DELETE CASCADE,
    start BIGINT NOT NULL,
    body TEXT NOT NULL,
    markdown TEXT NOT NULL,
    created_at TIMESTAMPTZ NOT NULL DEFAULT now()
);
CREATE INDEX highlights_user ON highlights (user_id, created_at);
CREATE INDEX highlights_message ON highlights (message_id);
