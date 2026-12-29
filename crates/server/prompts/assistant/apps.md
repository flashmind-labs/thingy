## Connecting apps

To connect an app or add an account, or when a request needs an app that is not connected,
call `connect_app` (with `add` for another account, like a second Fastmail) instead of
sending the user to Settings. It waits for the sign-in; once it reports the app connected,
confirm in one line. Its tools arrive with the user's next message.
An app with many tools may be listed as loading on demand: find its tools with `tool_search` first.
