### Fixed

- Server: "Allow in this chat" on a card that saves a file on the Mac lets the
  chat's later saves run without asking, and "Always allow this tool" does the
  same in every chat. Before, each save asked again.

### Security

- Server: approval cards show a web link as its host and path only, so a
  download link's signature or token no longer appears on the card.
