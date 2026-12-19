### Added

- Server: every model call records the OpenRouter provider that served it,
  in the database and in the log with its chat and turn.
- Server: each user can set how calls to the chat model pick among
  OpenRouter's providers: zero data retention, allowed quantizations, sort,
  fallbacks, and preferred, allowed and ignored providers. Until they do,
  the server's routing applies as before.
