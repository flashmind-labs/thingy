-- The user asked for the skill in a chat, or installed it, rather than a
-- review learning it. Those are never retired.
ALTER TABLE skills ADD COLUMN by_user BOOLEAN NOT NULL DEFAULT FALSE;

-- When the skill was switched off for going unused; NULL when it is on, or
-- the user switched it off.
ALTER TABLE skills ADD COLUMN retired_at TIMESTAMPTZ;
