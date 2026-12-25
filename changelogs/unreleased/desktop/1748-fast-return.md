### Fixed

- Phone: opening the app again drops a connection that died in the background
  and connects anew at once, instead of waiting for the old one to time out.

### Changed

- Desktop and phone: "Disconnected" shows only when reconnecting takes longer
  than two seconds. Messages sent meanwhile still wait and go out.
