-- A webhook can post each call to a chat without a model. `post` is NULL when Thingy reads it.
ALTER TABLE webhooks
    ADD COLUMN post TEXT CHECK (post IN ('new_chat', 'same_chat')),
    -- No foreign key: a deleted chat is replaced at the next call.
    ADD COLUMN chat_id UUID;

-- Set on a posted message: whether its call was signed. Apps draw a signed one as a reply.
ALTER TABLE messages ADD COLUMN post_signed BOOLEAN;

-- Deliveries already posted, so a sender's retry posts nothing twice.
CREATE TABLE webhook_posts (
    webhook_id TEXT NOT NULL REFERENCES webhooks (id) ON DELETE CASCADE,
    delivery_id TEXT NOT NULL,
    at TIMESTAMPTZ NOT NULL DEFAULT now(),
    PRIMARY KEY (webhook_id, delivery_id)
);
CREATE INDEX webhook_posts_at ON webhook_posts (at);
