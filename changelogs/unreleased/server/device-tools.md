### Changed

- Server: commands and files work on a device. `run_command`, `read_file` and `send_file`
  take an optional device: left out, it is the machine Thingy's server runs on (the Mac
  itself in local mode); the user's Mac goes by its own name or "mac". The separate Mac and
  server command, save and Homebrew tools are gone; a Homebrew install on the Mac still asks
  first, and every save on the Mac still asks.
- Server: `send_file` sends any file to the user, or saves it on a device, from the chat, a
  device, a link, base64 or a Fastmail attachment.
