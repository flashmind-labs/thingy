-- What a tool call was called with, as JSON, cut to 8 KiB. Empty for
-- steps saved before it was kept.
ALTER TABLE tool_calls ADD COLUMN arguments TEXT NOT NULL DEFAULT '';
