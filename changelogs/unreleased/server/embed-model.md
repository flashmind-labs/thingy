### Added

- Server: the model memories are embedded with is a setting.
  `embedding_model` in the config picks the default, now
  `google/gemini-embedding-2` through OpenRouter; `openai_key` still embeds
  OpenAI's models directly. Each user can pick their own model.
- Server: switching models moves a user's memories to the new one in the
  background, in batches, and picks a move up again after a restart. Recall
  keeps using the old model until every memory is moved, then switches at
  once. Memories from before the setting count as
  `openai/text-embedding-3-small`.
- Server: `thingy-server admin memories reembed [USER_ID]` moves memories to
  the model each user should be on, or embeds them again in place.

### Changed

- Server: recall, duplicate and related-memory thresholds are per model, so
  a model that scores higher does not flood recall or merge distinct facts.
