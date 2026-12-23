### Changed

- Thingy now keeps memories only from turns that look worth remembering, and
  still reads the others before it summarizes them.
- A long chat is summarized after a turn or just before the next one, no longer
  after fifteen quiet minutes.
- A new or edited memory is linked to people and topics once, right after it is
  written.
- Task logs are merged into summaries once a day, and the profile is organized
  only after memories change.
- Thingy no longer reads finished chats to report its own failures.

### Performance

- The server makes fewer model calls in the background.

### Fixed

- A turn that stopped before the model answered no longer makes the chat forget
  how long it is.
