-- When a routine's current active schedule began (creation, resume, or schedule edit),
-- so missed-run catch-up never fires runs skipped while paused or under an old schedule.
ALTER TABLE crons ADD COLUMN armed_at TIMESTAMPTZ NOT NULL DEFAULT now();
UPDATE crons SET armed_at = COALESCE(last_run_at, created_at);
