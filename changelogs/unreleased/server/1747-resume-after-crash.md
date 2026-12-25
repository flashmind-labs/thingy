### Fixed

- Server: a reply the server was writing when it crashed or was killed picks up
  again when the server is back, instead of staying cut off. So does a reply
  cut off by a second restart, or by one that took more than 30 minutes. A
  reply that keeps getting cut off stops after three tries in a row.
