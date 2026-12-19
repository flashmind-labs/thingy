### Added

- Server: an added MCP server can sign in with custom headers (such as
  `X-API-Key`) or HTTP basic auth, besides OAuth and a bearer token, and its
  sign-in can be changed without removing it. Secrets are never sent back to
  the apps.
- Server: stdio MCP servers, such as
  `npx -y @modelcontextprotocol/server-filesystem ~/Documents`, run on the
  user's Mac or in the server's workspace. They start on first use, start
  again after a crash with a backoff, and stop when idle.
- Server: the assistant can add, list and remove MCP servers itself. Adding
  or removing asks first every time, and a turn started by incoming text
  never does either.
