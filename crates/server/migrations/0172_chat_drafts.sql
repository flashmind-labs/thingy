-- The unsent message draft a member typed in a session.
ALTER TABLE chat_members ADD COLUMN draft TEXT NOT NULL DEFAULT '';
