<div align="center">

<img src="apps/desktop/src-tauri/icons/128x128@2x.png" width="96" alt="">

# Thingy

**A personal assistant that runs on your own server.**

It reads your mail and calendar, remembers what matters, works on a schedule
and asks before it sends or deletes anything.

[Run your own server](#run-your-own-server) ·
[Get the app](#get-the-app) ·
[What it does](#what-it-does) ·
[Privacy](#privacy-and-permissions) ·
[Develop](#develop)

<picture>
  <source media="(prefers-color-scheme: dark)" srcset=".github/images/chat-dark.png">
  <img src=".github/images/chat-light.png" width="100%" alt="Thingy sums up a day of meetings in a chat, and asks before it sends an email reply.">
</picture>

</div>

Thingy is one Rust server and an app for your computer, phone and browser. The
server holds your chats, memory and keys, and the apps connect to it. It is a
small alternative to Vellum, OpenClaw and Hermes.

> [!NOTE]
> Thingy is at 0.x and has no downloads yet: you build the server image and the
> app from this repository.

## What it does

| | |
| --- | --- |
| **Answers from your apps** | Gmail, Google Calendar, Outlook, Slack, Notion and more through Composio, Fastmail, Telegram, and any MCP server you add. |
| **Remembers** | It keeps facts, plans and preferences from your chats. You can read, edit and delete each one. |
| **Works on its own** | Routines run on a schedule, or when a mail, a webhook or an outside event stream starts them. |
| **Learns how you work** | Teach it a skill once, or make a bot with its own instructions, apps and model. |
| **Shows, not only tells** | Tables, charts, maps, diagrams and forms in the reply, and dashboards you keep. |
| **Uses a computer** | A shell and a browser on the server, and your Mac when you allow it. |
| **Listens** | Dictation and spoken replies. On a Mac also hands-free Talk, meeting notes, and a live mode that answers questions about your screen. |
| **Shares a server** | Invite people. Each gets their own chats, memory and apps, and you pick which of your keys they may use. |

## How it fits together

```mermaid
flowchart LR
    apps["Desktop, phone"] <-->|iroh| server["thingy-server"]
    web["Browser"] <-->|HTTP| server
    server --> db[("Postgres")]
    server --> model["Model: OpenRouter or ChatGPT"]
    server --> tools["Your apps: Composio, MCP"]
```

The server needs no public address and no open port. Apps reach it over
[iroh](https://iroh.computer), which connects directly when it can and through
an encrypted relay when it cannot.

## Run your own server

You need a computer that stays on, [Docker](https://docs.docker.com/get-docker/)
and an [OpenRouter](https://openrouter.ai) key.

1. Get the code and make a config:

   ```sh
   git clone https://github.com/flashmind-labs/thingy.git
   cd thingy
   cp config.example.toml config.toml
   ```

2. In `config.toml`, put your OpenRouter key in `provider_key` and delete the
   `database_url` line, because compose sets the database.

3. Start the server and its Postgres. The first run builds the image, which
   takes a while:

   ```sh
   docker compose up -d
   ```

4. Print the server's address:

   ```sh
   docker compose exec server thingy-server link /etc/thingy/config.toml
   ```

5. [Open the app](#get-the-app) and paste the address, `iroh:<endpoint id>`,
   into the connect screen. On a phone, scan the QR code.

> [!IMPORTANT]
> The first app that connects owns the server. Keep the address to yourself
> until yours has connected.

To add your other devices, choose **Link a device** in the app. To add another
person, open **Settings > People**.

**To use a ChatGPT plan instead of OpenRouter**, delete `provider_key` too, and
sign in under **Settings > Models** once the app is connected.

### Add more

Each of these is optional. `config.example.toml` describes every setting.

| To get | Do this |
| --- | --- |
| Gmail, Slack, Notion and other apps | Add your own Composio key in the app, under Apps |
| Web search | Set `firecrawl_key` |
| Dictation and spoken replies | Set `elevenlabs_key` |
| Decisions and memory search straight from Google | Set `google_key` |
| Thingy in a browser | Serve HTTP, below |
| Hindsight memory: learns from chats and reflects | Set `[memory.hindsight]`, below |

### Hindsight memory

[Hindsight](https://github.com/hindsightai/hindsight) is an optional second
container. It needs about 2.2 GB of disk and 1 GB of memory. It makes its own
model calls and gets embeddings through OpenRouter, so memory text goes there.
Thingy's usage screen does not count these calls.

1. In `config.toml`, set `[memory.hindsight]` as in `config.example.toml`.
2. In a `.env` file beside `docker-compose.yml`, set:
   ```sh
   COMPOSE_PROFILES=hindsight
   HINDSIGHT_API_KEY=the-key-from-config.toml
   HINDSIGHT_LLM_API_KEY=your-openrouter-key
   ```
3. Run `docker compose up -d`. It starts the server, Postgres and Hindsight.

Each person then picks it under **Settings > General > Memory backend**.

### Look after it

- **Back up both volumes.** `postgres` holds your chats and memory. `data` holds
  the server's key, and so its address, and its files. Without that key, the
  secrets saved in the database cannot be read.
- **Update** with `git pull`, then `docker compose up -d --build`.
- **Read the logs** with `docker compose logs -f server`.
- **Serve HTTP**, for the browser app: set `http_listen = "0.0.0.0:47122"` in
  `config.toml` and add the `ports` lines from the comment in
  `docker-compose.yml`. Put a proxy with TLS in front before you open it to
  other computers.
- **Get more direct connections** by setting `port` in `config.toml` and
  publishing that UDP port.
- **Use an image from elsewhere** by setting `THINGY_SERVER_IMAGE`.

Event listeners, and proxies for MCP servers, are in the
[server reference](crates/server/README.md).

## Get the app

Build it from source. You need [Node](https://nodejs.org),
[Rust](https://rustup.rs) 1.99 or later, the
[Tauri prerequisites](https://tauri.app/start/prerequisites/) for your system,
and for the `just` recipes, [just](https://github.com/casey/just) and
`cargo install tauri-cli`.

| System | Build | Open from anywhere |
| --- | --- | --- |
| macOS | `just desktop-build` makes `target/thingy-macos.dmg` | Press Option twice |
| Windows x64 | `scripts/build-desktop-windows.ps1` makes an installer | Ctrl+Alt+Space |
| Linux | `npm ci && npx tauri build --bundles deb,appimage` in `apps/desktop` | From the tray |
| Android and iOS | See [apps/mobile](apps/mobile/README.md) | |
| Browser | Nothing to build: the server image includes it | |

Windows also needs the WebView2 runtime and, to build, the Visual Studio C++
Build Tools. On Linux, `scripts/build-desktop-windows.sh` cross-builds a
portable Windows executable with cargo-xwin. Live voice is not available on
Windows.

The app asks for the server's address when it first opens. To set it from
outside, start the app with `THINGY_SERVER_URL=iroh:<endpoint id>`.

## Privacy and permissions

**What stays on your server:** chats, memory, files and every key. The apps
never hold a model key.

**What leaves it:** the parts of a chat a model needs go to the model provider
you chose, and calls to a connected app go to that app. By default, OpenRouter
requests go only to providers with zero data retention.

**What asks first:** in a connected app, Thingy reads freely and asks before it
sends, moves, changes or deletes. A tool it does not know counts as one that
acts. Small mail changes, such as marking as read or labelling, do not ask. You
can set each app to ask, allow or read only.

> [!WARNING]
> Shell commands do not ask. Thingy runs them inside the server's container,
> and on your Mac if you allow commands there. People you invite cannot run
> commands on the server.

**Saved secrets:** the model sees a placeholder, never the value. The server
puts the real value only into HTTPS requests to the hosts you allowed.

## Develop

You need Rust 1.99 or later, Docker, Node,
[just](https://github.com/casey/just),
[cargo-nextest](https://nexte.st) and `cargo install tauri-cli`.

1. Start a local Postgres. It keeps its data in memory, so a restart empties it:

   ```sh
   just test-db
   ```

2. Make a config, and set `provider_key` and this `database_url`:

   ```sh
   cp config.example.toml config.toml
   # database_url = "postgres://thingy:thingy@127.0.0.1:55450/thingy"
   ```

3. Run the server. It listens on `127.0.0.1:47122` and migrates the database
   when it starts:

   ```sh
   cargo run -p thingy-server -- config.toml
   ```

4. In another terminal, run the desktop. A development build uses the server on
   this computer unless you give it another address:

   ```sh
   just desktop-dev
   ```

### Check your change

```sh
just test             # server tests, with their Postgres
just test <filter>    # only the tests that match
just desktop-check    # build, lint and test the desktop
just eval             # prompts against the real model, which costs money
```

To talk to a running server without an app, use the probe. It takes a URL or an
`iroh:<endpoint id>` address:

```sh
export THINGY_IDENTITY=.dev/probe-key
cargo run -q -p thingy-server -- probe http://127.0.0.1:47122 health
cargo run -q -p thingy-server -- probe http://127.0.0.1:47122 chat "What is on my calendar today?"
```

### Find your way around

| Path | What is there |
| --- | --- |
| `crates/server` | The server: API, agent, apps, memory, routines, voice. Prompts are in `prompts/`, the schema in `migrations/` |
| `crates/proto` | Messages between the apps and the server, and the HTTP client |
| `crates/live` | Live voice state for the desktop |
| `crates/markdown` | Finds the formulas in a message, for the desktop and the server |
| `crates/openui` | Checks the interactive blocks a dashboard is saved with |
| `crates/report` | Problem reports: redaction, packing and sending |
| `crates/projects` | Saved git credentials and repository names |
| `apps/desktop` | The Tauri app for macOS, Windows and Linux. Its UI also runs on phones and in the browser |
| `apps/mobile` | The Android and iOS shell |
| `apps/diagrams` | The Mermaid renderer the chat bundles |
| `apps/site` | An optional website that hosts a server for its owner |

A request is `POST /v1/<Request>` with a msgpack body, answered by one reply or
a stream of frames. One long `GET` carries the notices the server pushes. Start
at `crates/proto/src/transport/http.rs`.

[AGENTS.md](AGENTS.md) has the code conventions.

## Credits

Parts of the privacy shield and live mode follow
[Benson](https://github.com/kenveroworks/benson) (MIT). See
[THIRD_PARTY_NOTICES.md](THIRD_PARTY_NOTICES.md).
