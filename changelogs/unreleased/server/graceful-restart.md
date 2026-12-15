### Fixed

- Server: an update no longer cuts off a long reply or routine. The server
  stops taking new messages, which the apps send again once it is back, and
  lets running work finish for up to 10 minutes (`drain_secs`).
- Server: a chat reply an update did cut off carries on by itself when the
  server is back, from where it stopped, without running again the actions it
  already took.
