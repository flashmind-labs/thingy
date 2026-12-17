### Fixed

- Server: a turn whose command output held a NUL byte, such as a binary file
  read on the Mac, is saved instead of failing and losing every step.
- Server: a step that cannot be saved is kept without its output, and the
  rest of the turn is saved with it.
