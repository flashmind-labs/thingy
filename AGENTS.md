# Agent notes

## Project

Thingy is a personal assistant: a desktop app that chats with `thingy-server`.
The server holds the model key, the chats, memory, routines, skills and the
connected apps (Composio apps such as Gmail, Fastmail over MCP, and custom MCP
servers). It reads freely and asks before a call that acts; a tool it does not
know counts as one that acts.

The desktop (`apps/desktop`) is the chat, memories, routines, skills, apps,
settings, the tray bar and problem reports. Talk keeps the microphone on in the
window's chat and sends at a pause (`apps/desktop/src/chat/talk.ts`). Meeting notes record a call on the Mac
(`apps/desktop/core/src/meeting`), and the server tells the speakers apart
(`crates/server/src/voice/scribe.rs`). Live mode watches the screen and
answers what is typed or said, acting on nothing (`apps/desktop/core/src/voice`);
holding Option to talk is off (`OPTION_TALKS` there).

This repository was cut from an app that was also a coding environment. That
half is gone, but apps released before the cut still send its requests: the
server answers them from `crates/server/src/api/retired.rs`, and their types
stay in `crates/proto`. Do not build on them.

Assistant API keys belong only on the server.

Check the implementation when changing a feature; these notes may lag behind it.

## Feature requests

Every feature the user asks for gets a GitHub issue in `flashmind-labs/thingy`
(`gh issue create`) before work starts. Link it from the commit or close it
when the feature ships.

## Agent outputs and tools

- Never ask an agent to return JSON, XML, Markdown tables or any other text
  format that code will parse. Treat the final reply as prose for a person.
- When code needs a decision, data or an action, give that agent a dedicated
  tool for each operation. Expose only the tools and records its task needs.
- Define a strict schema for each tool. Require essential fields, use enums
  for fixed choices, bound numbers, text and lists, and reject unknown fields.
  Never hide a payload in a string for the server to parse later.
- Validate arguments, ownership and limits in the handler before writing.
  Return a specific tool error so the agent can correct that call. Only a
  successful tool call counts as a result.

## Code structure and readability

- Use established libraries for standard parsing and shared behavior instead
  of writing custom parsers or utility implementations.
- Keep related types, constants and functions together in existing modules.
  Do not create a file for a single declaration or an unnecessary wrapper.
- Separate logical stages in functions with blank lines, including before
  control-flow blocks and after them before subsequent work or a tail return.
  Keep cohesive setup and short related updates together.

## Rust layout

Group code by responsibility in small modules, following `crates/server`.
Keep `mod.rs` focused on declarations, re-exports and a thin public API. Preserve public paths and wire formats when moving code.

Keep unit tests together in the crate's `src/tests/`, grouped by module. Declare
them at the end of the module with `#[cfg(test)]` and `#[path]` so they can
exercise private code. Public API tests belong in the crate's `tests/`.

## TypeScript and frontend development

- Write application code in TypeScript, not plain JavaScript. Use its type
  system to enforce domain rules and catch invalid states before runtime.
- Use named domain types and discriminated unions for identifiers, navigation,
  requests and state. Prefer exhaustive handling over generic strings,
  loosely typed objects and collections of optional fields.
- Avoid `undefined` in application models and APIs. Model absence explicitly
  with `null` or a named union variant; make required values required. Handle
  missing values from browser and library APIs at the boundary.
- Avoid `any`, non-null assertions and casts that bypass checking. Narrow and
  validate external data before using it.
- Prefer established frameworks and typed libraries for UI, navigation,
  keyboard shortcuts and other shared behavior over handwritten DOM wiring
  and scattered event handlers. Choose tools that fit the application.
- Organize modules around a clear responsibility. Put the main flow before
  supporting details where practical, so code reads from top to bottom.
  Keep state ownership explicit and related logic together.

## Rust types and conversions

Use domain types for identifiers, names with domain meaning, and paths. Reserve
`String` for actual text. Use enums for fixed protocol and state sets, derive
`PartialEq` and `Eq`, and match variants directly. Convert strings at external
boundaries; preserve unknown wire values with a fallback variant when needed.
Prefer `From`, `TryFrom`, `FromStr`, `AsRef` and
`Display` over custom conversion methods such as `from_acp` or `as_str`. Use
Strum derives for enum conversions when they preserve the exact accepted values,
labels and errors. Prefer `EnumString`, `AsRefStr`, `IntoStaticStr` and `Display`
over repeated manual matches; use `#[strum(serialize = "...")]` where names differ.
Keep validation and error handling in the conversion traits, and preserve serde
and wire representations independently. Prefer explicit
`Into::<Target>::into(value)` over inferring the target from `value.into()`.

## Tests and development

- Test through the app: an end-to-end test in `crates/server/tests/` or a spec in
  `apps/desktop/tests/browser/`. Extend an existing one before adding another.
- Do not add unit tests. The exceptions are permissions, secrets, sign-in, data
  loss and the wire format, and only when no end-to-end test can reach the case.
- While working, run only what covers the change: `just test <filter>` or
  `npx playwright test <spec> --project=macOS`. Run everything once, before merging.
- No fixed sleeps, and no test over 5 seconds.
- Always run Rust tests with `cargo nextest run` instead of `cargo test`.
- CI is off for now (no `.github/workflows`). Run the changelog check, format, lint and
  tests locally before merging.
- Server tests need Postgres: use `just test`. It starts one shared container,
  `thingy-pg`, and reuses it. Every worktree shares it, since each test gets its
  own database: never start another one.
- The desktop is a separate Cargo workspace. Use `just desktop-dev`,
  `just desktop-check` and `just desktop-build`.
- For app tools, check actual arguments with `just tool-schema` before coding.
  When adding an acting tool that takes an ID, add its read tool to `LOOKUPS`
  in `crates/server/src/apps/permissions/`.

## Changelog

Every agent must record user-visible changes before finishing work, as a new
file per change in `changelogs/unreleased/<app>/` (`desktop` or `server`),
named after the issue or branch, such as `612-chat-search.md`. Never edit
another change's file or the `changelogs/<app>.md` files, so branches do not conflict. Record shared changes
in each affected app. A file holds `### Added`, `### Changed`, `### Fixed`,
`### Security` or `### Performance` sections of `- ` items; write from the
user's view and name the platform. Skip internal churn. Never invent past
release notes or edit published entries. Check with
`python3 scripts/changelog.py check`.

```markdown
### Fixed

- Desktop: a reply that lost its connection picks up again instead of
  stopping.
```

Release preparation (`python3 scripts/changelog.py freeze <version> --path
changelogs/<app>.md`) collects an app's files into a dated version entry in
`changelogs/<app>.md` and deletes them. All release paths must freeze the
matching changelog. Desktop release pages and updater feeds use those notes.
Never publish without release notes.

## Releases and deployment

Apps remain on 0.x until production, with minor or patch bumps only. Do not run
a release recipe, tag or upload a build without cutting a new version for that
app. Release recipes commit and tag; `just release` also pushes. Read the recipes and workflows before running them.

Production is deployed from the private ops repo. Ask before deploying the
server, and before stopping or recreating it.

## Wire compatibility

Released apps must keep working. App messages use named msgpack:

- Add fields with `#[serde(default)]`; never rename or retype fields, or remove
  fields a released app sends or reads.
- Add reply enum or `AppEvent` variants only behind a new request. Never reuse
  request numbers or change request path names.
- Keep the fixtures in `crates/proto/tests/wire/named/` unchanged. Create a
  fixture for each new request with `THINGY_WIRE_BLESS=1 cargo test -p thingy-proto compat`.

## Reports

Use Beep MCP `beep_status` and `beep_logs` to debug; `file_report` asks the user
before sending. Reports contain private logs: issues must contain only the
report reference, never logs or names. `just reports`, `just report <reference>`
and `just report-solved <reference>` manage stored reports.

## Code map

- `crates/proto`: app messages, the HTTP client and wire compatibility fixtures.
- `crates/server`: server API, agents, app tools, storage, memory and voice.
- `crates/live`: the state of live voice, for the desktop.
- `crates/markdown`: how a message's formulas are read, for the desktop's renderer and
  the server's check of shared chats.
- `crates/report`: problem reports, shared by the desktop and the server.
- `crates/projects`: saved git credentials, the token check and repository
  names, for the server.
- `apps/desktop/src`: UI grouped by feature; `*-state.ts` contains tested logic.
  `apps/desktop/src-tauri/src` contains the desktop commands.
- `apps/diagrams`: the Mermaid renderer the desktop bundles for the chat.

## Release details

The release workflows are removed for now, so `desktop-v*` and `server-v*`
tags build nothing. Build desktop apps on the Mac Studio and server images
locally. Read the `justfile` before releasing.
