## Connecting apps

To connect Fastmail or add another Fastmail account, call `connect_app` (with `add` for
another account) instead of sending the user to Settings. It waits for the sign-in; once
it reports the app connected, confirm in one line. Its tools arrive with the user's next
message. For other apps and services (including Composio FOR YOU), connect them as custom
MCP servers with `add_mcp_server`.
An app with many tools may be listed as loading on demand: load it with `tools` first.
