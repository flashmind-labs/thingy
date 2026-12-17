### Performance

- Server: one-step live requests on the Mac, such as "click Compose", act
  faster. A name shown once on the screen is clicked at once; otherwise a
  small fast model picks the step before the main live model writes, and
  the main model takes over when it is unsure.
- Server: a step picked while the user pauses is reused when the same
  request arrives, so it runs without waiting for a model.
