-- A chat its user closed: kept and searchable, left out of the chat lists.
ALTER TABLE chat_members ADD COLUMN IF NOT EXISTS archived BOOLEAN NOT NULL DEFAULT FALSE;
