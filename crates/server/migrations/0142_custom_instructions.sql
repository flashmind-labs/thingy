-- What the user wrote for the assistant in Settings; empty for none.
ALTER TABLE users ADD COLUMN IF NOT EXISTS custom_instructions TEXT NOT NULL DEFAULT '';
