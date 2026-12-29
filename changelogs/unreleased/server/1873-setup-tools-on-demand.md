### Performance

- Server: each model call is smaller, as the tools that set up webhooks, app triggers, places,
  bots, MCP servers and dashboards load only when a chat needs them.

### Fixed

- Server: the assistant no longer looks for a tool that was removed when it loads an app's tools.
