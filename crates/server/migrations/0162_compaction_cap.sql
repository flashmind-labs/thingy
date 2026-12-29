-- Chats compact at 350k tokens at the latest unless the user picked another
-- cap. A cap of 250k is the old default, so it moves too.
ALTER TABLE users ALTER COLUMN compact_cap SET DEFAULT 350000;
UPDATE users SET compact_cap = 350000 WHERE compact_cap = 250000;
