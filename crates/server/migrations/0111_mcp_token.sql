-- The bearer token the user gave for a server they added, sent on every
-- call instead of an OAuth sign-in. Kept like the OAuth tokens in
-- `credentials`.
ALTER TABLE mcp_servers ADD COLUMN token TEXT;
