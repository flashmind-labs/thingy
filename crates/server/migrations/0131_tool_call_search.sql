-- Searching tool outputs across chats by keyword.
CREATE INDEX IF NOT EXISTS tool_calls_output_search ON tool_calls USING gin (output gin_trgm_ops);
