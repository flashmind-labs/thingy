-- Every argument of the call an approval card asks about, as the card's
-- "All parameters" show them: JSON with secrets masked, empty for cards
-- saved before it.
ALTER TABLE approvals ADD COLUMN arguments TEXT NOT NULL DEFAULT '';
