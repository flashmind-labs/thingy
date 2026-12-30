### Changed

- Server: attached chat pictures keep their original JPEG, PNG or WebP bytes in
  the chat up to 16 MiB of image data URIs per message (up to 8192 pixels per
  side and 32 Mi pixels per image), while the chat and vision models read
  upright previews bounded to 2048 pixels and 2 MiB.
