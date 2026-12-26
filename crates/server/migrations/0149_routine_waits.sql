-- What a routine's run left to do until the user does something (`wait_for`), such as opening
-- their Mac: it runs again then. `stands_alone` is a run whose routine was already gone or
-- paused, such as a one-time reminder, so it continues without it.
CREATE TABLE routine_waits (
    id UUID PRIMARY KEY,
    user_id TEXT NOT NULL REFERENCES users (id) ON UPDATE CASCADE ON DELETE CASCADE,
    cron_id UUID NOT NULL,
    chat_id UUID NOT NULL REFERENCES chats (id) ON DELETE CASCADE,
    wait_for TEXT NOT NULL,
    label TEXT NOT NULL,
    task TEXT NOT NULL,
    bot_id TEXT,
    stands_alone BOOLEAN NOT NULL,
    left_to_do TEXT NOT NULL,
    created_at TIMESTAMPTZ NOT NULL DEFAULT now()
);
CREATE INDEX routine_waits_user ON routine_waits (user_id, wait_for, cron_id, created_at);
