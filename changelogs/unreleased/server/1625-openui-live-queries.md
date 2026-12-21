### Added

- Server: `QueryDashboardTool` executes strictly read-only dashboard queries
  (`fetch_json`, `stock_quote`, `list_routines`, `list_places`, and read-only
  connected app or MCP tools) while rejecting acting or unknown tools.
