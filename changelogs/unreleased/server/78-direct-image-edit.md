### Changed

- Server: direct image edits call the chosen image provider without a chat LLM
  turn and report model refusals without saving failed chat messages.

### Fixed

- Server: edited pictures keep their original encoding (`JPEG`, `PNG`, `WebP`
  or `GIF`) instead of turning JPEG photos into oversized 32-bit PNG files.
