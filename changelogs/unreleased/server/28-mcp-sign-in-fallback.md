### Fixed

- Server: adding an MCP server that offers OAuth starts sign-in even if it lists public tools.
  Thingy tries `127.0.0.1`, then `localhost`, then `thingy://oauth`. If all fail, the
  app shows an error.
