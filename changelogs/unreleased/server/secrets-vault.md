### Added

- Server: secrets saved in Settings > Secrets can be used by the assistant's
  commands on the server by name. A command gets a placeholder, and Thingy's
  proxy puts the real value in only for HTTPS requests to the hosts you
  allowed; any other host is refused. The first use of a secret in a chat
  asks you first.

### Security

- Server: a saved secret's value never reaches the assistant. It is sealed
  at rest, and if it ever shows up in a tool's output it is hidden as
  `[SECRET:NAME]`.
