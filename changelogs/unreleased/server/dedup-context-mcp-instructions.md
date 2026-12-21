### Changed

- Server: MCP servers that publish instructions now load on demand so unused server instructions stay out of context; loaded instructions are formatted as sanitized `<mcp_instructions>` blocks with real newlines preserved.

### Performance

- Server: deduplicate unchanged developer context sections across turns and reset them cleanly after compaction to keep prompt caches warm and avoid repeating context blocks.
