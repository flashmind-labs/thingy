### Changed

- fal video models list once each, not once for each input, and models that share a
  name say which is which.
- A video call goes to the model's endpoint for what it sends: text, first frame or
  reference pictures.
- What each video model takes now comes from its provider.

### Fixed

- fal reference-to-video models are no longer offered for text alone.
- A picture attached for a Kling model that takes no reference pictures is used as
  the first frame.
