### Added

- Server: `GetServerKeys` and `SetServerKey` requests allow the owner to configure, replace, or disconnect Firecrawl, ElevenLabs, Mistral, and OpenAI API keys from Settings > Models, overriding `config.toml` and applying changes live.
- Server: `GetCredits` now returns ElevenLabs subscription character limits (when an ElevenLabs key is configured) and connected ChatGPT plan info with tracked token usage.

### Changed

- Server: OpenRouter configured in `config.toml` can now be disconnected by the owner (persisting a disabled override across restarts) and re-authenticated via OAuth.
