-- The routine a chat is titled after: the one its runs belong to, or the
-- last one the assistant set up or changed in it. The chat keeps the
-- routine's label as its title, follows a rename, and is not retitled from
-- what was said. A title the user typed still wins.
ALTER TABLE chats ADD COLUMN title_routine TEXT;

CREATE INDEX chats_title_routine ON chats (title_routine) WHERE title_routine IS NOT NULL;

-- Routines the assistant set up had no name, and the apps showed them as
-- "Reminder". They are named from the start of their task, as new ones are.
UPDATE crons SET label = btrim(left(btrim(split_part(btrim(prompt), E'\n', 1)), 40))
WHERE label = '' AND btrim(prompt) <> '';
