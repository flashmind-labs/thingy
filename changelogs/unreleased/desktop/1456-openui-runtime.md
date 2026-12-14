### Changed

- Desktop: interface blocks in a reply now run on the official OpenUI runtime.
  A block can keep state, so a menu or a switch changes what the rest of it
  shows without another message, and it can count and add up its own numbers.
  A button can open a web page in the browser or do several things in a row,
  and blocks gain links and tabs. Blocks from earlier chats draw as before.

### Performance

- Desktop: the code that draws interface blocks loads when the first block
  appears, so a chat without one opens with less to load.
