-- `@` picks sent with a user message, so clients can highlight and open them.
ALTER TABLE messages
    ADD COLUMN IF NOT EXISTS mentions jsonb NOT NULL DEFAULT '[]'::jsonb;
