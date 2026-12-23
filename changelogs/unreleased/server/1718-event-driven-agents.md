### Added

- Routines can start when something happens in a connected app, such as new
  mail, a calendar change or a GitHub review request, instead of checking on a
  schedule.
- A routine that watches one source in a connected app can read it first, and
  is skipped while nothing changed.

### Changed

- The evening digest is not sent when no unread mail waits.
- New mail and other app events get one small check before an agent reads them,
  so newsletters and routine notices no longer start one.
- The profile is rebuilt after five changes to what Thingy knows, or after a
  week with fewer, instead of after every one.
- A chat is read for memories once, not a second time after it goes quiet.
- Learning from mail and Slack, and tidying memories, run on the Background
  model picked in Settings.

### Fixed

- Calendar changes, upcoming events and other app triggers reach Thingy again.
- A chat title, routine name or profile that could not be made is tried again
  after longer and longer waits, instead of every few seconds or minutes.
- Hourly limits on background agents no longer start over when the server
  restarts.
