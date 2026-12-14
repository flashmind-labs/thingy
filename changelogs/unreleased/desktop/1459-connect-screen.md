### Added

- Desktop: an app with no assistant yet opens on a connect screen. "Create my
  assistant" opens the website with this app's key, and the address the
  website shows (`iroh:` and 64 letters and numbers) is pasted there to
  connect, with no restart.
- Desktop: a `thingy://assistant?address=iroh:...` link connects the app the
  same way as pasting the address.
- Desktop: Settings, Thingy server shows the assistant's address and this
  app's key with Copy, and Change returns to the connect screen. An address
  set with `THINGY_SERVER_URL` when the app starts is shown and cannot be
  changed there.

### Changed

- Desktop: the server is picked from `THINGY_SERVER_URL` as the app starts,
  then the saved address, then the one built in. A released app with none of
  them asks for the address instead of trying a server on this computer.
