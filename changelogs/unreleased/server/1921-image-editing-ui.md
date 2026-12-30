### Added

- Server: `image_gen` records edit prompts and input picture lineage, supports
  `@picture` references to user-sent and generated chat pictures, accepts
  `edit_boxes` to lock untouched pixels outside marked regions, and supports
  `fal` edit models such as `fal:alibaba/qwen-image-3.5/edit`.
