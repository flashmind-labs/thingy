### Added

- Desktop: in live mode, short commands run on the Mac at once with no
  model: "scroll down", "scroll up 3 times", "next tab", "new tab", "close
  tab", "go back", "zoom in", "open Safari", "press command shift T",
  "click", "type hello", and "again" or "a little more" after a scroll.
  They run only while "Let Thingy use this Mac" is on.
- Desktop: other requests in live mode drive the Mac step by step while the
  reply is still being written, and the reply streams in as text.

- Desktop: Settings, General, "Live engine" picks what hears you and
  answers in live mode: ElevenLabs with the server's model (the default), or
  OpenAI Realtime, which answers in text and drives the Mac itself. An
  engine the server is not set up for is shown but cannot be picked, with
  what it needs.

### Changed

- Desktop: live mode stays on until you leave it, instead of ending after
  2 minutes of quiet. It still ends after 30 minutes with nothing said.

- Desktop: live mode sends what you said after 1 second of quiet instead of
  1.5. Settings, General, "Pause before sending" picks 0.6, 1 or 1.5
  seconds, and the server settles your words just before that pause ends.

### Performance

- Desktop: pressing the avatar opens the microphone right away, so live mode
  started from it hears from the first word.
