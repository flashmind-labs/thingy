### Added

- Dictation works with any OpenRouter speech-to-text model: words come each
  time you pause. A server with only an OpenRouter key now has dictation too.
- The owner picks the voice input model, the speech model and its voice for
  the whole server.

### Changed

- Voice notes and live replies speak with Eleven v4 Turbo unless the config
  names another model. A config that sets `voice` for another speech model must
  now also set `speech_model`.
