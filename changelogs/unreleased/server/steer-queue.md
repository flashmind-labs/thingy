### Added

- Server: a message sent while a reply runs goes into that reply. The
  assistant reads it once the tool calls running now finish, and the chat
  keeps it as your message in order.

### Fixed

- Server: a prompt stopped before the assistant started stays in the chat
  with a Stopped note instead of disappearing.
