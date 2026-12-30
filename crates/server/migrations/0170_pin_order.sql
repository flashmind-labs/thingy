-- Pinned chats keep a fixed user-chosen order instead of moving with activity.
ALTER TABLE chat_members ADD COLUMN pin_order BIGINT;

UPDATE chat_members m
SET pin_order = ordered.ord
FROM (
    SELECT m2.chat_id, m2.user_id,
           row_number() OVER (PARTITION BY m2.user_id ORDER BY c.seq DESC, m2.chat_id) AS ord
    FROM chat_members m2
    JOIN chats c ON c.id = m2.chat_id
    WHERE m2.pinned
) ordered
WHERE m.chat_id = ordered.chat_id AND m.user_id = ordered.user_id;
