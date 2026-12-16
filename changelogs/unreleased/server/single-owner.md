### Changed

- Server: every server has one owner. Without `[instance]` in the config, the
  first app to connect owns the server and the owner's other devices join it
  with a code; any other key is refused instead of getting its own account.
  Servers that already have an owner keep working unchanged, and an existing
  `[instance]` table or `THINGY_INSTANCE=true` still works.
- Server: website sign-in is gone. A `[login]` table in the config is ignored
  with a warning at startup, and apps that still ask to sign in through a
  website are told it is not available.
