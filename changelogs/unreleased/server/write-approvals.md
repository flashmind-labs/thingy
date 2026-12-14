### Changed

- Server: Thingy reads from every connected app without asking and asks before
  anything that writes. Marking or labelling Fastmail mail now asks like a
  move does.
- Server: an approval that sends to other people or deletes says so in its
  first line, and a batch shows how many more items it names beyond the ones
  listed.

### Security

- Server: a tool Thingy does not know, in a connected app or Fastmail, is treated
  as a write: it asks first and is left out of read only apps and of turns on
  untrusted text.
