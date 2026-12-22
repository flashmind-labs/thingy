-- Structured user profile entries (about, likes, dislikes, places, work, routines)
-- curated by background agents and editable by the user.
CREATE TABLE user_profile_entries (
    id UUID PRIMARY KEY DEFAULT gen_random_uuid(),
    user_id TEXT NOT NULL REFERENCES users(id) ON DELETE CASCADE,
    section TEXT NOT NULL,
    text TEXT NOT NULL,
    detail TEXT,
    source TEXT NOT NULL DEFAULT 'curated',
    memory_ids TEXT[] NOT NULL DEFAULT '{}',
    created_at TIMESTAMPTZ NOT NULL DEFAULT now(),
    updated_at TIMESTAMPTZ NOT NULL DEFAULT now()
);
CREATE INDEX user_profile_entries_user_idx
    ON user_profile_entries (user_id, section, updated_at DESC);

-- Curated profiles of people in the user's life and their relations to other entities.
CREATE TABLE person_profiles (
    id UUID PRIMARY KEY DEFAULT gen_random_uuid(),
    user_id TEXT NOT NULL REFERENCES users(id) ON DELETE CASCADE,
    entity_id UUID,
    name TEXT NOT NULL,
    relation TEXT NOT NULL DEFAULT '',
    summary TEXT NOT NULL DEFAULT '',
    aliases TEXT[] NOT NULL DEFAULT '{}',
    facts TEXT[] NOT NULL DEFAULT '{}',
    relations JSONB NOT NULL DEFAULT '[]',
    memory_ids TEXT[] NOT NULL DEFAULT '{}',
    source TEXT NOT NULL DEFAULT 'curated',
    created_at TIMESTAMPTZ NOT NULL DEFAULT now(),
    updated_at TIMESTAMPTZ NOT NULL DEFAULT now()
);
CREATE INDEX person_profiles_user_idx
    ON person_profiles (user_id, updated_at DESC);
CREATE UNIQUE INDEX person_profiles_user_entity_idx
    ON person_profiles (user_id, entity_id)
    WHERE entity_id IS NOT NULL;

-- Tracks when background profile curation last ran for each user.
CREATE TABLE profile_curation (
    user_id TEXT PRIMARY KEY REFERENCES users(id) ON DELETE CASCADE,
    curated_at TIMESTAMPTZ,
    memory_count INT NOT NULL DEFAULT 0,
    observation_count INT NOT NULL DEFAULT 0
);
