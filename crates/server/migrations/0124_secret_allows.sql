-- Hosts the user allowed a secret for with Always: commands in any chat,
-- routine or agent use the secret there without asking. They go with the
-- secret when it is deleted, and with a host its hosts no longer list.
CREATE TABLE secret_allows (
    secret_id TEXT NOT NULL REFERENCES secrets (id) ON DELETE CASCADE,
    -- One of the secret's hosts, as written there, such as *.github.com.
    host TEXT NOT NULL,
    created_at TIMESTAMPTZ NOT NULL DEFAULT now(),
    PRIMARY KEY (secret_id, host)
);
