### Changed

- Server: Thingy finds out how an MCP server signs in when you add it, also for
  servers such as AWS that list their tools to anyone and refuse only the calls.
- Server: when the assistant adds an MCP server that has a sign-in, it opens in
  the browser on your Mac and the assistant confirms once you are done. Before,
  it gave you a link and you had to ask whether it worked. Asking for the same
  server again opens a sign-in you did not finish.

### Fixed

- Server: an MCP server set to OAuth sign-in opens that sign-in instead of
  connecting without it.
