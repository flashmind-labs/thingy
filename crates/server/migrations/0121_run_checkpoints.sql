-- What a running turn has added to its chat so far, saved at each step, so a
-- server that dies mid-turn leaves the prompt and the finished steps behind.
-- Cleared when the turn is saved.
ALTER TABLE runs ADD COLUMN checkpoint TEXT;
