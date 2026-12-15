### Added

- Server: lists OpenRouter's models that write text and call tools for the
  owner's model picker, refreshed hourly.

### Changed

- Server: a picked model is tried with a one-token request first, and refused
  with the reason, such as no endpoint matching the privacy settings, when it
  fails.

### Security

- Server: voice turns, image descriptions and other requests on models the
  config does not route now keep to zero data retention and no data
  collection, as chat turns already did.
