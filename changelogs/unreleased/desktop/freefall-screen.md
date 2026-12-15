### Changed

- macOS: live mode sends what the Mac shows along with what you said, read while you talk, so Thingy can act without first looking at the screen.
- macOS: after a click, typing, a key or opening an app, Thingy waits only until the screen changes (at most a moment) and sees the result at once, instead of a fixed pause.

### Fixed

- macOS: Thingy refuses to click a button that moved, changed or went away since it read the screen, instead of clicking whatever is there now.
- macOS: with Thingy's own window in front, it works on the app behind it instead of failing.
