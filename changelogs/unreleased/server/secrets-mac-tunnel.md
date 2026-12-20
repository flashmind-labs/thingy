### Added

- Server: commands on the Mac can use saved secrets too. They reach the
  server's secrets proxy through the desktop link, so real values stay on
  the server, with the same card on first use, allowed hosts and hidden
  output as commands on the server.

### Fixed

- Server: Python 3.13 and later accept the secrets proxy's certificates, so
  Python commands can use secrets.
