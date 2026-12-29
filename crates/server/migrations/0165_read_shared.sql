-- A tool gave the run text that another person shared, or its chat can still repeat such text. So
-- what it keeps for good asks the user.
ALTER TABLE runs ADD COLUMN read_shared BOOLEAN NOT NULL DEFAULT FALSE;
CREATE INDEX runs_read_shared ON runs (chat_id) WHERE read_shared;
-- So does a run that finishes what this one left.
ALTER TABLE routine_waits ADD COLUMN read_shared BOOLEAN NOT NULL DEFAULT FALSE;
-- And the note of a routine's run can repeat it, also once the chat is gone.
ALTER TABLE cron_runs ADD COLUMN read_shared BOOLEAN NOT NULL DEFAULT FALSE;
-- The turn's reply can hold such text: its run read it, or an earlier turn of the chat did.
ALTER TABLE turns ADD COLUMN read_shared BOOLEAN NOT NULL DEFAULT FALSE;
CREATE INDEX turns_read_shared ON turns (message_id) WHERE read_shared;

-- What a routine's run works on, as JSON, and the same of the run that saved the context: the
-- run that carries on when the user answers its card can still leave work or end the routine.
ALTER TABLE runs ADD COLUMN routine_work TEXT;
ALTER TABLE sessions ADD COLUMN routine_work TEXT;

-- What text from outside, such as a mail, has to do with the run: 'event', 'routine' or 'seen'.
-- A run that goes on when the user answers its card has the same.
ALTER TABLE runs ADD COLUMN outside TEXT;
CREATE INDEX runs_outside ON runs (chat_id) WHERE outside IS NOT NULL;
ALTER TABLE sessions ADD COLUMN outside TEXT;
-- The turn's reply can hold such text.
ALTER TABLE turns ADD COLUMN outside BOOLEAN NOT NULL DEFAULT FALSE;
CREATE INDEX turns_outside ON turns (message_id) WHERE outside;
