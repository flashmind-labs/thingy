-- A copy of a chat's text, frozen when the user shares it, for another server to fetch.
CREATE TABLE chat_shares (
    id UUID PRIMARY KEY,
    user_id TEXT NOT NULL REFERENCES users (id) ON UPDATE CASCADE ON DELETE CASCADE,
    chat_id UUID NOT NULL REFERENCES chats (id) ON DELETE CASCADE,
    title TEXT NOT NULL,
    -- A `SharedCopy` in named msgpack. Dropped on cancel and on delivery.
    copy BYTEA,
    -- A hash of the link's secret; the secret itself is not kept.
    secret_hash BYTEA NOT NULL UNIQUE,
    -- 'expired' is what an open or bound share past `expires_at` is read as.
    state TEXT NOT NULL CHECK (state IN ('open', 'bound', 'delivered', 'cancelled')),
    -- The one server key that may fetch it, once there is one.
    bound_key BYTEA,
    -- The commitment of the one request that may: another user of that server has another.
    -- A link for a saved person has none until the first request shows its nonce.
    bound_commitment BYTEA,
    -- The whole copy went out to it, so it can have it with no receipt here.
    copy_sent BOOLEAN NOT NULL DEFAULT FALSE,
    -- It has as many requests as it may, and the user was told.
    crowded BOOLEAN NOT NULL DEFAULT FALSE,
    expires_at TIMESTAMPTZ NOT NULL,
    created_at TIMESTAMPTZ NOT NULL DEFAULT now()
);
CREATE INDEX chat_shares_user ON chat_shares (user_id, created_at);
CREATE INDEX chat_shares_chat ON chat_shares (chat_id);

-- A user of another server that asked for a share. Once one is approved only its row stays, for
-- the nonce.
CREATE TABLE chat_share_requests (
    id UUID PRIMARY KEY,
    share_id UUID NOT NULL REFERENCES chat_shares (id) ON DELETE CASCADE,
    requester_key BYTEA NOT NULL,
    -- What that server names its user by, for this share only.
    asker BYTEA NOT NULL,
    -- Stays when the request starts over; the ID does not.
    card UUID NOT NULL,
    -- How often it asked with another commitment, the first time included.
    asks INTEGER NOT NULL DEFAULT 1,
    claimed_name TEXT,
    -- What it holds itself to, and the nonce it got for that. Another commitment
    -- makes this another request, with a new ID and nonce.
    commitment BYTEA NOT NULL,
    nonce BYTEA NOT NULL,
    -- What both users compare. NULL until it showed the nonce it held itself to: the
    -- user does not see the request before.
    code TEXT,
    -- The user had a notice of it.
    told BOOLEAN NOT NULL DEFAULT FALSE,
    -- Kept once refused, so the same user of that server cannot ask again.
    refused BOOLEAN NOT NULL DEFAULT FALSE,
    UNIQUE (share_id, requester_key, asker)
);

-- A server key the user saved under a name.
CREATE TABLE share_people (
    id UUID PRIMARY KEY,
    user_id TEXT NOT NULL REFERENCES users (id) ON UPDATE CASCADE ON DELETE CASCADE,
    key BYTEA NOT NULL,
    name TEXT NOT NULL,
    UNIQUE (user_id, key)
);

-- A share the user opened from someone's link.
CREATE TABLE incoming_shares (
    id UUID PRIMARY KEY,
    user_id TEXT NOT NULL REFERENCES users (id) ON UPDATE CASCADE ON DELETE CASCADE,
    sender_key BYTEA NOT NULL,
    -- The link's secret, sealed: it is sent again until the receipt is settled, and
    -- dropped then.
    secret BYTEA,
    -- The nonce this server chose, sealed, for as long as the secret.
    nonce BYTEA,
    -- The one that the sender's server answered with, kept before it gets ours. No
    -- other is taken for the same nonce of ours.
    sender_nonce BYTEA,
    -- A hash of it: with the sender, the same link opened again is the same share.
    secret_hash BYTEA NOT NULL,
    -- What both users compare, once both nonces are here.
    code TEXT,
    -- 'added' stays, without the text: the receipt can still be due, and the
    -- same link does not bring the copy back.
    state TEXT NOT NULL CHECK (state IN ('waiting', 'ready', 'unavailable', 'added')),
    -- The title of the copy, and the copy as a `SharedCopy`, while it is 'ready'.
    title TEXT,
    copy BYTEA,
    -- The assistant starts with only the newest part of the copy.
    newest_only BOOLEAN NOT NULL DEFAULT FALSE,
    -- Why an 'unavailable' share has no copy; NULL when its time was over.
    refusal TEXT,
    -- The copy is here and the sender's server has not said that it knows.
    receipt_due BOOLEAN NOT NULL DEFAULT FALSE,
    expires_at TIMESTAMPTZ NOT NULL,
    UNIQUE (user_id, sender_key, secret_hash)
);

-- Who a copied chat came from, and the messages that came with it.
ALTER TABLE chats ADD COLUMN shared_from TEXT;
-- The assistant started with only the newest part of that chat.
ALTER TABLE chats ADD COLUMN newest_only BOOLEAN NOT NULL DEFAULT FALSE;
ALTER TABLE messages ADD COLUMN copied BOOLEAN NOT NULL DEFAULT FALSE;
