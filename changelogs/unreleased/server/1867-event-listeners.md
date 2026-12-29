### Added

- Server: Thingy can keep a connection open to an outside event stream (HTTP,
  WebSocket, MQTT or a Tractive pet tracker) and start a routine when something
  you chose happens. Ask for one in a chat. It uses your saved secrets only on
  the hosts they are allowed for, and comes back by itself after a lost
  connection or a restart, and tells you when a sign-in is refused.
  A listener wakes Thingy at most 6 times an hour unless you change it; events
  past that wait for the next time.
