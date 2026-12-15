### Added

- Server: live mode on a linked Mac drives it as the model writes. The voice
  model writes one short command a line (click an element by number or name,
  type, press keys, scroll, open an app or page, look, find) and each runs on
  the Mac the moment its line is complete, while the reply streams as text.
  It reads the screen through accessibility and only looks again when asked
  or when a step fails. Requests that are not about the screen go on to the
  full assistant with its memory and apps. `planner = false` in `[voice]`
  turns it off.

- Server: OpenAI Realtime as a second live engine. With `openai_key` in a
  `[live]` table, one realtime model hears the user, answers in text and
  drives the Mac through the same commands, handing other requests to the
  full assistant. `openai_realtime_model` picks the model (gpt-realtime).

### Changed

- Server: ElevenLabs live dictation settles words after the pause the app
  says it sends on, or after `elevenlabs_silence_secs` in `[voice]` (1.0)
  for apps that do not say.
