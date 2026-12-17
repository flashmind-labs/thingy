### Changed

- Server: the memory agent now reads the whole new part of each chat itself, every message and every step with its full result and time, instead of a shortened summary, so memories keep the details and the right hour.
- Server: a turn that was stopped or never stored is picked up by the next one in the chat, and a long chat is not shortened before its memories are stored.
