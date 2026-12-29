-- The token of a one-time check that a call to `/webhooks/wake-{token}` starts early. The call
-- takes it, so it works once.
ALTER TABLE crons ADD COLUMN wake_token TEXT UNIQUE;
