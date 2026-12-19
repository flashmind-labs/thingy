### Added

- Server: each user picks when their chats compact on their own, or turns it
  off; a chat that no longer fits the model's window is still summarized.

### Changed

- Server: a long turn compacts at the same point as after it (by default 80%
  of the window, at most 250K tokens), not only once the window is nearly full.
