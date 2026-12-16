### Added

- Server: Thingy can move many Outlook emails in one step with Outlook's batch move, and is told to batch repeated actions on many items (moving, labelling, archiving or deleting mail) instead of making one call per step.

### Changed

- Server: when one reply makes many calls of the same app action, such as moving 22 emails, Thingy asks once with a card that lists every email, and Allow, Deny or Always allow covers them all. Allowed calls run together, a few at a time, rather than one after another. Cards for moving mail show the folder it goes to.
