### Added

- Server: Telegram updates itself once a day, and goes back to the version
  before if the new one does not start.
- Server: ask Thingy to update or restart Telegram, and it does so at once.

### Changed

- Server: MCP servers started with `npx` or `uvx` on the server move to the
  newest version once a day, unless their version is pinned.
