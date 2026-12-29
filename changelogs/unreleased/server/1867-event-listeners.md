### Added

- Server: Thingy can keep a connection open to an outside event stream (HTTP,
  WebSocket, MQTT or a Tractive pet tracker) and start a routine when something
  you chose happens. Ask for one in a chat. It uses your saved secrets only on
  the hosts they are allowed for, and comes back by itself after a lost
  connection or a restart, and tells you when a sign-in is refused.
  A listener wakes Thingy at most 6 times an hour unless you change it; events
  past that wait for the next time.
  Its routine starts about 2 seconds after an event. A WebSocket can log in and
  subscribe with up to 10 messages, such as JSON-RPC, and a refused one is
  told instead of staying quiet. Thingy can also change what a listener
  connects to and its rules, after asking you. The routine replies in the chat
  you asked in.
