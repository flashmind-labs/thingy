-- When a chat run was cut off by a server restart with its turn saved, so
-- the next start picks it up once. Cleared when it is picked up.
ALTER TABLE runs ADD COLUMN resume_after TIMESTAMPTZ;
