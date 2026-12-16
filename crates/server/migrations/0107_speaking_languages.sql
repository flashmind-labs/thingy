-- The languages a user picked to speak to Thingy, as ISO 639-3 codes, first
-- one first. Empty for automatic: what their memories say.
ALTER TABLE users ADD COLUMN speaking_languages TEXT[] NOT NULL DEFAULT '{}';
