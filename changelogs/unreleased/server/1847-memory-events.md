### Added

- Server: `thingy-server admin memories sort` lists which older memories are
  events, plans or facts and when each happened, and files them that way with
  `--apply`.

### Changed

- The assistant saves something that happened to you as an event on its own
  day, and recalls it when it matters. It no longer goes into the summary of
  what Thingy did.

### Fixed

- The assistant finds past plans, such as an appointment, by topic and by the
  day they were on. They are no longer tidied away once they are over.
- Memories learned from email and Slack carry the date of the message, not the
  day it was read.
- Correcting a memory in a chat keeps its earlier version.
