-- Only memory ids and outcomes are retained. The client resolves ids against live memories.
ALTER TABLE memory_spaces ADD COLUMN improvements jsonb NOT NULL DEFAULT '[]';
