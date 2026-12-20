-- The job each model call did, such as `chat`, `sub_agents` or `helpers`, as
-- Settings > Models names the jobs; NULL when the call ran outside one.
ALTER TABLE model_calls ADD COLUMN job TEXT;
