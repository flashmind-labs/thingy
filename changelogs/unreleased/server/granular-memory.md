### Added

- Server: after every chat, voice task and answered routine turn, a small memory agent stores what the turn taught as separate memories, each with the local date and hour it happened and its kind (fact, preference, person, plan, event, action or decision), including every action Thingy took and its outcome. It runs on the new `memory_model` setting, Claude Haiku by default.
- Server: the `memory` tool recalls by time as well as by meaning (`from` and `to`), so "what did I do Tuesday at 3pm" finds what happened then.
- Server: each message brings in the memories from the day or hour it names ("yesterday", "on Tuesday at 3"), and every recalled memory shows when it happened.

### Changed

- Server: a memory the agent corrects or marks no longer true, or that curation tidies away, is kept as history with the reason instead of being deleted. Plans, events, actions and decisions stay after their dates pass.
- Server: memories are no longer shown as chips under the reply; they are stored in the background once the turn ends.
