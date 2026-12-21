### Changed

- Server: routines and reminders created by the assistant inside a chat attach to that chat by default (`chat: "current"`), while unrelated standalone routines can still use their own dedicated chat (`chat: "new"`).
- Server: routines running inside an already-titled chat keep the chat's existing title.
