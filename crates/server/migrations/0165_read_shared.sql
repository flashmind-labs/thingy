-- A tool gave the run text that another person shared, so what it keeps for good asks the user.
ALTER TABLE runs ADD COLUMN read_shared BOOLEAN NOT NULL DEFAULT FALSE;
CREATE INDEX runs_read_shared ON runs (chat_id) WHERE read_shared;
-- The run that saved the context had read such text. So has each run that starts from it with
-- no message of the user.
ALTER TABLE sessions ADD COLUMN read_shared BOOLEAN NOT NULL DEFAULT FALSE;
-- So has a run that finishes what this one left.
ALTER TABLE routine_waits ADD COLUMN read_shared BOOLEAN NOT NULL DEFAULT FALSE;
-- The turn's reply can hold such text: its run read it, or an earlier turn of the chat did.
ALTER TABLE turns ADD COLUMN read_shared BOOLEAN NOT NULL DEFAULT FALSE;
CREATE INDEX turns_read_shared ON turns (message_id) WHERE read_shared;

-- What a routine's run works on, as JSON, and the same of the run that saved the context: when
-- the user answers its card, the run that carries on can still leave work for later.
ALTER TABLE runs ADD COLUMN routine_work TEXT;
ALTER TABLE sessions ADD COLUMN routine_work TEXT;
