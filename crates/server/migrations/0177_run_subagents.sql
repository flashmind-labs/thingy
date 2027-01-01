-- The sub-agents of a turn a server restart cut off, for the run that picks it
-- up. Cleared when a turn ends any other way.
ALTER TABLE runs ADD COLUMN subagents TEXT;
