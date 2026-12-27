### Added

- Server: when a service has no MCP server, Thingy can write one in Python, run
  it on the server and repair it when it breaks. Each runs as its own Linux
  user, and you allow it once, with the saved secrets it uses.

### Security

- Server: the config, workspace and other data in `/data` are closed to other
  users of the container when the server starts.
