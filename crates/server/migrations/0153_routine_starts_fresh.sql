-- A routine whose runs start without the earlier messages of the chat it lives in. Its results
-- still join that chat.
ALTER TABLE crons ADD COLUMN starts_fresh BOOLEAN NOT NULL DEFAULT false;
