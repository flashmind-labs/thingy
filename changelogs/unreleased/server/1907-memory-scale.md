### Fixed

- Server: cleaning up memories reaches every memory in turn, not only the
  newest 200, so old duplicates are merged too.
- Server: memories past the first 10,000 are listed, filed and cleaned up
  like the rest.

### Performance

- Server: background memory work reads only the memories it needs.
