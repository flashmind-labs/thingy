### Performance

- Server: end-of-turn follow-up scoring and chip generation now run concurrently with related-memory lookup and memory scoring, reducing post-reply latency.

### Changed

- Server: quick-answer chips for replies ending in a question are now gated by the decision model so open-ended questions skip chip generation.
