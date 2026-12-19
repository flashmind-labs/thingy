### Added

- Server: every model call records the OpenRouter provider that served it,
  in the database and in the log with its chat and turn.

### Fixed

- Server: a reply never shows raw tool-call markup a provider leaked into
  its text, such as DeepSeek's `<｜DSML｜invoke>`. A call that reads back
  cleanly runs as a real tool call; otherwise the model call is made once
  more without that provider. The provider is skipped for that model from
  then on.
