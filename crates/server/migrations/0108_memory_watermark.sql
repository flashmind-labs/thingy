-- The time of the last context entry the memory fork stored memories from.
-- NULL until a chat's first capture; then the next capture starts after it.
ALTER TABLE sessions ADD COLUMN memory_watermark TIMESTAMPTZ;
