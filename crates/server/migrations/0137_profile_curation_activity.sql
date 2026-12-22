ALTER TABLE profile_curation
    ADD COLUMN IF NOT EXISTS activity jsonb NOT NULL DEFAULT '[]'::jsonb,
    ADD COLUMN IF NOT EXISTS summary text NOT NULL DEFAULT '';
