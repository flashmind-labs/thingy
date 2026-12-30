### Added

- Server: `Improve` memory runs now consolidate fragmented facts and finished task logs into concise subject cards, prune unused non-user clutter using chat recall history, and support run-level undo (`UndoMemoryImprovement` and `thingy-server admin memories compact` / `undo`).

### Changed

- Server: memory learning now keeps one self-contained card per subject and folds new details into existing memories instead of splitting compound facts into separate fragments.
