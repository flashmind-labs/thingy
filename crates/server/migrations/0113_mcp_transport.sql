-- How Thingy reaches a server the user added: HTTP with its sign-in method,
-- or a stdio process on the user's Mac or on the server, with any header,
-- password or environment values kept like `token`. NULL for servers added
-- before it, which are HTTP with `token` or an OAuth sign-in. A stdio
-- server's `url` holds its command line, so it stays a custom row.
ALTER TABLE mcp_servers ADD COLUMN transport JSONB;
