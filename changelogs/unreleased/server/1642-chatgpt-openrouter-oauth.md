### Added

- Server: ChatGPT plan usage ("Sign in with ChatGPT") and OpenRouter OAuth PKCE
  sign-in via `thingy-server login chatgpt|openrouter`, interactive startup
  setup when unconfigured, and live connect/disconnect from the desktop app.
- Server: ChatGPT and OpenRouter can run side by side, with per-job model
  selection across both providers and keyword/recency memory recall fallback
  when running without an embedding API key.
