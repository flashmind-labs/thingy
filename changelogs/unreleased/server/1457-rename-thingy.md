### Changed

- Server: the assistant calls itself Thingy, and answers `@thingy` in a group.
- Server: the programs are `thingy-server`, `thingy-admin`, `thingy-probe`
  and `thingy-models`, and every `BEEP_` environment variable now starts with
  `THINGY_`. The Docker image, the Compose project, the container user and
  the config folder `/etc/thingy` are renamed with them.
- Server: only apps built as Thingy can connect to it.
