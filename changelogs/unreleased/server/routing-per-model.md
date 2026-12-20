### Added

- Server: provider routing is saved per model for every job, not only the
  chat: live voice, background work (memory keeper, event triage, chat
  reviews) and memory search each follow the routing of the model they run
  on.
- Server: the owner can pick the model background work runs on.
- Server: every model call, live, background and memory search included,
  keeps the host that served it, and usage shows the hosts of the last 24
  hours per model.
