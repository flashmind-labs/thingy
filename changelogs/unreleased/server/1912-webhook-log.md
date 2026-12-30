### Added

- Server: each webhook keeps a log of its calls for 7 days: when, the caller's
  address and program, the event, and whether it was accepted or refused.

### Fixed

- Server: webhook turns can use tools on added MCP servers marked read-only.
- Server: webhook calls aimed at a busy chat wait their turn instead of being
  dropped.
