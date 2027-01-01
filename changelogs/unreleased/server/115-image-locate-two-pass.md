### Fixed

- Server: `image_locate` now refines small targets on high-resolution photos with a second zoomed crop pass, uses low reasoning when the vision model supports it, and applies safety padding to `edit_boxes` so local edits do not clip edges.
