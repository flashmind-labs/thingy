-- The embedding model a user picked for their memories. NULL means the server default.
ALTER TABLE users ADD COLUMN embedding_model TEXT;

-- Which model each user's memories are in. Recall reads `model`'s vectors only.
-- While `target` is set the memories are moving to it; `error` stops the move
-- until the user retries. A `target` equal to `model` re-embeds in place,
-- `refreshed` being the last memory id done.
CREATE TABLE memory_spaces (
    user_id    TEXT PRIMARY KEY,
    model      TEXT NOT NULL,
    target     TEXT,
    refreshed  TEXT,
    error      TEXT,
    updated_at TIMESTAMPTZ NOT NULL DEFAULT now()
);
