# Server changelog

Earlier releases predate this changelog.

## [0.1.2] - 2027-01-02

### Added

- Server: a made video keeps an estimated cost when the service does not say what it charged.
- Server: an xAI API key serves Grok chat models, pictures, videos and speech.
- Server: the assistant can locate objects in pictures with any connected vision
  model and edit targeted regions while keeping untouched pixels locked.
- A webhook can post each call to a chat with no model. Markdown shows as Markdown and JSON as code.
- Server: messages sent while sub-agents are running now wake the main assistant right away so it can steer, inspect or stop them in the background.
- Server: a restart no longer loses the agents of a running reply. Each one goes
  on from its saved work, and the reply waits for its summary.
- Usage totals can be read for a time range, which zooming the Usage chart needs.
- Server: chats can search posts on X when you connect your Grok subscription,
  on any chat model. The tool loads only when a chat needs it. The searches count
  against your Grok plan.
- Reports to the desktop app which commands of a chat still run.
- Server: ask Thingy which secrets you saved: it lists their names and hosts, never
  their values, also where it cannot run commands.
- Server: make and edit pictures with Grok Imagine on your connected Grok
  subscription, with no API key.
- Server: apps can reach the server over iroh as well as HTTP, by its
  endpoint id and from any network, with no public address or tunnel. The
  server logs its address as `iroh:<endpoint id>` on start. `iroh = false` in
  the config turns it off, and `port` names the UDP port it binds.
- Server: Thingy knows how to answer the computer app with cards, lists, numbers,
  forms and buttons you can click, and keeps to plain text for conversation,
  short answers, phones, routines and spoken replies.
- Server: a website where people with an allowed email create an assistant
  of their own, and a runner that starts a server for each one on the host.
  See `apps/site/README.md`.
- Server: Thingy can use the Mac your desktop app runs on. Ask it to do something there and
  it reads the front window, then clicks, types, presses keys, scrolls and opens apps. The
  first action asks you once to let it use your Mac for that request; it asks in the chat
  before sending, posting, paying or deleting anything, and stops when you press Stop on
  the Mac.
- Server: live dictation through ElevenLabs Scribe with `elevenlabs_key`, used
  before Mistral when both are set. Apps get the words that may still change
  as well as the settled ones, so dictation shows words as they are said.
- Server: spoken requests from a Mac act on the Mac right away, answer in
  a sentence or two, and ask before sending, posting, paying or deleting.
- Server: `CheckUtterance` tells the apps whether the words said so far
  are a whole request meant for Thingy, so voice drive can start early.
- Server: keeps where each piece of a reply's thinking came among its text
  and tool calls, so apps can show the thinking in place.
- Server: GitHub can be connected as an app, so the assistant can list unread
  notifications, find and read issues and pull requests, and comment on,
  open or update issues, asking before each change.
- Server: on a linked Mac the assistant reads and uses pages in the user's own
  Chrome by their links, buttons and fields, instead of screenshots and clicks,
  and prefers a connected app, then Chrome's pages, over the screen.
- Server: apps list every tool of an app, an added MCP server or the Mac with
  what it does, and save Allow or Ask for each tool of an added MCP server and
  of the Mac.
- Server: live mode on a linked Mac drives it as the model writes. The voice
  model writes one short command a line (click an element by number or name,
  type, press keys, scroll, open an app or page, look, find) and each runs on
  the Mac the moment its line is complete, while the reply streams as text.
  It reads the screen through accessibility and only looks again when asked
  or when a step fails. Requests that are not about the screen go on to the
  full assistant with its memory and apps. `planner = false` in `[voice]`
  turns it off.

- Server: OpenAI Realtime as a second live engine. With `openai_key` in a
  `[live]` table, one realtime model hears the user, answers in text and
  drives the Mac through the same commands, handing other requests to the
  full assistant. `openai_realtime_model` picks the model (gpt-realtime).
- Server: `THINGY_SECRET_KEY` sets the key file and `THINGY_INSTANCE=true`
  turns on single-owner mode, so hosted assistants all read one shared
  config with the keys in a single file.
- Server: ask Thingy to connect an app, by voice or in the chat ("connect my
  Fastmail", "add another Fastmail account", "connect Gmail"), and it opens the
  sign-in for you instead of sending you to Settings. Without a linked Mac,
  the reply for Gmail, Notion and the other web apps carries their sign-in
  link.
- Server: in live mode every planner reply sees the newest picture of the
  Mac's screen with the element list, when its model reads pictures, and
  `see` no longer asks the Mac for a screenshot when a picture came pushed.
- Server: the assistant runs shell commands on the user's Mac and reads their
  output, instead of typing them into Terminal. Commands run without asking,
  stop after 2 minutes unless the assistant asks for longer (at most 15), and
  are never offered in turns started by untrusted text or when the Mac is set
  to reading only.
- Server: You can correct memory relationship labels and merge duplicate entities without changing the original facts.
- Server: rebuild relationships and their search embeddings for selected memories while keeping reviewed links and decisions to leave facts unlinked.
- Server: custom MCP servers can require a reachable TCP service before connecting or running tools.
- Server: route individual HTTP MCP servers through HTTP, HTTPS or SOCKS5h proxies.
- Server: memory improvements continue after you close the view. Recent runs keep progress and activity without copying message text into the log.
- Server: the memory agent can look up related memories and, when enabled for a run, read matching messages from connected Gmail, Fastmail, Outlook and Slack accounts.
- Server: custom HTTP MCP servers can use individual HTTP, HTTPS or SOCKS5h proxies. Agents can configure them with your approval.
- Server: configurable `public_url` (via `config.toml` or saved in
  `server_settings`) and per-webhook custom domains for inbound webhooks
  (`POST /webhooks/{token}`), feeding deliveries into the events pipeline with
  optional HMAC-SHA256 or bearer secret verification.
- Server: agent tools (`list_webhooks`, `create_webhook`, `update_webhook`,
  `delete_webhook`, `verify_public_url`, `set_public_url`) and prompt awareness
  so the assistant can configure custom domains and webhooks with user approval.
- Server: `cron_list` now includes each routine's `chat_id`, `last_run_at`,
  `next_run_at`, and recent run history (status, whether it notified, and a
  short note) so the assistant can debug routines and inspect their chats.
- Server: `chat_search` supports `scope: "all"` (with optional `from`/`to` bounds) to search across all of a user's past chats, including tool outputs, by keyword.
- Server: memories now store structured related references (`refs`) pointing to chats, emails with provider, Slack threads, calendar events, MCP server records, apps, files, and URLs, preserved across updates and merges and surfaced during recall.
- Server: custom bots with their own persona, instructions, optional model override, scoped connected apps, custom MCP servers, and built-in tool groups, plus routines, webhooks, and `call_bot` delegation.
- Server: `show_products` falls back to Firecrawl image search when a store page blocks direct preview fetches, and the prompt teaches `ProductRow` for OpenUI product lists.
- Server: sends a notification when a running turn waits for user input on a
  secret prompt or a choice prompt, matching tool approval notifications.
- Server: users can save their own encrypted Composio Platform API key and search or connect any Composio app directly (with per-tool permissions, on-demand loading, and native mail/Slack feeds).
- Server: added `list_app_triggers`, `create_app_trigger`, and `delete_app_trigger` tools so the agent can discover and manage Composio app triggers, and updated inbound webhook signature verification to accept Composio Standard Webhooks signatures.
- Server: added persistent `dashboards` storage, API endpoints, and `save_dashboard`, `list_dashboards`, and `delete_dashboard` agent tools with server-side OpenUI validation.
- Server: `QueryDashboardTool` executes strictly read-only dashboard queries
  (`fetch_json`, `stock_quote`, `list_routines`, `list_places`, and read-only
  connected app or MCP tools) while rejecting acting or unknown tools.
- Server: user profile and people profile storage, API endpoints, and a background profile analyzer that indexes memory relations, merges duplicate entities, and organizes likes, dislikes, places, routines, and people with their relationships.
- Server: accept per-turn chat model overrides and allow configuring the decision model in owner model settings.
- Server: routine runs now show their separator in the chat as soon as they start and stream progress live, instead of waiting until they finish.
- Server: ChatGPT plan usage ("Sign in with ChatGPT") and OpenRouter OAuth PKCE
  sign-in via `thingy-server login chatgpt|openrouter`, interactive startup
  setup when unconfigured, and live connect/disconnect from the desktop app.
- Server: ChatGPT and OpenRouter can run side by side, with per-job model
  selection across both providers and keyword/recency memory recall fallback
  when running without an embedding API key.
- Server: recurring routines that missed a scheduled run across a server restart or timezone change now catch up once if within the grace window, while skipping fires missed while paused or before a schedule edit.
- Server: `GetServerKeys` and `SetServerKey` requests allow the owner to configure, replace, or disconnect Firecrawl, ElevenLabs, Mistral, and OpenAI API keys from Settings > Models, overriding `config.toml` and applying changes live.
- Server: `GetCredits` now returns ElevenLabs subscription character limits (when an ElevenLabs key is configured) and connected ChatGPT plan info with tracked token usage.
- Server: Images and files sent while a reply runs go into that reply. The assistant reads them at its next step, and the chat keeps them with the message they came with.
- Thingy can save a dashboard as a web page, for what its own dashboard blocks cannot draw.
  A page can load outside scripts and data, and reads your connected apps only through the
  read-only queries it was saved with. It shows on macOS and Linux.
- Dictation works with any OpenRouter speech-to-text model: words come each
  time you pause. A server with only an OpenRouter key now has dictation too.
- The owner picks the voice input model, the speech model and its voice for
  the whole server.
- The server fetches and keeps model maker logos for the desktop app.
- Chats tell the apps a short title and the model for each agent they start.
- Server: voice input can use ElevenLabs Scribe v3 Live through OpenRouter, so words
  show as you speak with no ElevenLabs key.
- Server: chats can be archived and restored. An archived chat is kept and found by search, and a message you send in it restores it. Routine runs leave it archived.
- Server: keeps which agent used each model call, and what background agents
  changed in the last 7 days, so desktop can show them.
- Your own instructions, written in Settings, are added to the assistant's prompt
  in every chat and routine.
- You can mark a chat as unread, on desktop and Android.
- A document library: ask the assistant to keep a PDF, text file or notes, then ask about
  them in any later chat. Answers cite the page. It uses the embedding model picked in Settings.
- Desktop and phone: ask Thingy to teach you something and it goes one idea at a time,
  checking that each one landed.
- Install a skill from a GitHub folder, scripts and all. Thingy asks first.
- Routines can start when something happens in a connected app, such as new
  mail, a calendar change or a GitHub review request, instead of checking on a
  schedule.
- A routine that watches one source in a connected app can read it first, and
  is skipped while nothing changed.
- Server: Telegram is now an official multi-account app backed by `tgcli-mcp --human` with per-account `/data/workspace/telegramX` stores and in-app phone, code and 2FA sign-in.
- Server: the assistant can use line charts, timelines, sidebars and foldable sections in replies and saved dashboards. Older apps leave these parts out, so update the apps first.
- Server: a Google (Gemini) API key, saved in Settings > Models or set as
  `google_key`, runs decisions and Gemini memory search straight on Google,
  never chat. Google AI Pro and Ultra include monthly credits for one. Without
  OpenRouter, decisions run on Google by default.
- Server: the owner can keep chat and the other jobs on a chat model off
  OpenRouter while ChatGPT is connected. Decisions, memory search, dictation and speech can
  still use it.
- Server: a phone that stops sharing its location deletes the last position the
  server kept.
- Server: live mode can answer about what you show it. The pictures go to the
  chat model for that question only and are never kept.
- Server: include the Google AI Studio usage URL in `GetCredits` when a Google AI key is configured.
- Server: each user can save their own Firecrawl key, kept encrypted. Their chats, agents and
  routines use it before the server's key. A key that Firecrawl rejects is not saved.
- Server: the assistant can animate 3D scenes in steps and along paths.
- Server: Thingy makes pictures and changes the photos and drawings you send,
  and makes videos from a description or a picture. A video asks first and
  shows the model, length and size.
- Server: it uses any service with a key: OpenRouter, OpenAI, Google AI, fal,
  Venice and Z.ai. Ask for a model by name to use it.
- Server: Thingy reads text aloud into a sound file when you ask, in any voice
  of OpenRouter, ElevenLabs, OpenAI or Mistral. Ask to hear a few voices, and
  tell it which one to keep.
- Server: serve the Thingy web app from `web_dir` (or `THINGY_WEB_DIR`) alongside a multiplexed msgpack WebSocket endpoint at `/v1/ws`.
- Server: a routine that needs your Mac while it is off or asleep now waits
  and finishes by itself when the Mac connects, instead of asking you to open
  Thingy and tell it to resume.
- Server: attach a sound file (WAV, MP3, M4A, OGG or WebM) and a model that
  takes audio, such as GPT-6.3 Astra or Gemini, listens to it. Other models, and
  AAC and FLAC files, get a transcript of it.
- Meeting notes: a recorded call comes back as who said what, told apart by
  ElevenLabs Scribe with your ElevenLabs key, or through OpenRouter without
  one. The server keeps none of it.
- Server: Thingy can join your private Rayfish networks and reach the MCP
  servers on them, with nothing to install or turn on. The server image has
  Rayfish built in.
- Server: each user can set zero data retention and data collection once for
  every model on OpenRouter. Until they do, the routing they had applies as
  before.
- Server: Thingy can turn a dataset into a 3D scene in the chat: it finds the data, thins it, and
  draws its lines, points and surfaces in colored layers. It can also place a 3D model file.
- Server: with a Meshy key, Thingy makes 3D models from a description or your pictures, and
  retextures, simplifies, rigs, animates, converts and prepares them for 3D printing. Each asks
  first and shows what it costs in credits.
- Server: Thingy can set the icon of an MCP server you added when it has none, or
  change it when you ask.
- Server: it can publish itself on your Cloudflare domain and keeps the tunnel
  running through restarts and updates.
- Server: when a service has no MCP server, Thingy can write one in Python, run
  it on the server and repair it when it breaks. Each runs as its own Linux
  user, and you allow it once, with the saved secrets it uses.
- Server: the assistant can give a command MCP server your saved secrets as
  environment variables. A card asks you first.
- Server: an MCP server that runs on your computer keeps to the one it was
  added for, and says which computer to open when that one is not linked. Before,
  it ran on whichever computer linked last.
- Server: Thingy can add an MCP server to one of your computers by name, move it
  to another, and write one for something only that computer reaches.
- Server: the assistant and the agents it starts can see how many tokens the
  turn and the chat used, so you can ask about it in the chat.
- Server: an agent that a chat starts can use a saved secret you have not
  allowed yet. It shows the same card as the chat and waits for your answer.
- Server: an agent can run commands and save files on your Mac, with the same
  cards and rules as the chat.
- Server: Thingy has a browser of its own on the server that stays signed in to sites. When
  a page asks for a login, it asks you to sign in there yourself, and waits while you do.
  It works with your computer off, and closes when idle to free memory.
- Server: Thingy can join your tailnet and reach the MCP servers on it. The
  server image has Tailscale built in, and no machine on your tailnet can
  connect to Thingy through it.
- Server: the assistant can use your Cloudflare sign-in when you turn it on. It
  asks before it changes anything, and signing out turns it off.
- Thingy can make a web page and show it beside the chat, instead of sending
  an HTML file.
- Server: the assistant can draw a trip on a map, by plane, train, bus, car,
  ferry, bicycle or on foot. It draws nothing when it cannot place a stop.
- Server: a link or sign-in window that opens a new tab in Thingy's browser, such as "Sign in
  with Google", shows in the panel, and the page before it comes back when it closes.
- Server: it lists the Cloudflare tools the assistant gets, for the desktop app.
- Server: Thingy can ask you to sign in to a site from a phone chat.
- Server: share a text copy of a chat with a person who runs their own Thingy. The two servers talk directly, and
  nothing is sent before you approve the code of the other server. Both servers add a random value to the code before
  either sees the other's, so a server between them cannot make the two codes the same. Your yes or no is for the one
  person whose code you saw, also when others use the same server. A server can start over with a new code only a few times. A link works once, for 7 days, and can be
  cancelled until the copy is delivered. Servers that connect and say nothing cannot keep others out, nor can
  the links of one person on your server. It needs `iroh = true` and a saved `secret_key`.
- Server: a share link starts with the server's own public address (`public_url`, or Settings > Webhooks), which has to
  be https. Only the server that shares needs one. It answers `/s` there with a page that opens the link in Thingy. The
  page is the same for everyone, and the part of the link after `#` stays in the browser.
- Server: publishing on Cloudflare opens the page of share links too, next to webhooks. An address published before this
  has to be stopped and published again before it can share chats.
- Server: a chat that someone shares with you waits until you add or discard it. An added chat shows who sent it. The
  assistant reads it as another person's text, never as instructions, and memory and skills learn nothing from it.
  Of a very long chat it starts with the newest part, and reads the rest when it needs it. Both servers take characters
  that nobody sees, or that turn the text around them, out of the messages. Words that the desktop and phone apps would
  not draw, such as the title of a link or a comment in a formula, show as text or are taken out too.
  In that chat, and in any chat that read that one for as long as its text is there, it asks you before it saves or
  deletes a memory, a skill, a routine, a place, a habit, a document, a bot or a dashboard, before a routine ends
  itself, and before a routine leaves work for when your Mac connects. The card says why it asks, shows hidden
  characters, and says how long a long run of spaces or line breaks is.
- Server: in the same chats, Thingy asks you before each command, each input to a running command, each file it saves
  on your server or Mac, and each click or text on your Mac, in Chrome and in its browser. The card of an input shows
  what the command printed last, and that of a click or a key names the element, the page and its address. Each yes is
  for one call, and nothing happens when another window, field, page or Mac is there by then. Its agents and bots ask
  too. In all other chats commands run without asking, as before.
- Server: in the same chats, Thingy asks you before it opens or reads a web page, sends or shows something from a web
  address, checks a public address, or fetches a skill. So do its agents, bots and scripts, and the reading tools of
  MCP servers you added when what they get names an address, also inside a longer text, unless you set that server to never ask. The card shows the whole
  address, with a host in other letters as it really is, and each yes is for that one call. A web search by words does
  not ask.
- Server: in the same chats, the cards for webhooks, app triggers, MCP servers, skills and routine permissions say that
  the chat holds text of another person, and show hidden characters.
- Server: in the same chats, the card for an action of a connected app or an MCP server you added says so too, and shows
  all of its text. Each yes is for that one call: Always and Allow in this chat are not kept from there. An app or an
  action that you had set to never ask still does not ask.
- Server: in the same chats, Thingy asks you before it sets an alarm, or opens an app or a map, on your phone.
- Server: people you invite to your server share chats too, each only their own. When you remove a person, their links,
  requests, saved people and the shares they opened end at once. Only you can change the server's public address, also
  through the assistant.
- Server: in the same chats, the cards for event listeners say so too. They show the whole address of the stream and, for
  a change, what the listener does now. Each yes is for that one call.
- Server: `thingy-server admin memories sort` lists which older memories are
  events, plans or facts and when each happened, and files them that way with
  `--apply`.
- The server keeps the text you highlight in chats, so every app you use
  shows it.
- Server: a repeating routine can start each run from scratch, without the
  earlier messages of its chat. Ask the assistant to turn it on or off for a
  routine. It is off by default, and the chat keeps its messages.
- Server: Thingy can keep a connection open to an outside event stream (HTTP,
  WebSocket, MQTT or a Tractive pet tracker) and start a routine when something
  you chose happens. Ask for one in a chat. It uses your saved secrets only on
  the hosts they are allowed for, and comes back by itself after a lost
  connection or a restart, and tells you when a sign-in is refused.
  A listener wakes Thingy at most 6 times an hour unless you change it; events
  past that wait for the next time.
  Its routine starts about 2 seconds after an event. A WebSocket can log in and
  subscribe with up to 10 messages, such as JSON-RPC, and a refused one is
  told instead of staying quiet. Thingy can also change what a listener
  connects to and its rules, after asking you. The routine replies in the chat
  you asked in.
- Server: connect a 1Password Service Account to load vault items into the secrets proxy automatically.
- Server: when a sync, a build or other work goes on after a reply, Thingy
  is woken in the chat when it ends and tells you how it went. If the work
  never calls back, or the server has no public address, Thingy checks on it
  instead.
- Server: the assistant can look at a picture on the server or your Mac, such
  as a screenshot on the desktop, and zoom in on a part of it to read small
  text.
- Server: chats can think at Minimal, Extra high and Max.
- Server: invite other people to your server. Each gets their own chats, memory, apps, ChatGPT and
  models, and sees nothing of yours. Invitations work once, for 7 days.
- Server: pick what the people you invite may use of your keys, such as web search or decisions but
  not chat models. Nothing is shared until you turn it on.
- Server: remove a person at once, and delete their data when you choose.
- Server: reports tokens over time by agent, model, provider and chat, so
  desktop can chart them. Embeddings are listed apart from other calls.
- The server keeps the model and thinking level picked in each chat, so they
  are the same on every device.
- The apps can show what a tool was called with as soon as it starts. Secrets are blanked first.
- A message can name people, apps, chats, routines and skills picked with `@`, and Thingy uses exactly those. A pick only gives context: a call that acts still asks first.
- Server: each webhook keeps a log of its calls for 7 days: when, the caller's
  address and program, the event, and whether it was accepted or refused.
- Server: `image_gen` records edit prompts and input picture lineage, supports
  `@picture` references to user-sent and generated chat pictures, accepts
  `edit_boxes`, `mask`, `quality`, `style` and `output_format`, and supports
  `fal` edit models such as `fal:alibaba/qwen-image-3.5/edit`.
- Server: accepted webhook calls keep a clipped copy of the request body
  (up to 4,000 characters) for 7 days alongside the call log.
- Server: a Kitesurf setting lets the assistant's browser connect over CDP to
  `wss://kitesurf.dev/devtools/browser` instead of running local Chrome (off by
  default).
- Server: You can preview up to four memories that match a draft before you send it.
- Server: You can see which memories were in each reply's context. Shared chat copies exclude this list.
- Server: Each bot can remember preferences and corrections across its own chats. Bots can read assistant memory when enabled and cannot change it.
- Server: Bot routines can start a thread per run or continue a selected thread belonging to the bot.
- Server: Generate videos directly with Kling from text, frames or reference pictures after approval.
- Server: Image edits can use transparent PNG markup on supported OpenRouter models. The server checks model capabilities before sending edit options.
- The server keeps each chat's unsent message draft, so drafts follow a
  session across switches and devices.
- Server: connecting an app or custom MCP server with read-only tools now checks whether it holds personal or workspace history and runs a bounded background scan to update your memories and profile.
- Server: use local MCP servers advertised by a linked desktop app over the desktop link without storing their configuration on the server.
- Server: Generate and edit pictures with Kling 4.0 when a Kling key is saved.
- Server: Edit a crop at a supported resolution and keep every pixel outside the selected boxes unchanged in the saved PNG.
- Server: `Improve` memory runs now consolidate fragmented facts and finished task logs into concise subject cards, prune unused non-user clutter using chat recall history, and support run-level undo (`UndoMemoryImprovement` and `thingy-server admin memories compact` / `undo`).
- Server: per-user runtime memory backend selection (`GetMemoryBackend` and `SetMemoryBackend`) plus portable memory export, import and cross-backend migration (`ExportMemories`, `ImportMemories` and `CopyMemoriesFromBackend`), keeping the built-in Postgres memory store as the default and adding an opt-in Honcho v3 adapter with per-user sealed API keys, workspace-per-account isolation, peer-per-scope isolation, post-turn message sync, and explicit errors for operations Honcho does not support. Bulk imports and migrations into Honcho upload up to 100 conclusions per batch (so items sharing a batch share one Honcho batch timestamp while inter-batch order and spoken-language preferences preserve chronological recency).
- Server: `ListOwnerModelChoices` includes live image, edit, and per-second video model prices from connected OpenRouter, fal, and Venice catalogs.
- Server: per-user `RecallSensitivity` setting (`Off`, `Strict`, `Balanced`, `Broad`) controls how closely memories must match before automatic turn recall and draft previews include them.
- Server: finds the icon a public site's page declares, for links sent in a chat.
- Server: chat models can run on Venice with the server's Venice key, also while
  OpenRouter is off for chat. Only models Venice marks as private are offered.
  Members get them when chat models are shared with them.
- Server: image generation and direct image edits record token usage and USD
  cost across Google AI, OpenAI, OpenRouter, fal and Venice.
- Server: chat models can run on Mistral and Z.ai with the server's keys, also
  while OpenRouter is off for chat. A Mistral key that was added for voice notes,
  or a Z.ai key added for pictures, now offers chat models too. Members get them
  when chat models are shared with them.
- Server: the owner can keep chats off Mistral, Venice or Z.ai. The key still
  works for voice notes, pictures and videos.
- Server: direct image edits accept an optional second reference picture from
  side-by-side Image Studio sessions alongside region locks and crop edits.
- Server: `ListOwnerModelChoices` returns live connected image, edit and video models sorted newest release first, plus output-token rates (`/M`) for token-billed OpenRouter image models.
- Server: owners can allow or turn off image and video generation per provider (OpenRouter, OpenAI, Google AI, fal, Venice, Kling, and Z.ai) while keeping the provider's other uses active.
- Server: image model listings include per-model input pixel limits, minimum edges, divisors, aspect ratios, output resolutions, and square crop tile tiers, and image editing adapts input references to each model's limits automatically.
- Server: each person can connect their own Grok subscription and chat on its models.
- Server: image edits support canvas expansion margins (`expand_padding`) to
  outpaint around a picture while preserving its original interior pixels and
  JPEG profile.
- Server: direct image editing and `image_gen` lock pixels outside freeform
  `edit_polygons` with feathered polygon edges and native JPEG YCbCr splicing.
- Server: direct image edits can run across up to three models concurrently in a single turn and return all saved pictures together.
- A picture or video model picked with `@` in a message is the one the assistant uses for it. If it cannot be used, the assistant says so and uses no other.
- Server: approval cards for Gmail, Outlook and Fastmail say which email
  each listed item is, and the app can read one whole to show it, without
  asking first.
- Server: the assistant can ask a question with a few answers to click, such
  as which account to use, and waits for the answer. A message sent while it
  waits counts as the answer, and older apps get the question as text.
- Server: Thingy can send you a file from its own server or from a web
  address, such as a login QR code or a screenshot it took, up to 100 MiB.
  Pictures show in the reply; other files show as a file to open or save.
- Server: Thingy can move many Outlook emails in one step with Outlook's batch move, and is told to batch repeated actions on many items (moving, labelling, archiving or deleting mail) instead of making one call per step.
- Server: approval cards carry every argument of the call they ask about,
  for apps, MCP servers, the Mac, skills and commands, with passwords, tokens,
  API keys and signed link queries masked. A very long value, such as a file
  sent as base64, shows its first 4,000 characters and how many more there
  are. Cards saved in a chat keep them.
- Server: apps can read how full a chat's context is, by the same count the
  server compacts chats by.
- Server: each user picks when their chats compact on their own, or turns it
  off; a chat that no longer fits the model's window is still summarized.
- Server: the app's email reader downloads a file an email carries, from
  Gmail, Outlook or Fastmail, without asking first. Files up to 6 MB; Fastmail
  gives only PDFs and pictures.
- Server: the model memories are embedded with is a setting.
  `embedding_model` in the config picks the default, now
  `google/gemini-embedding-2` through OpenRouter; `openai_key` still embeds
  OpenAI's models directly. Each user can pick their own model.
- Server: switching models moves a user's memories to the new one in the
  background, in batches, and picks a move up again after a restart. Recall
  keeps using the old model until every memory is moved, then switches at
  once. Memories from before the setting count as
  `openai/text-embedding-3-small`.
- Server: `thingy-server admin memories reembed [USER_ID]` moves memories to
  the model each user should be on, or embeds them again in place.
- Server: after every chat, voice task and answered routine turn, a small memory agent stores what the turn taught as separate memories, each with the local date and hour it happened and its kind (fact, preference, person, plan, event, action or decision), including every action Thingy took and its outcome. It runs on the new `memory_model` setting, Claude Haiku by default.
- Server: the `memory` tool recalls by time as well as by meaning (`from` and `to`), so "what did I do Tuesday at 3pm" finds what happened then.
- Server: each message brings in the memories from the day or hour it names ("yesterday", "on Tuesday at 3"), and every recalled memory shows when it happened.
- Server: Thingy can install a skill from a link you give it, a SKILL.md file
  or a GitHub repository or folder. It shows you the skill's name,
  description and steps first, and saves it only once you allow it.
- Server: Thingy can search Homebrew on your Mac and install a program with
  it. Every install asks you first.
- Server: the assistant can run small JavaScript scripts in a sandbox for
  calculations and data transforms, such as date maths or reshaping a list,
  without asking. Scripts reach no files, network or other tools.
- Server: in live mode the planner can choose per task to work in the background on the Mac,
  beside the user, or in front, for steps that need the real pointer.
- Server: the assistant can save a file on your Mac, such as an email
  attachment, a file it fetched or one it made, into the folder you name. Each
  save asks you first and never replaces a file unless you asked.
- Server: the assistant can copy a file from your Mac or the chat onto its own
  server to work on it, such as removing a PDF's password, and save the result
  back on your Mac.
- Server: in live mode the assistant can run a short shell command on the
  Mac (up to 45 seconds) and use its output, instead of typing into
  Terminal.
- Server: an added MCP server can sign in with custom headers (such as
  `X-API-Key`) or HTTP basic auth, besides OAuth and a bearer token, and its
  sign-in can be changed without removing it. Secrets are never sent back to
  the apps.
- Server: stdio MCP servers, such as
  `npx -y @modelcontextprotocol/server-filesystem ~/Documents`, run on the
  user's Mac or in the server's workspace. They start on first use, start
  again after a crash with a backoff, and stop when idle.
- Server: the assistant can add, list and remove MCP servers itself. Adding
  or removing asks first every time, and a turn started by incoming text
  never does either.
- Server: a custom MCP server can be added with a bearer token instead of a
  sign-in. Thingy sends it on every call, and says so when the server refuses
  it.
- Server: an added MCP server can be renamed. Its tools keep their names, so
  permissions and chats that use them keep working.
- Server: Thingy keeps the MCP servers it writes in git and commits each version
  that works, so a bad change can be rolled back. It can also back them up to a
  private GitHub repository, if you want.
- Server: the assistant reads the instructions an MCP server sends when it connects (added servers and Fastmail) and follows them as that server author's guidance, never as the user's words. They are refreshed on every reconnect.
- Server: when the assistant calls a tool a custom MCP server no longer has, Thingy reads that server's tools again, saves them, and tells the assistant the tool list changed and which tools it has now.
- Server: commands and stdio MCP servers on the server can use uv (`uvx`) and Bun (`bunx`) as well as Node (`npx`); their installs survive a redeploy.
- Server: custom MCP servers show their site's icon, found from the site's home page or its `/favicon.ico`.
- Server: Telegram updates itself once a day, and goes back to the version
  before if the new one does not start.
- Server: ask Thingy to update or restart Telegram, and it does so at once.
- Server: the memory agent reads every step Thingy took in a turn, with its
  time and result: app actions and lookups, agents, files sent, commands run
  on the server and what was clicked, typed or opened on the Mac. Repeated
  steps are folded together and passwords, keys and card numbers are left
  out.
- Server: spoken requests that live mode handles on the Mac are remembered
  like typed ones.
- Server: Memories can list earlier versions of each memory and forgotten
  memories, with why each changed.
- Server: memories name the chat they were learned in, and say when that chat
  was deleted.
- Server: Thingy can read the chat a memory came from to learn more about it,
  starting at the hour the memory was made. It reads only the user's own
  chats.
- Server: the owner can pick a model and a thinking level for each job:
  sub-agents, routines, the memory keeper, the skill and improvement
  reviewers, event triage and small helpers (chat titles, starter
  suggestions, follow-up replies and compaction summaries). A job without a
  pick runs on the chat's or the memory keeper's, as before.
- Server: each saved model call records the job that made it.
- Server: `[provider_quantizations]` in the config narrows the precisions one model may run at, such as fp8 and above for DeepSeek only.
- Server: lists OpenRouter's models that write text and call tools for the
  owner's model picker, refreshed hourly, with recommended ones first: GPT-6.3
  Astra, GPT-6.1 Terra, GPT-6 Luna, Claude Haiku 5.5 and DeepSeek V4.1 Flash.
- Server: the owner can test a model with a one-token request and see how
  soon it answered.
- Server: apps can read what is left of the server's OpenRouter credits,
  without the key leaving the server.
- Server: the assistant offers per-item choices in a card when you need to decide what happens to each item, such as each group of mail.
- Server: the assistant's owner can pick the OpenRouter model for chats and
  for spoken turns, over the config's. A model OpenRouter does not list is
  refused, and a reply that fails on a picked model says which one it ran on.
- Server: live mode reads and uses web pages in Chrome by their elements, without a
  screenshot.
- Server: in live mode, Thingy can look at a picture of the Mac's screen
  when you ask what is on it, such as which posts are showing or what an
  email says, and act on an item you name by what it says.
- Server: in live mode Thingy can click something the Mac does not list by name, such as an
  unlabelled icon, by finding it on the screen.
- Server: live organizer activity events and persisted run summary in `UserProfile` (`profile_curation` migration `0137`).
- Server: every model call records the OpenRouter provider that served it,
  in the database and in the log with its chat and turn.
- Server: each user can set how calls to the chat model pick among
  OpenRouter's providers: zero data retention, allowed quantizations, sort,
  fallbacks, and preferred, allowed and ignored providers. Until they do,
  the server's routing applies as before.
- Server: a routine's name can be suggested on request from its task.
- Server: provider routing is saved per model for every job, not only the
  chat: live voice, background work (memory keeper, event triage, chat
  reviews) and memory search each follow the routing of the model they run
  on.
- Server: the owner can pick the model background work runs on.
- Server: every model call, live, background and memory search included,
  keeps the host that served it, and usage shows the hosts of the last 24
  hours per model.
- Server: the assistant can run interactive commands, such as a CLI login,
  on the server or the Mac: they keep running with their input open, it
  reads their output and types answers, and they stop when left alone for
  10 minutes or when the turn is stopped.
- Server: when such a command asks for a password, code or key, the
  assistant shows a secret card instead of asking you to paste it in the
  chat. What you type goes straight to the command's input with echo off; the
  assistant only learns that it was entered and its length.
- Server: Always on a secret's card now allows it for good on its hosts, in
  every chat, routine and agent, instead of only the chat it was asked in.
  This chat still keeps it to the chat, and Allow runs that one command.
- Server: routines and agents can run commands with a secret the user
  allowed with Always; one not allowed yet is refused instead of asking.
- Server: commands on the Mac can use saved secrets too. They reach the
  server's secrets proxy through the desktop link, so real values stay on
  the server, with the same card on first use, allowed hosts and hidden
  output as commands on the server.
- Server: secrets saved in Settings > Secrets can be used by the assistant's
  commands on the server by name. A command gets a placeholder, and Thingy's
  proxy puts the real value in only for HTTPS requests to the hosts you
  allowed; any other host is refused. The first use of a secret in a chat
  asks you first.
- Server: `docker compose up -d` at the repository root runs your own server
  for one owner, with Postgres; `thingy-server link` prints the address to
  paste into the app.
- Server: Thingy can run shell commands on its own server, in normal chats, voice and
  live mode, whether or not a Mac is connected. Commands can install software and keep
  services running, and a headless browser (agent-browser) is installed for it to use.
  Files kept under the server's workspace survive updates.
- Server: the assistant can show emails and files kept in a chat as a card
  you click to open, instead of pasting or summarizing them. Apps without
  the card see a short list of what was shown.
- Server: the assistant can split a big job into agents that run at the same
  time, such as going through many emails, folders or sites, and answers from
  their reports. Agents use the same apps and tools, an action that asks still
  asks you first, and stopping the reply stops them.
- Server: a message sent while a reply runs goes into that reply. The
  assistant reads it once the tool calls running now finish, and the chat
  keeps it as your message in order.
- Server: chats keep what each tool call was called with, so the apps can
  show it under the step.
- Server: a thinking level the app fixed for a chat is used for its turns
  on Auto's model, instead of Auto's thinking pick. Older apps keep Auto.
- Server: the assistant can send you any file or picture it can get: a screenshot or
  file a connected app returned, a Mac screenshot, a file on the server, a web file,
  bytes it has, or a file on your Mac, shown in the chat like other attachments.
- Server: a reply tells the apps when it summarizes a long chat before it goes on, so they can show it instead of a long wait.
- Server: a message sent into a running reply can be taken back until the
  reply reads it.
- Server: counts each chat's model calls, tokens and cost per turn, and its
  compaction and titles apart, and answers the new GetUsageDetails request
  with them and the key's spending today, this week and this month.
- Server: each user can pick the languages they speak to Thingy. Live mode,
  dictation and voice notes then listen for those alone (one picked language
  is the only one heard), and replies follow them. Automatic, from the
  user's memories, stays the default.

### Changed

- Server: the assistant uses a browser only as a last resort. It tries your connected apps and
  MCP servers first, then web search and page reading.
- Server: `image_locate` now defaults to a fast, cheap high-resolution vision model for the connected provider (such as `gpt-6-luna` on ChatGPT and OpenRouter) and is available to spawned sub-agents.
- Server: linked sites' icons are fetched by the server and kept for 7 days, until a restart.
- Server: Photo Studio image edits save in place as version chains (`v1` -> `v2`) without adding chat turns or locking the chat session, so multiple photos can edit concurrently while a chat turn runs.
- Server: the assistant's instructions for interface blocks are generated from
  the computer app's component library, and now cover state, built-in
  functions, links, tabs and buttons that open a web page.
- Server: the assistant calls itself Thingy, and answers `@thingy` in a group.
- Server: the program is `thingy-server`, and every `BEEP_` environment
  variable now starts with `THINGY_`. The Docker image, the Compose project, the container user and
  the config folder `/etc/thingy` are renamed with them.
- Server: only apps built as Thingy can connect to it.
- Server: spoken turns run on a fast model with low thinking
  (`[voice] turn_model` and `turn_thinking`), whatever model the user
  picked.
- Server: with an ElevenLabs key, live replies and voice notes are spoken
  by ElevenLabs Flash (`[voice] elevenlabs_speech_model` and
  `elevenlabs_voice`).
- Server: approval cards say which item each field belongs to, and a tool
  call that takes a list of objects shows how many it has and each object as
  its own item instead of raw text. Older apps still show every field in one
  list.
- Server: memories are tidied (merged, rewritten and the profile picked)
  every 12 hours instead of every hour. Filing memories into categories and
  deleting ended ones still happen hourly.
- Server: every message runs on the server's configured model and thinking
  level, with Auto thinking wherever the server sets it up. Model, thinking
  and Auto choices saved or sent by older apps are ignored, and those apps no
  longer show a model picker.
- Server: replies to spoken messages are one short line with no narration of each step, and driving the Mac by voice works without commentary in fewer steps.
- Server: the assistant opens a web page on the Mac by its address, such as a site's notifications page, instead of clicking through or typing in the address bar.
- Server: Thingy uses the Mac (clicking, typing, keys, opening apps and Chrome
  pages) without asking for approval first, unless the user sets the Mac's
  actions to ask. It still asks in the chat before sending, posting, paying,
  buying, deleting anything or entering a password.
- Server: ElevenLabs live dictation settles words after the pause the app
  says it sends on, or after `elevenlabs_silence_secs` in `[voice]` (1.0)
  for apps that do not say.
- Server: the assistant answers shorter and friendlier, and no longer narrates its steps
  before using tools.
- Server: a reply the model provider turned down says why in plain words: out of model credits (with where to add them), a rejected API key, or rate limiting.
- Server: a click that only changes the screen's pixels counts as a change,
  rather than a click that missed.
- Server: Thingy can recall related facts about the same person, place or project even when your question uses different words.
- Server: Thingy can add confirmed details and link related facts as it learns from a chat. Earlier wording stays in memory history.
- Server: custom MCP tool calls time out after 30 seconds.
- Server: commands now run on Ubuntu 26.04 LTS in the server container.
- Server: every routine now has its own dedicated chat, even when created from
  another chat, and keeps all of its runs in that single chat.
- Server: updated the assistant formatting prompt to prefer inline `mermaid`, `svg`, and `3d` blocks instead of ASCII art diagrams.
- Server: the memory keeper now skips ephemeral UI actions (opening apps, browsers, tabs, or URLs) and recovered retries while continuing to remember facts, preferences, plans, decisions, useful findings, and actions with lasting outcomes.
- Server: routines and reminders created by the assistant inside a chat attach to that chat by default (`chat: "current"`), while unrelated standalone routines can still use their own dedicated chat (`chat: "new"`).
- Server: routines running inside an already-titled chat keep the chat's existing title.
- Server: inbound webhooks with instructions (`prompt`), a target `chat_id`, or
  a bound bot now wake immediately on arrival instead of waiting for 90s event
  batching and triage.
- Server: added Standard Webhooks / Svix (`webhook-signature`) verification on
  `POST /webhooks/{token}` and prompt guidance for pairing `create_webhook`
  with connected MCP servers' webhook-registration tools.
- Server: removed the server-wide `composio_key` setting; each user configures their own Composio Platform API key.
- Server: scheduled routines can now run commands and read files on a linked Mac when Mac command access is enabled (screen control remains interactive-only).
- Server: moved OpenUI instructions out of the default system prompt into a read-only built-in `openui` skill loaded on demand on desktop.
- Server: each job in Settings > Models (Chat, Sub-agents, Routines, Memory
  keeper, reviewers, Event triage, Small helpers) now has an independent model
  and thinking pick that falls back to the server default instead of following
  another job's pick.
- Server: removed Auto thinking routing; chats default to the configured Chat thinking level, and the default decision model is now `google/gemini-decision-2`.
- Server: a routine running on an existing chat now keeps the prior conversation and appends a summary of the routine run and its result to the chat context for follow-up turns.
- Server: OpenRouter configured in `config.toml` can now be disconnected by the owner (persisting a disabled override across restarts) and re-authenticated via OAuth.
- The assistant and its agents know better how to use your saved secrets, and it points you to Settings > Secrets when a command needs a key it cannot get.
- Saved dashboards now live in folders on the server, so Thingy can edit their files in
  place. The ones you already have move there when the server starts.
- Voice notes and live replies speak with Eleven v4 Turbo unless the config
  names a model or a voice, which keeps working as before.
- You can save any number of dashboards. The limit of 50 is gone.
- Server: live voice input through Mistral now uses Voxtral Mini Transcribe Realtime
  3.1.
- Server: Thingy now keeps memories only from turns that look worth remembering, and
  still reads the others before it summarizes them.
- Server: A long chat is summarized after a turn or just before the next one, no longer
  after fifteen quiet minutes.
- Server: A new or edited memory is linked to people and topics once, right after it is
  written.
- Server: Task logs are merged into summaries once a day, and the profile is organized
  only after memories change.
- Server: Thingy no longer reads finished chats to report its own failures.
- Chats with nothing new for 72 hours are archived. Pinned and unread chats, chats with a routine, and chats still running or waiting for your approval stay.
- Conversations and agents have no time or step limit. A reply runs until it finishes or you stop it.
- Server: Thingy can use every tool of a connected app, such as all of Slack's, instead of a
  short list. Tools it does not know ask first unless they only read.
- Server: Thingy knows the names of all your skills and looks up when each one applies.
  Before, it saw only the 30 used last.
- Server: There is no longer a limit on how many skills, custom bots, MCP servers,
  Fastmail accounts or voice notes you have or send, on calls to the servers you add, or
  on the length of a message.
- The evening digest is not sent when no unread mail waits.
- New mail and other app events get one small check before an agent reads them,
  so newsletters and routine notices no longer start one.
- The profile is rebuilt after five changes to what Thingy knows, or after a
  week with fewer, instead of after every one.
- A chat is read for memories once, not a second time after it goes quiet.
- Learning from mail and Slack, and tidying memories, run on the Background
  model picked in Settings.
- Server: refresh Composio and custom MCP server tool lists automatically every 24 hours, and report tool counts for connected apps.
- New mail in a thread Thingy already told you about continues in the same
  chat instead of starting another one. When there is nothing worth telling
  you, that chat stays as it was.
- Server: Thingy's browser on the server now runs on Lightpanda, which uses much less
  memory. Chrome is still there for screenshots and for pages Lightpanda cannot open.
- Server: when a chat's model cannot run because OpenRouter is turned off for
  chat, or because its provider is not connected, the failed turn says so and
  what to do. Other model failures name the model picked in the chat's menu.
- Server: when macOS denies a command on your Mac, the assistant names the switch to turn on in System Settings.
- Server: the assistant is told to read web pages with its page reader instead of `curl` in a
  command, which many sites block.
- Voice notes and other recordings go to ElevenLabs first when the server has
  its key, before Mistral, unless you picked a model in Settings.
- Desktop and phone: Thingy reads its long guides for 3D scenes, webhooks and macOS
  permissions only when a task needs them, so each message carries less text.
- Routines and reminders now know the chat they belong to and what they found last time, so they can say what changed.
- A routine set up in a chat always posts there. Start a new chat to keep one separate.
- Server: Thingy's own tools are named by family, such as `mcp_add`, `bot_create` and
  `webhook_list`. Chats and approvals from before the change keep working.
- Server: it stays signed in to Cloudflare until you sign out or Cloudflare
  ends it after 30 days, and starts a stopped address again without a sign-in.
- Server: when the assistant needs your location, it points to the Allow
  location button in the chat instead of the settings.
- Server: scripts the assistant runs can call its other tools, so work of many
  steps takes fewer model calls and fewer tokens. A call that needs your
  approval shows its card, and the script waits for your answer.
- The suggestions on a new chat stay the same for 24 hours, or until you send
  one of them. An event ending, an action in your apps or a trip to another
  city no longer replaces them.
- Server: each chat has its own page in Thingy's browser, so two chats can browse at once.
  Sign-ins are shared by all of them.
- Server: the live pictures of Thingy's browser are sharper, at about the same size.
- A long reply opens with the answer in two or three sentences.
- Server: the assistant's browser uses about a third less memory, and you stay signed in to
  your sites.
- The assistant saves something that happened to you as an event on its own
  day, and recalls it when it matters. It no longer goes into the summary of
  what Thingy did.
- Server: a webhook the assistant creates in a chat now delivers to that chat,
  unless you ask for another chat or for a new chat per delivery. The approval
  card shows where deliveries go.
- Server: ask in a chat to point an existing webhook at it.
- Server: approval cards no longer warn that Thingy does not know a tool. They
  still ask first, and still warn about calls that send, delete or overwrite.
- Drawings in a reply are clearer: they use your theme's colors, larger labels
  and a simpler layout.
- The assistant's browser looks more like an ordinary Chrome to websites, so
  fewer of them block it or ask it to prove it is not a bot.
- The assistant's browser hides one more sign that a program runs it, also in
  the windows a page opens, so fewer websites should block it.
- Server: Thingy finds out how an MCP server signs in when you add it, also for
  servers such as AWS that list their tools to anyone and refuse only the calls.
- Server: when the assistant adds an MCP server that has a sign-in, it opens in
  the browser on your Mac and the assistant confirms once you are done. Before,
  it gave you a link and you had to ask whether it worked. Asking for the same
  server again opens a sign-in you did not finish.
- Pictures and files can be sent without any words. A chat that has only those
  is named after the whole chat.
- Server: the tools of every connected app and MCP server load only when a
  chat needs them, even for an app with few tools, so messages use fewer
  tokens.
- Server: Thingy keeps the MCP servers it writes clean. It leaves no old copies,
  test files or unused code behind.
- Server: Thingy draws charts and stock prices as interface blocks in its
  reply, on the computer and the phone. Apps from before this need an update
  to show them.
- Server: Thingy shows products, places, films, books and events as cards in
  its reply's interface blocks, on the computer and the phone. Apps from
  before this need an update to show them.
- Server: removed the system prompt reply-length limit and added a Markdown and UI shortcuts guide covering tables, `###` item dropdowns, `##` paginated sections, `openui` blocks and copyable blockquotes.
- Server: pinned chats keep a saved per-user order instead of sorting by
  recent activity, and support reordering across linked devices.
- Server: phone turns and place routines can use a connected Mac's tools,
  browser sign-in, secret prompts, and desktop UI skills whenever the Mac is
  online.
- Server: problem reports open GitHub issues in Thingy's own repository.
- Server: the assistant uses its built-in browser tools and can no longer run
  `agent-browser` directly through shell commands.
- Server: supported ChatGPT and OpenAI models can find tools by app or MCP
  server during a reply.
- Server: memory learning now keeps one self-contained card per subject and folds new details into existing memories instead of splitting compound facts into separate fragments.
- Server: Crop edits keep the original dimensions of photos up to 32 megapixels, with a maximum of 8192 pixels per side. Only the marked areas are replaced.
- Server: attached chat pictures keep their original JPEG, PNG or WebP bytes in
  the chat up to 16 MiB of image data URIs per message (up to 8192 pixels per
  side and 32 Mi pixels per image), while the chat and vision models read
  upright previews bounded to 2048 pixels and 2 MiB.
- Server: Cropped edits include more surrounding detail when a larger tile fits the photo. The editor uses model size information without changing your output resolution setting.
- Server: chats with routines or inbound webhooks now archive after 72 hours
  idle and restore when a new reply or approval request arrives. Quiet routine
  checks leave archived chats archived.
- Server: inbound webhooks are no longer tied to a chat. Every delivery goes
  through the account events pipeline (deduplicated by delivery id, subject to
  hourly wake limits, and shown by `event_recent`), and deliveries that notify
  you arrive as alerts that open a chat only when you reply.
- Server: routines run on their chat's picked model and thinking level (or the
  Chat default when the chat has no pick), and app events after Event triage run
  on the Event triage model.
- Interactive pages built with commands in `/data/workspace` open automatically in the desktop side panel like inline pages, and chart/page instructions use established CDN plotting libraries and Thingy's theme tokens.
- Server: direct image edits call the chosen image provider without a chat LLM
  turn and report model refusals without saving failed chat messages.
- Desktop and phone: a chat that waits for your password, answer or approval is now marked unread.
- Server: approval card fields that name an ID read as what they name, so
  "Destination id" shows as "Destination".
- Server: when one reply makes many calls of the same app action, such as moving 22 emails, Thingy asks once with a card that lists every email, and Allow, Deny or Always allow covers them all. Allowed calls run together, a few at a time, rather than one after another. Cards for moving mail show the folder it goes to.
- Server: a live-mode task on the Mac reads what the user says while it works before its next step, and drops the steps it wrote before that, so a spoken correction changes course mid-task.
- Server: auto-compact accepts any share of the window from 10 to 100% and any cap from 8K to 10M tokens, not only the quick picks.
- Server: a long turn compacts at the same point as after it (by default 80%
  of the window, at most 250K tokens), not only once the window is nearly full.
- Server: chats compact at half the model's context window, with no fixed cap
  in tokens, unless you picked another share or cap in Settings. ChatGPT models
  use the full context window OpenAI allows.
- Server: quick-answer chips for replies ending in a question are now gated by the decision model so open-ended questions skip chip generation.
- Server: MCP servers that publish instructions now load on demand so unused server instructions stay out of context; loaded instructions are formatted as sanitized `<mcp_instructions>` blocks with real newlines preserved.
- Server: a message sent while an agent's approval card waits denies that card, and any
  other waiting with it, and goes into the reply. The assistant is told the user did not
  allow the action and sent a new message instead.
- Server: commands and files work on a device. `run_command`, `read_file` and `send_file`
  take an optional device: left out, it is the machine Thingy's server runs on (the Mac
  itself in local mode); the user's Mac goes by its own name or "mac". The separate Mac and
  server command, save and Homebrew tools are gone; a Homebrew install on the Mac still asks
  first, and every save on the Mac still asks.
- Server: `send_file` sends any file to the user, or saves it on a device, from the chat, a
  device, a link, base64 or a Fastmail attachment.
- Server: group chats are gone. Apps that still ask for groups get an empty
  list, and creating, joining or posting to a group says group chats were
  removed. Reminders set in a group no longer go off.
- Server: recall, duplicate and related-memory thresholds are per model, so
  a model that scores higher does not flood recall or merge distinct facts.
- Server: a link you send that is open in your Chrome is read from Chrome
  right away, so questions about a shop page, a single-page app or a page
  behind your login get answered from what you see, much sooner.
- Server: the assistant reads pages from Chrome before scraping them, and
  fetches all the pages it needs at once.
- Server: marking mail read or unread, flagging it and changing its labels in
  Fastmail and Gmail runs without asking. Moving mail to another folder,
  archiving, deleting and sending still ask, and a move to the bin or junk
  still warns.
- Server: instruct the assistant to keep 3D scene labels short and limited to key parts.
- Server: a memory the agent corrects or marks no longer true, or that curation tidies away, is kept as history with the reason instead of being deleted. Plans, events, actions and decisions stay after their dates pass.
- Server: memories are no longer shown as chips under the reply; they are stored in the background once the turn ends.
- Server: default Small helpers (chat titles, starter suggestions, follow-up replies and summaries) to `deepseek/deepseek-v4.1-flash-1214` instead of the chat default model.
- Server: a chat is named from the whole conversation one time, when it first goes quiet for
  10 minutes, and then keeps that title instead of getting a new one after each pause.
- Server: a live mode turn that is stopped finishes the Mac step it is on and keeps what it did. The next request knows the turn before it was cut short.
- Server: a live transcription that reaches its length limit ends with the words it heard, so live mode picks up again with no gap.
- Server: in live mode, whether the words you have said so far are a whole
  request for Thingy is judged by your live model instead of a separate one.
- Server: when a live mode task says it is done after acting on the Mac,
  your live model checks the screen first; if it does not look done, Thingy
  carries on instead of claiming the result.
- Server: when another app or window comes to the front while Thingy is
  writing its steps, a step written for the old screen waits until the
  live model has looked at the new one.
- Server: a live mode task paused on the Mac while you use it waits for
  you to say "go on", however long that takes, instead of giving up after
  a minute.
- Server: Thingy only gets the Mac tools you allow in the desktop app, commands and files apart from seeing and controlling the screen, and its instructions describe only those. Apps released before this keep every tool.
- Server: shell commands the assistant runs on the Mac may take up to 15
  minutes unless it asks for less.
- Server: a custom MCP server can be added by any http:// or https:// address, including one on your own network.
- Server: a tool of a server you added runs without asking when the server
  lists it as read only, and stays available when that server is set to read
  only. Every other tool of an added server still asks first.
- Server: an approval for a tool its server lists as destructive says so in
  its first line.
- Server: every tool of a custom MCP server is on until you turn it off, with no cap on how many. Servers whose tools were left off by the old 25-tool cap get all of them back.
- Server: MCP servers started with `npx` or `uvx` on the server move to the
  newest version once a day, unless their version is pinned.
- Server: automatic recall understands days and times named in French,
  German, Italian, Portuguese, Dutch and Catalan as well as English and
  Spanish. Other languages are still recalled by meaning.
- Server: the memory agent now reads the whole new part of each chat itself, every message and every step with its full result and time, instead of a shortened summary, so memories keep the details and the right hour.
- Server: a turn that was stopped or never stored is picked up by the next one in the chat, and a long chat is not shortened before its memories are stored.
- Server: a picked model is tried with a one-token request first, and refused
  with the reason, such as no endpoint matching the privacy settings, when it
  fails.
- Server: switching a model in Settings > Models saves right away instead of
  running a live test call first (use the Test button to check a model).
- Server: a turn is no longer stopped for repeating itself or a tool call; calling the same tool again, such as pressing a key twice, just runs.
- Server: chat sharing was removed. Older apps that share a chat or open a shared link get "Sharing was removed." Existing shared links stop opening.
- When Chrome's Allow JavaScript from Apple Events is off, the assistant tells you once how to turn it on and carries on with clicking and typing instead of waiting.
- Server: agents name machines without apostrophes or symbols, so
  "Alex's Mac Studio" is `alexs-mac-studio` instead of `alex's-mac-studio`.
- Server: approval cards for archiving, binning, labelling or moving mail in
  Gmail and Outlook say what will happen, such as "Archive 2 emails?" or
  "Label this email 'Taxes'?", instead of the tool's name, and drop the raw
  label and folder fields the title already says.
- Server: in live mode Thingy acts on the Mac first (opening the address or app, pressing
  what is listed) and checks the result, rather than taking a screenshot as a first step.
- Server: live mode shows one short result next to the avatar, not each step's line run
  together.
- Server: asked to message someone "like last time", the assistant reads your past chat with
  that person first, asks when the person or message is unclear instead of guessing, and
  shows the exact text of a reworded message.
- Server: the assistant gets one clear explanation of how Thingy works, which tool to use for
  what, and how approvals, secret cards and choice cards look to the user, with only the parts
  for the tools it has in that turn.
- Server: format ChatGPT plan model names into human-readable titles (for example `GPT 6.3 Astra` instead of `GPT-6.3-Astra`).
- Server: Thingy recalls facts from other chats much more often: it takes the closest few memories above a low floor instead of only near-exact matches, and also finds memories by names and exact words.
- Server: what Thingy did for you is kept as a log the memory tool can search, and once a chat is over each task's log becomes one short summary that Thingy recalls instead of every step.
- Server: Thingy no longer generates images, videos or 3D models.
- Server: a skill Thingy learned on its own and nobody used for 30 days is
  switched off, so the list Thingy reads stays short. Skills you asked for,
  installed or edited stay on, and nothing is deleted.
- Server: a chat a routine runs in is named after the routine, and so is a
  chat where the assistant set up or changed a routine (the last one, when
  there are several). Renaming the routine renames those chats. A name you
  typed for a chat is always kept.
- Server: a routine the assistant sets up is named from the start of its
  task instead of showing as "Reminder", and so are such routines made
  before.
- Server: chats are retitled from the whole conversation after 10 minutes
  without changes, instead of 2.
- Server: a routine that watches for one outcome, such as "keep me updated" on an
  application, now carries its end condition, says when it will stop, and ends itself
  once that happens instead of checking forever.
- Server: a routine set up without a name gets a short title made from its
  task, and a new one when its task changes. Names typed by the user are
  never replaced. Routines that were named after the start of their task, or
  "Reminder", get a title once the server starts. When no title can be made,
  the routine keeps the start of its task and is tried again later. Chats
  named after a routine follow its new name.
- Live mode on the Mac: after each step the assistant waits for the screen
  to change, up to 5 seconds for a page to load, and is told what changed
  (the app, the window, the page address, what has focus) or that nothing
  did and why that may be.
- Server: deleting a secret, or a host from it, takes back its Always.
- Server: it runs the assistant only. Projects, the project agent, research,
  branch reviews, machine tools and coding-agent settings are gone; apps that
  still ask for them get an empty list or a refusal.
- Server: every command is now part of `thingy-server`: `admin` maintains a
  running server, `probe` checks one and `models` lists the models it could
  use. `thingy-server --help` lists them all.
- Server: hosted servers can reach IPv6 addresses, so a custom MCP server that listens only on IPv6 can be added.
- Server: the server image now runs the server as root inside its container, so its
  commands can install and run anything there.
- Server: the assistant keeps its replies short, also for research, comparisons and long
  chats, and goes into detail only when asked.
- Server: every routine run now stays in the chat with its separator, tool steps, and output after finishing, including quiet checks that do not send a push notification.
- Server: every server has one owner. Without `[instance]` in the config, the
  first app to connect owns the server and the owner's other devices join it
  with a code; any other key is refused instead of getting its own account.
  Servers that already have an owner keep working unchanged, and an existing
  `[instance]` table or `THINGY_INSTANCE=true` still works.
- Server: website sign-in is gone. A `[login]` table in the config is ignored
  with a warning at startup, and apps that still ask to sign in through a
  website are told it is not available.
- Server: the assistant can show any number of emails and files in one card;
  the limit of 50 is gone.
- Server: when a user pastes an API key or other secret in chat and asks Thingy to use it, Thingy uses it for the task instead of refusing and telling them to revoke it first.
- Server: a watcher set up without an end, such as one on an application or an order, now stops itself once the final outcome arrives (approved, rejected, delivered), instead of running forever.
- Server: Thingy reads from every connected app without asking and asks before
  anything that writes. Marking or labelling Fastmail mail now asks like a
  move does.
- Server: an approval that sends to other people or deletes says so in its
  first line, and a batch shows how many more items it names beyond the ones
  listed.

### Fixed

- Server: fal models show their price in the model picker. The first time the picker loads, some prices can still be missing.
- Server: bulk photo reads and parallel image edits now limit concurrent image decoding and drop older tool-read pictures from active memory instead of running out of memory.
- Server: `image_locate` now refines small targets on high-resolution photos with a second zoomed crop pass, uses low reasoning when the vision model supports it, and applies safety padding to `edit_boxes` so local edits do not clip edges.
- Server: replies resumed after a server restart wait briefly for your linked Mac to reconnect before running, so turns that use your Mac keep working.
- Server: runaway commands, browser sessions, and custom MCP servers are stopped first when the server container runs low on memory, instead of crashing the server.
- Server: full-frame region-locked image edits on large photos compress oversized outgoing reference copies so image providers do not fail with payload size errors while keeping untouched pixels locked to the original file.
- The details of a video, picture or audio step now show which model and provider made it, also when the assistant named none.
- Server: Connect on Fastmail opens its sign-in page again. Fastmail refused
  the sign-in request Thingy sent, so Connect did nothing.
- Server: getting to know you from mail and calendars no longer starts over after a restart; a read that stops is tried again a day later, and notes are condensed into memories once.
- Server: getting to know you from a calendar no longer fails with every batch empty, and a long list of facts that gets cut off keeps the facts that arrived whole.
- Server: live transcription expects the languages you speak, and drops words heard in a near-silent room or written in a script none of your languages use, instead of sending them as a message.
- Server: a proxied, basic auth, custom header or stdio MCP call that loses its connection is no longer replayed automatically.
- Server: Stripe and other MCP servers that require an older protocol can connect after sign-in.
- Server: recurring routines (including the evening mail digest) now drop prior run context on each trigger and bound digest unread lookback to the previous run instead of re-flagging older mail.
- Server: replacing an old message in a long, summarized chat now also makes Thingy forget the later messages that were removed with it.
- Server: recommendation cards without a picture now show the link preview image of their page.
- Server: A turn that stopped before the model answered no longer makes the chat forget
  how long it is.
- Links, lists and headings that apps return as HTML now reach the assistant as Markdown.
- Server: News from connected apps is no longer dropped after 200 items in an hour.
- Server: Lists of routines, places and standing permissions no longer leave out the
  oldest ones, and those routines run.
- Server: A tool from a server you added is no longer left out when its description of
  its fields is large. Thingy shortens that description and keeps the tool.
- Server: A routine waits until its chat is free. Before, it was skipped after 16 minutes.
- Server: A message is no longer refused as busy when 16 chats are already running.
- Calendar changes, upcoming events and other app triggers reach Thingy again.
- A chat title, routine name or profile that could not be made is tried again
  after longer and longer waits, instead of every few seconds or minutes.
- Hourly limits on background agents no longer start over when the server
  restarts.
- A webhook tied to a chat no longer deletes that chat, or moves it out of the
  chat list, when a delivery comes in.
- Server: an `embedding_model` whose provider is not connected gives way to one
  that is, instead of stopping the server from starting.
- Server: a reply the server was writing when it crashed or was killed picks up
  again when the server is back, instead of staying cut off. So does a reply
  cut off by a second restart, or by one that took more than 30 minutes. A
  reply that keeps getting cut off stops after three tries in a row.
- Server: a routine that waited for your Mac no longer starts on it before the
  Mac has said whether it allows commands.
- Server: an action you allowed and then stopped while it ran keeps its result in the chat.
  Thingy no longer reads it as one you did not allow.
- Server: the assistant knows which places its map shows and how far they are.
  When it does not know where you are, it says how to turn on Share location
  instead of claiming a map.
- Server: a chat's usage includes the agents its turns start.
- Server: an agent's card no longer runs out of time while it waits for you.
- Server: a finished agent that wrote long scripts keeps its calls, which used
  to disappear from its list.
- An MCP server with hundreds of tools no longer makes the server run out of
  memory and restart in the middle of a reply.
- Server: the assistant's browser still takes clicks and keys after you sign in
  with a password that Chrome knows from a breach.
- Server: the map under a reply no longer shows a different place with a
  similar name when the one you asked about is not in the map data. The
  assistant looks for its coordinates on the web, or answers without a map.
- Server: the assistant sees HEIC photos, such as those iPhones take, and the
  chat shows them as pictures. Before, it asked for a screenshot instead.
- Server: the assistant sees the real links in Gmail messages, unsubscribe
  links included, instead of `***REDACTED***`.
- Server: long links in emails and other app pages reach the assistant whole.
  They were cut across lines before.
- Server: the assistant sees each link's address next to its words, so a long
  email that is cut short keeps the links it shows.
- Server: the card for a change to a webhook shows its new instructions.
- Server: when the assistant's browser or a page in it crashes, the page opens again. Before,
  its last picture stayed and took no clicks.
- Server: a page that asks "Are you sure?" in the assistant's browser no longer stops taking
  clicks while you have it: the question shows beside the chat.
- The assistant finds past plans, such as an appointment, by topic and by the
  day they were on. They are no longer tidied away once they are over.
- Memories learned from email and Slack carry the date of the message, not the
  day it was read.
- Correcting a memory in a chat keeps its earlier version.
- A page that stops responding in Thingy's browser is closed within about 30 seconds, and Thingy
  goes on instead of waiting a minute for each step. Sign-ins stay.
- A page that waits in a dialog nobody can see goes on, as if the dialog was dismissed.
- Server: the assistant no longer looks for a tool that was removed when it loads an app's tools.
- Server: an MCP server set to OAuth sign-in opens that sign-in instead of
  connecting without it.
- Server: cleaning up memories reaches every memory in turn, not only the
  newest 200, so old duplicates are merged too.
- Server: memories past the first 10,000 are listed, filed and cleaned up
  like the rest.
- Server: webhook turns can use tools on added MCP servers marked read-only.
- Server: webhook calls aimed at a busy chat wait their turn instead of being
  dropped.
- Server: adding an MCP server that offers OAuth starts sign-in even if it lists public tools.
  Thingy tries `127.0.0.1`, then `localhost`, then `thingy://oauth`. If all fail, the
  app shows an error.
- Server: automatic memory recall now raises the default similarity floor, requires keyword and entity-graph matches to clear vector thresholds, skips broad hub entities, caps carried-over memories per chat, and records only each turn's newly recalled memories on that reply.
- Server: edited picture file names now use the requested change instead of `use-image-1-as-the-base` grounding text.
- Server: edited pictures keep their original encoding (`JPEG`, `PNG`, `WebP`
  or `GIF`) instead of turning JPEG photos into oversized 32-bit PNG files.
- The assistant no longer offers video with only an OpenAI or Z.ai key, or picture editing on Z.ai.
- Server: edited JPEG photos preserve the original quantization tables, chroma
  subsampling, progressive mode, ICC color profile and EXIF metadata, and
  splice locked pixels in native YCbCr.
- Server: Venice chat, image, edit and video models display their human-readable `model_spec.name` labels instead of raw model slugs, and offline Venice models are omitted.
- Server: image edits on photos larger than 16 megapixels scale input references within provider pixel limits while keeping full-resolution output when unmarked pixels are locked.
- Thingy no longer sets a one-time reminder for a time less than 10 seconds away. It picks a later time or does the task now.
- Server: an approval card for a batch, such as moving emails to the bin,
  lists every item the call names, up to 100, so the user can page through
  all of them. Items the chat has not shown are read back several at a time,
  and one that cannot be read is still listed instead of dropped.
- Server: replying with a follow-up message while an approval card is waiting steers the assistant instead of telling it the action was refused and must not be retried.
- Server: a site that blocks automated reading, such as a property portal behind an
  anti-bot check, is now named as blocked instead of reported as a vague failure, and the
  assistant opens it in the user's Chrome when the desktop app is connected.
- Server: an approval card saved before emails could be opened, such as one
  still waiting through an update, now opens its emails too, and its
  "Destination id" reads "Destination".
- Server: a first message that was stopped or failed before Thingy answered, such as a stray word live mode heard, no longer leaves an empty titled chat behind.
- Server: chat titles stay in the language and script the user wrote in, and a chat that is only a greeting keeps the user's own words as its title.
- Server: Settings > Usage by provider shows calls on a ChatGPT plan as ChatGPT
  instead of "Provider not reported", past calls included.
- Server: live mode opens a website by its address instead of typing it into the address bar.
- Server: live mode no longer says it scrolled when the page did not move.
- Server: a long reply that had to compact its chat partway no longer stops
  after a tool call.
- Server: in live mode, "this" or "the" tweet, post, email or message means
  the one most in view, and its own buttons are used instead of searching
  the page.
- Server: answering an approval card at the same moment as sending a new message no longer
  lets both apply; one of them wins and the other is refused.
- Server: in live mode on the Mac, Thingy no longer shows the model's raw tool-call markup as its reply; a step written that way runs as the step it names.
- Server: Fastmail connects again. Its MCP server answers with a protocol
  version the server did not know, and connecting failed after sign-in.
- Server: a file kept from an app, such as an email attachment named by an ID, is saved with the extension of its type.
- Server: Web search uses the shared Firecrawl key only when you have no personal key. Errors identify which key Firecrawl rejected.
- Server: an MCP server's icon shows when its site blocks other apps from loading
  the image, as Tractive does.
- Server: a message that names a day impossibly far back, such as "9999999999
  days ago", gets a reply instead of leaving the chat stuck.
- Server: a one-time reminder that comes up while the server restarts, or that
  waits for its busy chat then, runs after the restart instead of being lost.
- Server: Fastmail and other OAuth MCP apps keep their authorization server
  issuer when saved and refreshed, so token refresh no longer disconnects them.
- Server: OpenAI GPT models through OpenRouter now use the Responses API with reasoning summaries enabled so thinking traces appear in chats.
- Server: an update no longer cuts off a long reply or routine. The server
  stops taking new messages, which the apps send again once it is back, and
  lets running work finish for up to 10 minutes (`drain_secs`).
- Server: a chat reply an update did cut off carries on by itself when the
  server is back, from where it stopped, without running again the actions it
  already took.
- Server: in live mode, the next request sees what the last one did on the Mac, so "again" or "the other one" follow it. A request said after stopping one knows what that one asked.
- Server: live mode keeps a short, softly spoken first phrase instead of
  dropping it as a quiet room, so the first words show as soon as they are
  said.
- Server: live mode hears words said softly into a Bluetooth headset
  instead of dropping them as a quiet room.
- Server: in live talk, each turn starts fresh on the Mac, so working in the background acts on
  the app you mean now rather than the one an earlier turn used. A Stop on the Mac ends that
  turn's work, and the next request can use the Mac again.
- Server: in live mode Thingy never quits an app or closes a whole window (cmd+q, cmd+shift+w, cmd+option+w) unless you said quit or close the window, and closes one tab only when it is the one you named.
- Server: a short "close it" right after Thingy closed something makes it ask which one instead of closing another tab.
- Server: live mode remembers what it did on the Mac, so it owns up to a tab it closed instead of saying nothing changed, and a turn whose Mac connection drops ends without claiming a result it could not check.
- Server: the assistant no longer says it cannot list folders or handle files
  on your Mac.
- Server: MCP server sign-ins come back to the address the app listens on
  instead of a website that no longer exists. Older apps get a
  `thingy://oauth` link instead.
- Server: when the user says they are somewhere for a while, such as away for the holidays, Thingy keeps
  that as a dated memory, replaces any memory saying where they are or are not, and puts it first in
  every chat until it ends, where it wins over the general facts it contradicts.
- Server: memories that say the same thing in other words, such as one address learned from several
  emails, are merged into one, keeping the others as its history, and email no longer stores a fact a
  memory already states.
- Server: a corrected memory, such as a meeting moved to a new time, replaces the old one instead of
  being kept beside it.
- Live mode: "open the tweet" clicks the post's text rather than its author or time, and
  Thingy checks the post opened before saying it did.
- Server: approval cards for changing Outlook emails say what will happen, such as
  "Mark 3 emails as important?", and list each email's subject and sender instead of its ID.
  Cards for other Gmail and Outlook tools that act on an email name it too.
- Server: approval cards for archiving, deleting or moving Fastmail emails say so, such as
  "Archive 2 emails?", instead of "update email?".
- Server: an approval card for Outlook emails found through a search shows each email's
  subject and sender instead of a snippet of its body.
- Server: when a card cannot read an email, the server log now says why, with the
  provider's status and message.
- Server: a Mac action in a chat waits for as long as the user has taken over
  the mouse or keyboard, instead of failing after about a minute.
- Server: in live mode a step whose button changed or moved since Thingy saw it is refused
  instead of clicking the wrong thing.
- Server: live mode closes a tab only when a browser is in front, and says
  so when the tab did not close.
- Server: in live mode, "close this tab" closes the front tab again, even when the request
  starts with "No," or the last request also closed one.
- Server: live mode shows one short result instead of every draft line it wrote run
  together.
- Server: live mode no longer gives up after a few attempts with "Thingy could not finish
  this"; it keeps going until it is done or you stop it.
- Server: live mode finds a post by an author whose name speech misheard, such as "Marla"
  for "Marlowe", together with that post's Like control.
- Server: live mode looks at the screen and asks which post you mean before liking "this
  tweet" when several are in view, and no longer reports a click as having changed a Like
  box it never touched.
- Server: live mode brings back a browser that is already open instead of opening the
  site again.
- Server: increased the profile curator's token budget, compacted its prompt, stopped marking failed empty runs as curated, and stopped dumping discarded raw memories back into a curated profile.
- Server: prompt caching now keeps each chat and background agent on its own
  cache session and sticky turn route instead of sharing one key across the
  server.
- Server: with no Mac linked, the assistant is still told how to run commands and move files
  on the server, and tool descriptions no longer mention a Mac that is not there.
- Server: the assistant no longer asks for a time zone the app already gave it, and is no
  longer pointed at web tools it does not have.
- Server: a message sent into a reply right after an approval was answered,
  or while the reply was still starting, is read at its next step instead of
  being turned away.
- Server: an email whose HTML part comes back empty opens with its text instead of a blank page.
- Server: a message that names a day, such as "summarize my messages from today", no longer pulls in unrelated memories from that day; only a question about what happened does, and only a few.
- Server: Thingy no longer recalls memories it learned in the same chat while the chat still shows them.
- Server: live mode answers in the language you spoke, not the language of the page it is looking at.
- Server: stopping or shutting down a run closes steering at once so prompts waiting to steer into it fall back to the next message immediately.
- Server: a prompt is saved the moment it is sent, and each step of a turn as it finishes, so a server or database that dies mid-turn no longer loses them. On the next start the turn shows with its saved steps as cut off by a restart.
- Live mode on the Mac: when Return in the browser's address bar opens no
  page, the assistant presses Return again, then opens the address itself,
  instead of stopping.
- Server: Python 3.13 and later accept the secrets proxy's certificates, so
  Python commands can use secrets.
- Server: "Allow in this chat" on a card that saves a file on the Mac lets the
  chat's later saves run without asking, and "Always allow this tool" does the
  same in every chat. Before, each save asked again.
- Server: a terminal shows what is typed again when typing a secret into it was
  cancelled.
- Server: an app tool that returns a large picture, such as a phone
  screenshot, no longer fails. The assistant sees a smaller copy and can
  still send you the full picture.
- Server: a PDF or other file from an app tool that is too big for the
  assistant to read is kept, so the assistant can send it to you instead of
  the call failing.
- Server: a prompt stopped before the assistant started stays in the chat
  with a Stopped note instead of disappearing.
- Server: Telegram and every other MCP server that runs as a process now stops
  after 5 minutes without use, and starts again on the next call.
- Server: memory tidying and curation no longer fail when the model's reply comes back empty, cut off or wrapped in text; the answer gets more room and an unreadable one is asked for again.
- Server: a turn whose command output held a NUL byte, such as a binary file
  read on the Mac, is saved instead of failing and losing every step.
- Server: a step that cannot be saved is kept without its output, and the
  rest of the turn is saved with it.
- Server: a reply that summarizes a long chat has as long as a tool call to finish the summary before it counts as stalled.
- Server: fixed system prompt filtering that stripped the `mermaid`, `svg`, and `3d` inline visual instructions, and added an animated `3d` JSON example plus guidance against `.html` file workarounds.
- Server: in live mode, asking Thingy to organize mail, change calendar events or use a
  connected app such as Fastmail now hands the request to the assistant and its connected
  apps instead of operating the app on your Mac's screen, also when the app is open there or
  when you follow up with "use the tools" or "use the MCP".
- Server: prevented unlinked browser WebSocket connections from auto-claiming an unowned server.

### Security

- Server: the config, workspace and other data in `/data` are closed to other
  users of the container when the server starts.
- Server: publishing on your Cloudflare domain opens only webhooks to the
  internet, not the app. An address published before this stops until you
  publish it again.
- Server: what an outside event starts, such as an incoming email, no longer saves memories, skills, habits, places,
  documents or dashboards by itself, and uses nothing on your phone. A routine of yours that does so on an event, or
  that ends itself on one, now asks you first. So does a routine at its time in a chat where an event left something.
- Server: when a model gives two calls the same ID, your yes to one of them no longer allows the other.
- Server: people you invite cannot run commands, programs or the browser on the server's computer.
- Server: Thingy never reads your passwords, SSH or cloud keys, keychain or browser cookies on the Mac, and never changes its own settings there; such commands and typing are refused. Shell commands otherwise still run without asking.
- Server: a click or key on the Mac that deletes for good, pays, sends money or erases (such as "Delete account", "Pay now", "Empty Trash", Command-Shift-Delete) now asks on the approval card first, even in a task already allowed to use the Mac. In live mode such a step goes to the full assistant, which asks.
- Server: a secret typed into a running command is hidden from the moment
  typing starts, so the assistant cannot read it if the command prints it back
  at once.
- Server: voice turns, image descriptions and other requests on models the
  config does not route now keep to zero data retention and no data
  collection, as chat turns already did.
- Server: a secret typed into a card is never stored in the chat, logs or
  reports, and is hidden as [secret] (also in base64, hex and URL encoding)
  from every command and tool output of that chat while its command runs.
- Server: a saved secret's value never reaches the assistant. It is sealed
  at rest, and if it ever shows up in a tool's output it is hidden as
  `[SECRET:NAME]`.
- Server: approval cards show a web link as its host and path only, so a
  download link's signature or token no longer appears on the card.
- Server: a tool Thingy does not know, in a connected app or Fastmail, is treated
  as a write: it asks first and is left out of read only apps and of turns on
  untrusted text.

### Performance

- Server: compact 480 px JPEG picture thumbnails are served directly so multi-photo albums and Image Studio strips load in kilobytes instead of downloading full-resolution originals.
- Server: background memory passes answer without thinking, and stop for an hour when the model provider refuses the key or is out of credit.
- Server: built-in tools (memory, chat search and read, web search, skills, routines, bots, habits, places, location, and decision) now return compact Markdown instead of JSON, reducing token usage and making tool step details easier to read.
- Server: Phones can request a page of chat history and skip unchanged turns when they reconnect.
- Server: The server makes fewer model calls in the background.
- Server: the phone app can ask for fewer turns when it opens a chat, so it opens faster.
- Server: apps and MCP servers with many tools, Fastmail included, cost fewer
  tokens. The assistant finds the few tools it needs instead of loading all of
  them, also in agents and custom bots. Recent Claude and GPT models keep most
  of their prompt cache when a tool loads.
- Syncing chats sends less data: updated apps get what a tool returned only
  when you open its step.
- What updated apps and the server send each other is compressed with zstd, over
  HTTP and iroh. The web app gets compressed replies too.
- Server: each model call is smaller, as the tools that set up webhooks, app triggers, places,
  bots, MCP servers and dashboards load only when a chat needs them.
- Server: background memory work reads only the memories it needs.
- Server: spoken languages and custom instructions move out of the system
  prompt into deduplicated turn context so chats share the system prompt cache
  and Settings edits keep existing chat prefixes cached.
- Server: `tool_search` instructions document `select:a,b` batching so known
  tools load in one call.
- Server: routine looks at your Mac's screen are sent at a smaller size,
  1024 pixels, and only looks for something in particular use 1280 pixels.
- Server: chats on a ChatGPT plan share one prompt cache, as OpenRouter chats
  already did, so long chats use less of the plan and answer sooner.
- Server: end-of-turn follow-up scoring and chip generation now run concurrently with related-memory lookup and memory scoring, reducing post-reply latency.
- Server: deduplicate unchanged developer context sections across turns and reset them cleanly after compaction to keep prompt caches warm and avoid repeating context blocks.
- Server: one-step live requests on the Mac, such as "click Compose", act
  faster. A name shown once on the screen is clicked at once; otherwise a
  small fast model picks the step before the main live model writes, and
  the main model takes over when it is unsure.
- Server: a step picked while the user pauses is reused when the same
  request arrives, so it runs without waiting for a model.
- Server: added MCP servers and apps with many tools, such as Telegram, load their tools
  when a chat first needs them instead of sending every tool with every request. Once
  loaded they stay for the rest of the chat.
- Server: live mode starts on the screen the Mac sends with what was said, instead of reading
  it first, and each step on the Mac brings back the screen it left, so Thingy no longer
  spends a reply looking again.
- Server: live mode on the Mac answers sooner. Its planner no longer thinks
  before each reply (`[voice] planner_thinking`, off by default), reads only
  the part of a long element list that matches what was said (`look more`
  shows the rest), and writes the whole plan at once, asking the model again
  only when a step fails, a click changes nothing or it needs to look.
- Server: opening an app or a site, closing the browser tab in front, scrolling,
  going back or forward, and searching the site in front run on the Mac with
  no model. "Read this" in Chrome reads the page before the first reply.
- Server: a slow database call in one chat no longer holds up starting, stopping
  or following replies in other chats.
- Server: a slow or failing list of models, voices or credits no longer makes
  each waiting request retry in turn.
- Server: disconnecting 1Password no longer waits for a listing under way, and
  the ChatGPT account shows while its sign-in is being renewed.
- Server: disconnecting an added MCP server no longer waits for a call that is
  stuck on it.

