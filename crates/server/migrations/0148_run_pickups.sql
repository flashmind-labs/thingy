-- How many times in a row a chat turn cut off by a restart was picked up
-- before this run; NULL for runs that are never picked up, such as routines.
ALTER TABLE runs ADD COLUMN pickups INTEGER;
-- Marks used to expire after 30 minutes and now do not: the expired go.
UPDATE runs SET resume_after = NULL WHERE resume_after < now() - interval '30 minutes';
