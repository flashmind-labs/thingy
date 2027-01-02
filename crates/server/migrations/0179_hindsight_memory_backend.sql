ALTER TABLE user_memory_backends DROP CONSTRAINT user_memory_backends_backend_check;
ALTER TABLE user_memory_backends ADD CONSTRAINT user_memory_backends_backend_check
    CHECK (backend IN ('native', 'honcho', 'hindsight'));
ALTER TABLE user_memory_backends ADD COLUMN hindsight_used BOOLEAN NOT NULL DEFAULT FALSE;
