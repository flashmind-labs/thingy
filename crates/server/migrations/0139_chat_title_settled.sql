-- Whether the chat's title was written from the whole chat. Such a title
-- stays: later messages do not change it. A title from the first message
-- alone is replaced once, when the chat first goes quiet.
ALTER TABLE chats ADD COLUMN title_settled BOOLEAN NOT NULL DEFAULT FALSE;

-- A title written 10 minutes or more after the chat began came from the whole chat.
UPDATE chats SET title_settled = TRUE
WHERE kind = 'session' AND title IS NOT NULL AND titled_at >= created_at + interval '10 minutes';
