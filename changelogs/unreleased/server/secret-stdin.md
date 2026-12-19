### Added

- Server: the assistant can run interactive commands, such as a CLI login,
  on the server or the Mac: they keep running with their input open, it
  reads their output and types answers, and they stop when left alone for
  10 minutes or when the turn is stopped.
- Server: when such a command asks for a password, code or key, the
  assistant shows a secret card instead of asking you to paste it in the
  chat. What you type goes straight to the command's input with echo off; the
  assistant only learns that it was entered and its length.

### Security

- Server: a secret typed into a card is never stored in the chat, logs or
  reports, and is hidden as [secret] (also in base64, hex and URL encoding)
  from every command and tool output of that chat while its command runs.
