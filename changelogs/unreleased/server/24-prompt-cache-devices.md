### Changed

- Server: phone turns and place routines can use a connected Mac's tools,
  browser sign-in, secret prompts, and desktop UI skills whenever the Mac is
  online.
- Server: problem reports open GitHub issues in Thingy's own repository.

### Performance

- Server: spoken languages and custom instructions move out of the system
  prompt into deduplicated turn context so chats share the system prompt cache
  and Settings edits keep existing chat prefixes cached.
- Server: `tool_search` instructions document `select:a,b` batching so known
  tools load in one call.
