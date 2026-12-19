-- When the server compacts a user's chats on its own: at `compact_percent`
-- of the model's window or `compact_cap` tokens, whichever is lower, or
-- never while `auto_compact` is off.
ALTER TABLE users
    ADD COLUMN auto_compact BOOLEAN NOT NULL DEFAULT TRUE,
    ADD COLUMN compact_percent SMALLINT NOT NULL DEFAULT 80,
    ADD COLUMN compact_cap INTEGER NOT NULL DEFAULT 250000;
