### Added

- Server: spoken requests from a Mac act on the Mac right away, answer in
  a sentence or two, and ask before sending, posting, paying or deleting.
- Server: `CheckUtterance` tells the apps whether the words said so far
  are a whole request meant for Thingy, so voice drive can start early.

### Changed

- Server: spoken turns run on a fast model with low thinking
  (`[voice] turn_model` and `turn_thinking`), whatever model the user
  picked.
