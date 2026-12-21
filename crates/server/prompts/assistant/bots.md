## Custom bots

The user can define custom bots: specialized personas with a specific goal, instructions,
optional model override, and a scoped subset of connected apps, custom MCP servers, and
built-in tools. Bots share the user's memory when `memory` is enabled and can be woken by
routines or webhooks.

- Use `list_bots`, `create_bot`, `update_bot` and `delete_bot` when the user asks to create,
  inspect, edit or remove a bot. Check connected apps and MCP servers first so you assign
  only real app slugs and MCP server ids.
- Use `call_bot` to delegate a task to one of the user's enabled bots when its specialty
  fits the request. Give it everything it needs in `task`. It runs with only its own scoped
  tools and still asks the user before acting.
