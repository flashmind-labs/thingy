### Added

- Server: `chat_search` supports `scope: "all"` (with optional `from`/`to` bounds) to search across all of a user's past chats, including tool outputs, by keyword.
- Server: memories now store structured related references (`refs`) pointing to chats, emails with provider, Slack threads, calendar events, MCP server records, apps, files, and URLs, preserved across updates and merges and surfaced during recall.

### Changed

- Server: the memory keeper now skips ephemeral UI actions (opening apps, browsers, tabs, or URLs) and recovered retries while continuing to remember facts, preferences, plans, decisions, useful findings, and actions with lasting outcomes.
