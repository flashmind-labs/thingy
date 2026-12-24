-- The chat that covers each mail thread, so new mail in the thread wakes that chat. Kept
-- after the thread's events are pruned; goes with the chat.
CREATE TABLE mail_thread_chats (
    user_id TEXT NOT NULL REFERENCES users (id) ON UPDATE CASCADE ON DELETE CASCADE,
    app TEXT NOT NULL,
    thread_id TEXT NOT NULL,
    chat_id UUID NOT NULL REFERENCES chats (id) ON DELETE CASCADE,
    PRIMARY KEY (user_id, app, thread_id)
);
CREATE INDEX mail_thread_chats_chat ON mail_thread_chats (chat_id);
