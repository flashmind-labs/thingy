-- Clipped request payload for accepted webhook deliveries, purged with the row after 7 days.
ALTER TABLE webhook_calls
    ADD COLUMN IF NOT EXISTS payload TEXT;
