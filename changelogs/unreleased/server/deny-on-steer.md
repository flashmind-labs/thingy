### Changed

- Server: a message sent while an agent's approval card waits denies that card, and any
  other waiting with it, and goes into the reply. The assistant is told the user did not
  allow the action and sent a new message instead.

### Fixed

- Server: answering an approval card at the same moment as sending a new message no longer
  lets both apply; one of them wins and the other is refused.
