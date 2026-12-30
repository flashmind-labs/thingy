### Performance

- Server: a slow database call in one chat no longer holds up starting, stopping
  or following replies in other chats.
- Server: a slow or failing list of models, voices or credits no longer makes
  each waiting request retry in turn.
- Server: disconnecting 1Password no longer waits for a listing under way, and
  the ChatGPT account shows while its sign-in is being renewed.
- Server: disconnecting an added MCP server no longer waits for a call that is
  stuck on it.

### Fixed

- Server: a terminal shows what is typed again when typing a secret into it was
  cancelled.
