### Added

- Server: apps can reach the server over iroh as well as HTTP, by its
  endpoint id and from any network, with no public address or tunnel. The
  server logs its address as `iroh:<endpoint id>` on start. `iroh = false` in
  the config turns it off, and `port` names the UDP port it binds.
