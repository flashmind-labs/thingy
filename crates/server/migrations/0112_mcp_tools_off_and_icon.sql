-- Every tool of a server the user added is on unless they turned it off.
-- The old list of tools turned on also held the ones left off by the
-- 25-tool cap, so it cannot tell which the user turned off: every tool
-- starts on again, and `tools` is no longer read.
ALTER TABLE mcp_servers ADD COLUMN tools_off TEXT[] NOT NULL DEFAULT '{}';

-- The icon of the server's site, found when it is added or first listed.
ALTER TABLE mcp_servers ADD COLUMN icon_url TEXT;
