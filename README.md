# Thingy

A personal assistant: a desktop app and the Rust server it talks to. The
server owns the model key, prompts, tools, chats and memory, and reaches your
apps (Gmail and others through Composio, Fastmail over MCP, your own MCP
servers). It reads freely and asks before anything that acts.

```text
crates/proto/           Wire types, framing and the HTTP client
crates/server/          Assistant server, thingy-probe/thingy-models, tests
  prompts/              Assistant prompt
  migrations/           Postgres schema
crates/live/            Live voice state for the desktop
crates/report/          Problem reports: redaction, the zip and sending it
crates/projects/        Saved git credentials and repository names, for the server
apps/desktop/           Tauri app: the macOS, Windows and Linux tray app
apps/diagrams/          The Mermaid renderer the chat bundles
deploy/                 Compose file, container entrypoint and the links worker
scripts/                Build and release helpers
```

## Run the assistant server

`thingy-server` is the assistant's backend: chats, memory, routines and the
connected apps (Composio apps, Fastmail and custom MCP servers). It reads
freely and asks before a call that acts.

Requires Rust 1.99+ and Docker for Postgres with pgvector.

```sh
just test-db                          # Postgres on 127.0.0.1:55432, data in memory
cp config.example.toml config.toml    # gitignored
cargo run -p thingy-server -- config.toml
```

In `config.toml` set `provider_key` (an OpenRouter key, required) and `model`.
`composio_key` turns on the Composio apps such as Gmail, and `firecrawl_key`
web search. The server migrates the database on start and listens on
`127.0.0.1:47122` (`http_listen` changes it). `just test-db` keeps nothing
across a container restart: point `database_url` at a Postgres with pgvector
of your own to keep chats and memory.

Each client signs in with its own iroh key. A key the server has not seen
becomes a new account, named from the key (e.g. `mega-fox-trot`).

Check it with the probe:

```sh
export THINGY_IDENTITY=.dev/probe-key
cargo run -q -p thingy-server --bin thingy-probe -- http://127.0.0.1:47122 health
cargo run -q -p thingy-server --bin thingy-probe -- http://127.0.0.1:47122 apps
cargo run -q -p thingy-server --bin thingy-probe -- http://127.0.0.1:47122 chat "What is on my calendar today?"
```

The server also answers over iroh, with no address of its own to open. It
logs `serving the apps over iroh; address=iroh:<endpoint id>` on start, and
the probe takes that address in place of the URL:

```sh
cargo run -q -p thingy-server --bin thingy-probe -- iroh:<endpoint id> health
```

`just test` runs the server tests against the same Postgres.

## Run the desktop

Needs Node and the Tauri prerequisites for your system. With the server
running on `127.0.0.1:47122`:

```sh
just desktop-dev
```

Choose "Use Thingy on this computer" to sign in, then ask from the chat and
connect apps under Apps. `THINGY_SERVER_URL` names another server: a URL, or
`iroh:<endpoint id>` for one reached over iroh from any network. Set it at
build time, or when starting a built app, which wins:

```sh
THINGY_SERVER_URL=iroh:<endpoint id> /path/to/thingy
```

A released app with no address opens on a connect screen, which takes the
assistant's `iroh:<endpoint id>` address or a `thingy://assistant?address=`
link and saves it. Only a development build falls back to the local server.

## Run your own server

Thingy has one user per server, and the server runs anywhere Docker does.
`deploy/compose.yaml` runs thingy-server and Postgres with pgvector.

1. `cp config.example.toml deploy/config.toml` and edit it:
   - set `model` and `provider_key`;
   - remove `database_url` (compose passes `DATABASE_URL`);
   - set `secret_key = "/data/iroh-key"` and `http_listen = "0.0.0.0:47122"`;
   - uncomment `[instance]`, so the server has one owner.
2. Start it:

   ```sh
   POSTGRES_PASSWORD=<something long> docker compose -f deploy/compose.yaml up -d
   ```

3. Get the address:

   ```sh
   docker compose -f deploy/compose.yaml run --rm --no-deps server link /etc/thingy/config.toml
   ```

   It prints `Server: <endpoint id>`. Paste `iroh:<endpoint id>` into
   Thingy's connect screen. The first app that connects owns the server, so
   keep the address to yourself.

The image is built from this checkout; set `THINGY_SERVER_IMAGE` to use one
you built or pulled elsewhere. The iroh key and logs live in the `data`
volume.

Ports:

- HTTP for the apps on `http_listen`, default `127.0.0.1:47122`. Compose
  publishes it on the host's loopback only. How it reaches the internet (a
  tunnel, or a reverse proxy with TLS) is your choice.
- iroh for the apps on a UDP port, a free one unless `port` names it. Apps
  find the server by the endpoint id of `secret_key` and connect through
  iroh's relays when no direct path opens, so nothing has to be published.
  Publishing the UDP port lets more connections go direct. `iroh = false`
  turns it off.

## Wire protocol

Each request is `POST /v1/<Request>` with a msgpack body, answered by one
reply or a stream of frames. One long `GET` carries the notices the server
pushes. See `crates/proto/src/transport/http.rs`.

## Tests

```sh
just test     # starts Postgres, runs the server tests
just eval     # prompt evals against the real model (costs money)
```

The integration tests talk to the server over loopback with a
deterministic model provider. `just desktop-check` builds, lints and tests
the desktop.

### Windows desktop

Windows x64 needs the WebView2 runtime. With Rust's MSVC toolchain, Visual
Studio C++ Build Tools and Node installed, run `scripts/build-desktop-windows.ps1`
in PowerShell to build the current-user NSIS installer.

On Linux with cargo-xwin and its Clang/LLVM prerequisites, run
`scripts/build-desktop-windows.sh` to build a portable executable.
Ctrl+Alt+Space opens the bar; Control replaces Command in app shortcuts.
Live voice is unavailable on Windows.
