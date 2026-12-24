### Added

- Server: a Google (Gemini) API key, saved in Settings > Models or set as
  `google_key`, runs decisions and Gemini memory search straight on Google,
  never chat. Google AI Pro and Ultra include monthly credits for one. Without
  OpenRouter, decisions run on Google by default.
- Server: the owner can keep chat and the other jobs on a chat model off
  OpenRouter while ChatGPT is connected. Decisions, memory search, dictation and speech can
  still use it.

### Fixed

- Server: an `embedding_model` whose provider is not connected gives way to one
  that is, instead of stopping the server from starting.
