-- The email an approval card's item is, as the app opens it with ReadEmail:
-- {"app", "id", "account"}. NULL for anything else.
ALTER TABLE approval_fields ADD COLUMN email JSONB;
