### Changed

- Server: chats compact at half the model's context window, with no fixed cap
  in tokens, unless you picked another share or cap in Settings. ChatGPT models
  use the full context window OpenAI allows.

### Fixed

- Server: a long reply that had to compact its chat partway no longer stops
  after a tool call.

### Performance

- Server: chats on a ChatGPT plan share one prompt cache, as OpenRouter chats
  already did, so long chats use less of the plan and answer sooner.
