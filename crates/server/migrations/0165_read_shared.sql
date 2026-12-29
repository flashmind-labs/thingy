-- A tool gave the run text that another person shared, so what it keeps for good asks the user.
ALTER TABLE runs ADD COLUMN read_shared BOOLEAN NOT NULL DEFAULT FALSE;
-- The run that saved the context had read such text. A run that carries on from it has too.
ALTER TABLE sessions ADD COLUMN read_shared BOOLEAN NOT NULL DEFAULT FALSE;
-- So has a run that finishes what this one left.
ALTER TABLE routine_waits ADD COLUMN read_shared BOOLEAN NOT NULL DEFAULT FALSE;

-- What a routine's run works on, as JSON, and the same of the run that saved the context: when
-- the user answers its card, the run that carries on can still leave work for later.
ALTER TABLE runs ADD COLUMN routine_work TEXT;
ALTER TABLE sessions ADD COLUMN routine_work TEXT;
