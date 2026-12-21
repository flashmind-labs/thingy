### Added

- Server: `cron_list` now includes each routine's `chat_id`, `last_run_at`,
  `next_run_at`, and recent run history (status, whether it notified, and a
  short note) so the assistant can debug routines and inspect their chats.

### Changed

- Server: every routine now has its own dedicated chat, even when created from
  another chat, and keeps all of its runs in that single chat.
