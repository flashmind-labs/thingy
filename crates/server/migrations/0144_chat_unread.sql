-- `unread`: a reply its member has not seen. `kept_at`: when they last read, restored or
-- unpinned it, so it does not count as idle from before then.
ALTER TABLE chat_members ADD COLUMN IF NOT EXISTS unread BOOLEAN NOT NULL DEFAULT FALSE;
ALTER TABLE chat_members ADD COLUMN IF NOT EXISTS kept_at TIMESTAMPTZ;
