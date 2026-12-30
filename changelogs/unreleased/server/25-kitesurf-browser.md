### Added

- Server: a Kitesurf setting lets the assistant's browser connect over CDP to
  `wss://kitesurf.dev/devtools/browser` instead of running local Chrome (off by
  default).

### Changed

- Server: the assistant uses its built-in browser tools and can no longer run
  `agent-browser` directly through shell commands.
