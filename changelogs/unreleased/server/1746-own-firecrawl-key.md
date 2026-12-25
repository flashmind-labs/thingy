### Added

- Server: each user can save their own Firecrawl key, kept encrypted. Their chats, agents and
  routines use it before the server's key. A key that Firecrawl rejects is not saved.

### Changed

- Server: the assistant is told to read web pages with its page reader instead of `curl` in a
  command, which many sites block.
