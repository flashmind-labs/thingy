-- Chats compact at half the model's window unless the user picked otherwise,
-- with no cap in tokens (10M is past every window). 80% and 350k are the old
-- defaults, so they move too.
ALTER TABLE users
    ALTER COLUMN compact_percent SET DEFAULT 50,
    ALTER COLUMN compact_cap SET DEFAULT 10000000;
UPDATE users SET compact_percent = 50 WHERE compact_percent = 80;
UPDATE users SET compact_cap = 10000000 WHERE compact_cap = 350000;
