### Added

- Server: live mode on a linked Mac drives it as the model writes. The voice
  model writes one short command a line (click an element by number or name,
  type, press keys, scroll, open an app or page, look, find) and each runs on
  the Mac the moment its line is complete, while the reply streams as text.
  It reads the screen through accessibility and only looks again when asked
  or when a step fails. Requests that are not about the screen go on to the
  full assistant with its memory and apps. `planner = false` in `[voice]`
  turns it off.
