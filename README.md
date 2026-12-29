# Thingy

A simple personal assistant you host yourself: a desktop app and one Rust
server. An alternative to Vellum, OpenClaw and Hermes without the bloat.

- **Chat** with an assistant that can read your mail, calendar and other apps.
- **It asks first.** Thingy reads freely and asks before any call that acts
  (send, delete, pay). A tool it does not know counts as one that acts.
- **Memory**: it remembers what your chats taught it.
- **Routines and skills**: things it does on a schedule, and things you
  teach it once.
- **Apps**: Gmail and others through Composio, Fastmail over MCP, and any
  MCP server of your own.
- **Yours**: one server, one owner. The model key, chats and memory stay on
  your server, never in the app.

The desktop app runs on macOS, Windows and Linux and lives in the tray.

## How it fits together

```text
desktop app  <-- iroh -->  thingy-server  -->  model (OpenRouter)
                                |         -->  your apps (Composio, MCP)
                             Postgres
```

The server needs no public address or open port: apps reach it over
[iroh](https://iroh.computer), through relays when no direct path opens.

## Quick start

You need Docker and an [OpenRouter](https://openrouter.ai) key.

1. Copy the config and fill it in:

   ```sh
   cp config.example.toml config.toml
   ```

   Set `provider_key` and `model`, and remove the `database_url` line
   (compose sets the database).

2. Start the server and its Postgres (the first run builds the image):

   ```sh
   docker compose up -d
   ```

3. Print the server's address:

   ```sh
   docker compose exec server thingy-server link /etc/thingy/config.toml
   ```

   It prints `Server: <endpoint id>`.

4. Open Thingy and paste `iroh:<endpoint id>` into the connect screen.

The first app that connects owns the server, and every other key is
refused, so keep the address to yourself. Your other devices join with a
code from an app that is already linked.

### Optional keys

| Key in `config.toml` | Turns on                     |
| -------------------- | ---------------------------- |
| `composio_key`       | Composio apps such as Gmail  |
| `firecrawl_key`      | Web search                   |
| `elevenlabs_key`     | Dictation and spoken replies |
| `google_key`         | Decisions and memory search  |

`config.example.toml` documents every setting.

### Server notes

- The server's key, and so its address, live in the `data` volume.
- Publishing iroh's UDP port (`port` in `config.toml`) lets more
  connections go direct.
- To serve HTTP as well, see the comment in `docker-compose.yml`.
- Set `THINGY_SERVER_IMAGE` to run an image you built or pulled elsewhere.

## Build the desktop app

There are no downloads yet, so build it from source. You need Node, Rust
and the [Tauri prerequisites](https://tauri.app/start/prerequisites/) for
your system.

```sh
just desktop-build    # macOS DMG
```

A built app with no address opens on the connect screen, which takes the
server's `iroh:<endpoint id>` address or a `thingy://assistant?address=`
link and saves it. To name the server when starting the app instead:

```sh
THINGY_SERVER_URL=iroh:<endpoint id> /path/to/thingy
```

### Windows

Windows x64 needs the WebView2 runtime. With Rust's MSVC toolchain, Visual
Studio C++ Build Tools and Node installed, run
`scripts/build-desktop-windows.ps1` in PowerShell to build the current-user
NSIS installer. On Linux with cargo-xwin and its Clang/LLVM prerequisites,
`scripts/build-desktop-windows.sh` builds a portable executable.

Ctrl+Alt+Space opens the bar, and Control replaces Command in app
shortcuts. Live voice is unavailable on Windows.

## Develop

Requires Rust 1.99+, Docker (for Postgres with pgvector), Node and
[just](https://github.com/casey/just).

### Run the server from source

```sh
just test-db                          # Postgres on 127.0.0.1:55450, data in memory
cp config.example.toml config.toml    # gitignored
cargo run -p thingy-server -- config.toml
```

The server migrates the database on start and listens on `127.0.0.1:47122`
(`http_listen` changes it). `just test-db` keeps nothing across a container
restart: point `database_url` at a Postgres with pgvector of your own to
keep chats and memory.

`cargo run -p thingy-server -- link config.toml` prints the code a new app
connects with, and `[instance]` in the config can name the owner's key.

### Run the desktop from source

With the server running on `127.0.0.1:47122`:

```sh
just desktop-dev
```

Choose "Use Thingy on this computer" to sign in, then ask from the chat and
connect apps under Apps. Only a development build falls back to the local
server. `THINGY_SERVER_URL` names another one: a URL, or
`iroh:<endpoint id>`. Set it at build time, or when starting a built app,
which wins.

### Check the server with the probe

```sh
export THINGY_IDENTITY=.dev/probe-key
cargo run -q -p thingy-server -- probe http://127.0.0.1:47122 health
cargo run -q -p thingy-server -- probe http://127.0.0.1:47122 apps
cargo run -q -p thingy-server -- probe http://127.0.0.1:47122 chat "What is on my calendar today?"
```

The server logs `serving the apps over iroh; address=iroh:<endpoint id>` on
start, and the probe takes that address in place of the URL:

```sh
cargo run -q -p thingy-server -- probe iroh:<endpoint id> health
```

### Tests

```sh
just test             # starts Postgres, runs the server tests
just desktop-check    # builds, lints and tests the desktop
just eval             # prompt evals against the real model (costs money)
```

The integration tests talk to the server over loopback with a
deterministic model provider.

### Repository layout

```text
crates/proto/           Wire types, framing and the HTTP client
crates/server/          Assistant server and its commands (src/cli), tests
  prompts/              Assistant prompt
  migrations/           Postgres schema
crates/live/            Live voice state for the desktop
crates/openui/          Checks the interactive blocks a dashboard is saved with
crates/report/          Problem reports: redaction, the zip and sending it
crates/projects/        Saved git credentials and repository names, for the server
apps/desktop/           Tauri app: the macOS, Windows and Linux tray app
apps/diagrams/          The Mermaid renderer the chat bundles
deploy/                 Container entrypoint
docker-compose.yml      Your own server and its Postgres
scripts/                Build and release helpers
```

### Wire protocol

Each request is `POST /v1/<Request>` with a msgpack body, answered by one
reply or a stream of frames. One long `GET` carries the notices the server
pushes. See `crates/proto/src/transport/http.rs`.

## Credits

Parts of the privacy shield and live mode follow
[Benson](https://github.com/kenveroworks/benson) (MIT). See
`THIRD_PARTY_NOTICES.md`.

## Require a service for a custom MCP server

For a server with ID `mcp_file-store`, set this environment variable on
thingy-server. Replace the placeholders with a numeric address and port.

```sh
export THINGY_REQUIRES_MCP_FILE_STORE='{"service":"Local proxy","address":"<IP>:<port>"}'
```

Use the uppercase server ID with hyphens replaced by underscores. Restart
thingy-server to apply the setting. The rule applies to every account using
that ID. Before connecting or calling a tool, Thingy waits up to two seconds
for a TCP connection from the server, even for Mac tools. It checks again
on each attempt. Configure proxy routing and service startup separately.

To route a custom HTTP MCP server through a proxy, set this separately
or alongside the service check, then restart thingy-server.

```sh
export THINGY_PROXY_MCP_FILE_STORE='socks5h://<proxy-host>:<port>'
```

Use `socks5h` for names only the proxy can resolve. HTTP and HTTPS proxies
also work. A failed proxy blocks the connection. OAuth sign-in is unavailable
through a proxy. Stdio commands manage their own network connections.

## Event listeners

A listener is a connection the server keeps open to an outside event stream.
No model runs and no MCP session stays open while it waits. Its rules drop the
messages that do not match and the ones heard before. The rest are stored and
start one event routine.

| Source | What it connects to |
| --- | --- |
| `http` | A response that stays open: JSON lines or server-sent events |
| `websocket` | `wss://`, with up to 10 messages to send first, such as a login and a JSON-RPC subscription |
| `mqtt` | MQTT 3.1.1 over TLS, port 8883 by default |
| `tractive` | The pet trackers of a Tractive account |

Every listener is made off unless you ask for it on. To set one up:

1. Save its password or token in Settings > Secrets. Allow it for every host
   the listener connects to. For Tractive, save the email and the password as
   two secrets, and allow both for `graph.tractive.com` and
   `channel.tractive.com`.
2. Ask Thingy in a chat, such as "tell me when the dog's tracker has a low
   battery". It can listen for half a minute to learn what the stream sends, and
   asks what should wake it. A card shows what it connects to, which messages
   count and which secrets it uses before anything is saved.
3. Ask for it on, off, changed or deleted in a chat too. Its routine replies in
   the chat you asked in.

Settings > Listeners only shows them: whether each is connected and why not, how
often it woke Thingy, and with **Watch live** what its stream sends.

How it behaves:

- A lost connection is opened again after 1 second, then after twice as long
  each time, up to 5 minutes, less a random part. A `Retry-After` is honored.
- A refused sign-in stops the listener until its secret or its settings
  change, so an account is not locked by repeated tries. You get a notification
  when that happens.
- A new source or new rules start over: the first value seen starts nothing.
- Settings and what was last seen are in Postgres, so a restart goes on where
  it was. Tokens stay in memory, so a restart signs in again.
- A WebSocket message to send can hold a secret, as `{{NAME}}`. The first reply
  to a request with an `id` is not an event. An error in it ends the connection:
  it is tried again, or stops when the message held a secret.
- Secrets go only over TLS, to hosts they are allowed for, at public
  addresses. Redirects are not followed. The logs hold no messages, secrets or
  positions.
- A listener starts its routine at most 6 times an hour, or as often as you set
  (1 to 60). Past that, events wait and go into the next run together, which
  reads the newest 25. They do not use up the limit of mail and calendar.
- At most 64 messages wait to be stored. When that is full, Thingy stops
  reading until there is room.

Limits:

- What happens while the connection is down is missed, unless the source sends
  it again.
- The routine starts about 2 seconds after an event. Six events a few seconds
  apart can use all 6 starts of the hour, and the next one then waits.
- Watching ends after 5 minutes or 500 messages, saves nothing, and is not
  offered for Tractive, whose messages say where the pet is.
- Without `id_field` or `on_change`, identical messages count once in 14 days.
- Your home network, IP addresses and connections without TLS do not work.
- The fields of a message that the rules pass on are kept for 14 days in the
  database. Use `include` to leave private ones out.
- Tractive documents no API. The adapter follows
  [aiotractive](https://github.com/zhulik/aiotractive) 2.1.2 and was tested
  against a mock only. It may stop working when Tractive changes. Positions
  are never stored or passed on.
