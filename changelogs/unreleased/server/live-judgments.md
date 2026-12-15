### Changed

- Server: in live mode, whether the words you have said so far are a whole
  request for Thingy is judged by your live model instead of a separate one.
- Server: when a live mode task says it is done after acting on the Mac,
  your live model checks the screen first; if it does not look done, Thingy
  carries on instead of claiming the result.
- Server: when another app or window comes to the front while Thingy is
  writing its steps, a step written for the old screen waits until the
  live model has looked at the new one.
