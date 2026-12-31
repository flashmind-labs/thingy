-- Webhooks deliver as account events and alerts, never into a fixed chat.
ALTER TABLE webhooks DROP COLUMN chat_id;
