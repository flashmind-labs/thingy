### Added

- Server: per-user `RecallSensitivity` setting (`Off`, `Strict`, `Balanced`, `Broad`) controls how closely memories must match before automatic turn recall and draft previews include them.

### Fixed

- Server: automatic memory recall now raises the default similarity floor, requires keyword and entity-graph matches to clear vector thresholds, skips broad hub entities, caps carried-over memories per chat, and records only each turn's newly recalled memories on that reply.
