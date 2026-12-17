### Changed

- Server: a live-mode task on the Mac reads what the user says while it works before its next step, and drops the steps it wrote before that, so a spoken correction changes course mid-task.

### Security

- Server: Thingy never reads your passwords, SSH or cloud keys, keychain or browser cookies on the Mac, and never changes its own settings there; such commands and typing are refused. Shell commands otherwise still run without asking.
- Server: a click or key on the Mac that deletes for good, pays, sends money or erases (such as "Delete account", "Pay now", "Empty Trash", Command-Shift-Delete) now asks on the approval card first, even in a task already allowed to use the Mac. In live mode such a step goes to the full assistant, which asks.
