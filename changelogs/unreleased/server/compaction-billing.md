### Changed

- Server: chats compact at 350K tokens at the latest instead of 250K, unless
  you picked another cap. ChatGPT models use the full context window OpenAI
  allows, so their chats no longer compact at about 218K.

### Fixed

- Server: a long reply that had to compact its chat partway no longer stops
  after a tool call.
