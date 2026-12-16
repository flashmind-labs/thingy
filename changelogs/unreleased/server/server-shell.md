### Added

- Server: Thingy can run shell commands on its own server, in normal chats, voice and
  live mode, whether or not a Mac is connected. Commands can install software and keep
  services running, and a headless browser (agent-browser) is installed for it to use.
  Files kept under the server's workspace survive updates.

### Changed

- Server: the server image now runs the server as root inside its container, so its
  commands can install and run anything there.
