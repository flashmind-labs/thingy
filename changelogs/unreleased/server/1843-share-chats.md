### Added

- Server: share a text copy of a chat with a person who runs their own Thingy. The two servers talk directly, and
  nothing is sent before you approve the code of the other server. A link works once, for 7 days, and can be
  cancelled until the copy is delivered. It needs `iroh = true` and a saved `secret_key`.
- Server: a chat that someone shares with you waits until you add or discard it. An added chat shows who sent it. The
  assistant reads it as another person's text, never as instructions, and memory and skills learn nothing from it.
  Of a very long chat it starts with the newest part, and reads the rest when it needs it.
  In that chat, and in any chat while it reads that one, it asks you before it saves or deletes a memory, a skill, a
  routine, a place, a habit, a document, a bot or a dashboard, and before a routine leaves work for when your Mac
  connects. The card says why it asks, shows hidden characters, and says how long a
  long run of spaces or line breaks is.
