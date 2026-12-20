### Changed

- Server: a routine set up without a name gets a short title made from its
  task, and a new one when its task changes. Names typed by the user are
  never replaced. Routines that were named after the start of their task, or
  "Reminder", get a title once the server starts. When no title can be made,
  the routine keeps the start of its task and is tried again later. Chats
  named after a routine follow its new name.

### Added

- Server: a routine's name can be suggested on request from its task.
