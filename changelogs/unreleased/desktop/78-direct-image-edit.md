### Changed

- Desktop: applying an edit in the image editor calls the chosen image model
  directly instead of sending a chat LLM turn.
- Desktop: when an image model refuses an edit, the editor stays open with your
  marked boxes, prompt and one-click retry buttons for other connected models.
