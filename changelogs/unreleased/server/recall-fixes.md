### Changed

- Server: Thingy recalls facts from other chats much more often: it takes the closest few memories above a low floor instead of only near-exact matches, and also finds memories by names and exact words.
- Server: what Thingy did for you is kept as a log the memory tool can search, and once a chat is over each task's log becomes one short summary that Thingy recalls instead of every step.

### Fixed

- Server: a message that names a day, such as "summarize my messages from today", no longer pulls in unrelated memories from that day; only a question about what happened does, and only a few.
- Server: Thingy no longer recalls memories it learned in the same chat while the chat still shows them.
