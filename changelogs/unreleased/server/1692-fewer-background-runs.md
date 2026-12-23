### Changed

- Server: Thingy now keeps memories only from turns that look worth remembering, and
  still reads the others before it summarizes them.
- Server: A long chat is summarized after a turn or just before the next one, no longer
  after fifteen quiet minutes.
- Server: A new or edited memory is linked to people and topics once, right after it is
  written.
- Server: Task logs are merged into summaries once a day, and the profile is organized
  only after memories change.
- Server: Thingy no longer reads finished chats to report its own failures.

### Performance

- Server: The server makes fewer model calls in the background.

### Fixed

- Server: A turn that stopped before the model answered no longer makes the chat forget
  how long it is.
