### Changed

- Server: the assistant gets one clear explanation of how Thingy works, which tool to use for
  what, and how approvals, secret cards and choice cards look to the user, with only the parts
  for the tools it has in that turn.

### Fixed

- Server: with no Mac linked, the assistant is still told how to run commands and move files
  on the server, and tool descriptions no longer mention a Mac that is not there.
- Server: the assistant no longer asks for a time zone the app already gave it, and is no
  longer pointed at web tools it does not have.
