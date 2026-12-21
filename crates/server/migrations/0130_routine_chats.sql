-- Give every existing routine its own dedicated chat id, and keep a bounded
-- history of routine runs separate from chat messages so quiet or failed runs
-- stay inspectable even when their empty chat is dropped.
UPDATE crons SET chat_id = gen_random_uuid()
WHERE chat_id IS NULL AND group_id IS NULL;

CREATE TABLE cron_runs (
    id TEXT PRIMARY KEY,
    user_id TEXT NOT NULL,
    cron_id TEXT NOT NULL,
    started_at TIMESTAMPTZ NOT NULL DEFAULT now(),
    finished_at TIMESTAMPTZ,
    status TEXT NOT NULL,
    notified BOOLEAN NOT NULL DEFAULT FALSE,
    note TEXT NOT NULL DEFAULT '',
    FOREIGN KEY (user_id, cron_id) REFERENCES crons (user_id, id)
        ON DELETE CASCADE ON UPDATE CASCADE
);
CREATE INDEX cron_runs_routine ON cron_runs (user_id, cron_id, started_at DESC);
