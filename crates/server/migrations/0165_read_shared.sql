-- A tool gave the run text that another person shared, so what it keeps for good asks the user.
ALTER TABLE runs ADD COLUMN read_shared BOOLEAN NOT NULL DEFAULT FALSE;
-- The run that saved the context had read such text. A run that carries on from it has too.
ALTER TABLE sessions ADD COLUMN read_shared BOOLEAN NOT NULL DEFAULT FALSE;
