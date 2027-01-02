# Desktop changelog

Pending changes are files in [unreleased/desktop](unreleased/desktop), collected
here by version and date at release. Releases before 0.6.0 predate this changelog.

Other apps have independent versions and changelogs:
[node](node.md), [Android](android.md),
[iOS](ios.md), and [server](server.md).

## [0.1.7] - 2027-01-02

### Added

- Desktop: a video being made shows as a card in its shape, with the elapsed time. A made video shows its first frame, prompt, model, size, cost and tokens.
- Desktop: add an xAI API key in Settings > Models to chat with Grok and make pictures, videos and speech.
- Desktop, Android and iOS: multiple pictures sent in one reply now group into a
  photo album mosaic with one-by-one album stepping and a Download ZIP button.
- Desktop: photos read from your Mac and edited by the assistant open in Image
  Studio with their Original and v1 versions, before-and-after wipe comparison,
  and an overlay showing the edited box or lasso area with one-click Adjust.
- Desktop, Android and iOS: a webhook can post each call to a chat with no AI, in one chat or a new one each time. A webhook with a signing secret shows like a reply.
- Desktop: drag across the Usage chart (or select with Shift and the arrows, then press Enter) to zoom in. Totals, chart and table show that range. Double-click the chart or press the range button to see the whole period again.
- Desktop: a search on X shows as its own step in a reply.
- Desktop: Photo Studio adds an "Add to chat" action to attach any viewed photo version to the chat composer without sending an automatic prompt.
- Desktop: a chat shows which commands still run after a reply, on the server
  or on your Mac, until they end. Mac commands need this app version.
- Desktop: a reply shows "Checking saved secrets" while Thingy lists them.
- Desktop: Grok Imagine shows as "Grok plan" in the picture pickers when your
  Grok subscription is connected.
- Desktop: double-click a chat's title at the top of the window to rename it.
- Android: web page dashboards open in the app.
- Desktop: archive a chat from its sidebar row, its header, its menu or the Chats page, or press Cmd+Shift+W (Ctrl+Shift+W on Windows) to archive the open chat and move to the next one. Archived chats leave the sidebar and recent lists, stay in search and the Chats page, and can be restored there. Needs an updated server.
- Phone: archive or restore a chat from its menu. Archived chats leave the list and stay in search. Needs an updated server.
- Desktop: Settings > Usage shows calls, tokens and cost for each agent over 24
  hours, 7 days and 30 days, and lists what background agents changed in the
  last 7 days, with a link to the chat.
- Desktop: Settings > Instructions takes your own rules for the assistant.
- Desktop: an archive icon beside + in the sidebar lists your archived chats, where you can open or restore them.
- Desktop: chats with a reply you have not read are highlighted in the sidebar and the chat list.
- Android and iOS: a reply shows each tool call as the desktop does, with what it is doing, a running or failed mark, and what it was called with and returned. Agents show as cards.
- Desktop: mark a chat as unread, or as read, from its menu or with ⌘U in the chat list.
- Android and iOS: a Latest button goes back to the end of the chat after scrolling up.
- Android and iOS: replies show their pictures, not just their descriptions.
- Android: files Thingy sends show as a card that opens them or saves them to Downloads.
- Android and iOS: pictures in a chat show at once and open inside the app, with pinch to zoom.
- Android and iOS: suggested replies show under the latest reply.
- Desktop: the Inter typeface comes with the app, for Windows and Linux.
- Desktop: the routines list says what starts a routine that waits for an app
  event, such as new mail.
- Android and iOS: press and hold a suggestion on the start screen to read its whole prompt, then send it or edit it first.
- Android and iOS: copy a webhook's address.
- Desktop: connect one or more Telegram accounts directly under Settings > Apps with phone number, login code and optional two-factor password.
- macOS, Linux, Android and iOS: replies and dashboards can show line charts, timelines, a main area with a sidebar, and sections you can fold.
- Desktop: add a Google AI key in Settings > Models to run decisions and memory
  search on Google, such as with the credits of Google AI Pro. The Decisions
  picker lists Google's model next to OpenRouter's. Adding the key shows the steps to get one and opens Google AI
  Studio.
- Desktop: turn off "Use OpenRouter for chat" in Settings > Models to keep chat
  and the other jobs on a chat model on your ChatGPT plan.
- Desktop: point at a suggestion on the start screen to read the whole prompt it sends. Right click it to edit the prompt first.
- Android and iPhone: turn on Share location in Profile and the assistant
  knows where you are while the app is open. It is off until you turn it on.
  Turning it off deletes your last position from the server.
- Desktop (macOS): Set up Mac access has a Full Disk Access step, so commands can use files in any folder. The setup also shows when only "Run commands and use files" is on.
- Desktop: live mode watches your screen on a Mac and answers questions about
  it. Press Live in the quick bar, then type or talk. It shows as a small panel
  in the corner that stays up while you work. It only watches: it never clicks
  or types. Pictures of the screen go only with your questions and are not kept.
- Desktop: show a **Google AI usage** link button below **ChatGPT usage** in the credits popover when a Google AI key is configured.
- Desktop: add your own Firecrawl key in Settings > Models. Your chats then search and read
  the web on your Firecrawl account instead of the server's key.
- Desktop: files, pictures and emails open beside the chat, which stays
  usable. X, Escape or another chat closes them.
- Desktop: a button shows the panel full screen.
- Phone: files, pictures and emails open full screen inside the app. Back or a
  swipe right closes them.
- Desktop and phone: PDFs and text files show in Thingy, and pinching zooms a
  PDF. Other files still open in their own app.
- Desktop and phone: parts of a 3D scene can move, turn, grow, fade and change color step by
  step, or follow a path.
- Desktop and phone: Excel, OpenDocument and CSV files, 3D models (GLB, GLTF,
  OBJ and STL) and web pages open inside Thingy, beside the chat or as a page
  on a phone. Markdown files show formatted. On a phone and on Windows a web
  page's scripts are off.
- Desktop and phone: sound, video and your voice recordings play in the chat.
- Desktop: a + button in the message box attaches files from the computer.
- Phone: the + button attaches photos and any other file.
- Desktop and phone: draw something and send it at once, or add it to the
  message you are writing.
- Desktop and phone: Settings takes keys for fal, Venice and Z.ai, which make pictures and videos.
- Desktop and phone: audio Thingy makes plays in the chat.
- Web: run the Thingy app directly in a browser over `/v1/ws` with a persistent browser Ed25519 device key that links to desktop and mobile accounts.
- Mac: meeting notes. Press Live, then Meeting notes, while you are on a call.
  Thingy records your microphone and what the Mac plays, with nobody joining
  the call, and a small panel shows the words and short notes as you speak.
  When you press Stop it tells the speakers apart and suggests names, you
  correct them, and a new chat writes the summary, decisions and tasks. The
  recording is deleted from the Mac once the notes are being written.
- Desktop: highlight a region on a PDF, spreadsheet, picture, or text file in the side panel, add a comment, and send or attach it to the chat.
- Desktop: Settings > Apps > Integrations has Rayfish. Create a private network
  and invite your machines, or join one you have, and leave it when you are done.
- Desktop: an MCP server reached by URL can go through Rayfish, so Thingy can use
  a server on a machine of yours that is not on the internet.
- Desktop: System can switch between any light and any dark theme. Pick one of each in Settings, Appearance.
- Desktop: on Windows and Linux, the title bar matches the theme.
- Desktop: Settings > Apps > Rayfish lists the machines on each network, with
  their address and whether they are connected.
- Desktop and phone: Settings has one Privacy section for zero data retention
  and data collection, for every model on OpenRouter. It shows even when no
  job uses OpenRouter, and replaces the switch on each model.
- Desktop: Settings > Models shows a logo next to each model provider and API key.
- Desktop, web and phone: a 3D scene in a chat can show 3D models and large sets of data, such as
  a map of a brain, with lines, points and surfaces in colored layers that can glow.
- Web: files Thingy sends open beside the chat.
- Desktop, web and phone: 3D models Thingy makes with Meshy show in the chat as files.
- Desktop and web: the server's owner can add a Meshy key in Settings, under Models.
- Desktop: give your server an address on your own Cloudflare domain from
  Settings > Apps > Integrations > Cloudflare. Sign in, pick a name, and see
  whether the address works.
- Desktop: a command MCP server can get saved secrets as environment
  variables. Pick them when you add the server.
- Desktop: the page of an MCP server Thingy wrote shows its full command, the
  folder and user it runs as, and the source file Thingy edits.
- Desktop: choose which of your computers an MCP server runs on when you add it,
  and change it on the server's page.
- Desktop: watch Thingy's browser live beside the chat, and take it over to sign in, codes
  included. It opens by itself when Thingy uses it, or from the globe at the top right.
- Desktop: ⌘K finds everything: every setting, bots, dashboards, connected apps and MCP servers, skills, webhooks and secret names.
- Desktop: ⌘K does things too, such as "Add app", "Connect Gmail", "Add secret", "New routine" or "Use the dark theme".
- Desktop: Settings > Apps > Integrations has Tailscale. Sign in to put Thingy
  on your tailnet, see the machines on it, and sign out when you are done.
- Desktop: an MCP server reached by URL can go through Tailscale, so Thingy can
  use a server on a machine of your tailnet.
- Desktop: a new user is introduced to Thingy after connecting: sign in to a
  model, connect apps and see how Thingy asks before it acts, choose what it
  may do on a Mac, and try the shortcut. Every step can be skipped, and the
  first chat offers ways to start.
- iPhone and web app on a phone: the + button has Camera, which takes a photo
  and attaches it to the message. On Android the camera is in Photos.
- Android: Photos in the + menu opens a grid of the phone's pictures, with the
  live camera first. Tap a picture to look at it closely, or the camera to take
  a photo.
- Desktop: a switch on the Cloudflare page lets the assistant manage your
  domains, DNS records and tunnels with the sign-in you already have.
- Desktop: web pages Thingy makes, such as a report or a calculator, open in
  the right panel by themselves. A card in the chat opens them again.
- Phone: a page Thingy makes opens full screen from its card.
- Desktop: the quick bar (tap Option twice) has the model and thinking picker
  too. Click it, or press ⇧⌘M.
- Android, iPhone and desktop: a trip between cities shows on a map under the
  reply, flights included, with its stops, a line for each leg and the times
  when they are known.
- Desktop: the Cloudflare page lists the tools the assistant gets, and you pick
  which run without asking.
- Phone: watch Thingy's browser full screen from a chat, with the globe at the top, and take it
  over to sign in. Tap to click, drag to scroll, and type with the phone's keyboard, which opens
  for a text field. It opens by itself when Thingy uses it.
- Desktop, phone and web: share a text copy of a chat with a person who runs their own Thingy. Share, beside Archive and
  in the chat's menu, shows what they get and copies a link that works once, for 7 days. An open link shows in its chat,
  where you can cancel it. If the chat was sent by then, it says that they may have their copy.
- Desktop, phone and web: share links start with the public https address of your server. Without one, Share says so
  first, with a button to the setting. The Cloudflare page in Settings says when to publish again, so that share links work there.
- Desktop, phone and web: the bell shows who asks for a chat, with a code to check with them before you approve. You can
  save a person under a name, and make links that need no approval. Such a link works once, for anybody on
  that person's server who has it. When the other Thingy starts over, its new code takes the place of the old one.
- Desktop, phone and web: paste a share link of any server with Open a share link, in the chat list or the search. On a
  Mac and on Android, the Open in Thingy button on the page of the link opens it in the app. Thingy says whose link
  it is before it asks for the chat, then shows the text so you can add or discard it. The code to compare shows once the other Thingy
  answered.
- Desktop, phone and web: a chat that someone shared says who shared it and where their messages end. Pictures in it load
  only when you click them, links show where they go, and their messages draw no cards. When the assistant asks to save something from
  it, the card shows all of the text before you can allow it, and waits in the chat, not on the prompt. A card of the assistant there loads data only when you press its
  button, which names the tools and hosts it uses, and shows the address or the message before it opens a page or sends
  something as you. A stock chart there reads its prices only when you press its button, which names each ticker.
- Desktop, phone and web: in a shared chat, a card for a product, place, film or event gets its picture, looks for one or
  reads how far a place is only when you press a button that says what it reads and from where. In live mode it shows
  no picture and no Open button.
- Desktop, phone and web: such a card says in every chat which site it and its button open. One that loads your data
  asks before it gets pictures.
- Desktop, phone and web: when the assistant reads a shared chat from one of your own chats, its cards and pictures there
  wait for your click too, and its links show where they go.
- Desktop, phone and web: in a shared chat, and where the assistant read one, pictures that a tool sends wait for your
  click, and a page that Thingy wrote opens only when you click it, with no internet and no scripts.
- Desktop, phone and web: a file that Thingy sends there opens in Thingy or not at all, never in another app. The desktop
  and phone apps can still save it to Downloads.
- Desktop and web: a highlight on the Highlights page shows the address of a picture in place of the picture, and where
  each link goes, as its words can come from a shared chat.
- Desktop: a reply with four or more sections lists them beside it, marks the
  one you are reading and jumps to any other. In a narrow window the list is
  one line above the reply.
- Desktop: read long replies by scrolling or in pages, one section at a time.
  Pick with the two icons by the list of sections; every chat keeps the choice.
  The left and right arrow keys turn pages while the message box is empty.
- Android 13 and later: Dictation in Settings, Voice can write what you say on
  the phone itself, in the language you pick, instead of on your server. The
  sound stays on the phone. Phones without on-device speech recognition do not
  show it.
- Desktop: drag the top edge of Bots in the sidebar to give bots or chats more room. A double-click on the edge resets it.
- Desktop and phone: buttons to reload and to end the page in Thingy's browser.
- Desktop and web: select text in a chat and press H to highlight it. The
  highlighter at the top of a chat lists the highlights of every chat, and
  each opens at its words. This needs an updated Thingy server.
- Desktop: open a new window with `Cmd+Shift+N` (`Ctrl+Shift+N` on Windows/Linux) or from the sidebar context menu on chats, bots, and dashboards.
- Desktop: restore open windows with their positions and views on startup.
- Desktop: Settings > Listeners shows the connections Thingy keeps open to
  outside event streams (HTTP, WebSocket, MQTT or a Tractive pet tracker):
  whether each is connected and why not, what starts it, how often it woke
  Thingy this hour, and live what its stream sends. Ask Thingy in a chat to add
  or change one.
- Desktop: connect and manage a 1Password Service Account under Settings > Apps and view 1Password secrets under Settings > Secrets.
- Desktop: the model picker and Settings > Models offer every thinking level
  the model takes, with Minimal, Extra high and Max as well.
- Desktop: Settings, People invites someone to your server with a link or QR code, shows who joined,
  and picks what they may use of your keys.
- Desktop: opening an invitation link fills in the connect screen, so joining takes one click.
- Desktop: people you invite connect their own ChatGPT and pick their own models.
- Desktop: click a listener in Settings > Listeners to open the chat of the
  routine it starts.
- Mac: Talk, a hands-free way to use a chat. Press Talk and ask out loud; a
  pause sends what you said, the answer comes in writing in the same chat, and
  Talk keeps listening for your follow-up. You can still type, turn the
  microphone off, or say "next page" to turn the pages of a long reply.
- Desktop and phone: replies draw stock prices as live charts whose range you
  can switch, and bar charts that compare several series side by side.
- Desktop: point at an agent in Settings > Usage, or at a job in Settings >
  Models, to see what it does.
- Desktop: a system notification shows when a reply is ready in a chat that is
  not on screen. A click opens the chat.
- Desktop: the model and thinking level picked in a chat follow it to your
  other devices. Needs an updated server.
- Desktop: type `@` in the chat to pick a person, app, chat, routine or skill, so Thingy knows exactly which one you mean. This needs an updated server.
- Desktop: Settings > Webhooks shows who called each webhook in the last 7 days,
  when, and whether the call was accepted. Needs an updated server.
- Desktop and Android: show when chats are downloading on first sync (with percent) or catching up in the background, including a mobile top-bar pill, a paused state when disconnected, and a placeholder at the end of an open chat while newer messages arrive.
- Desktop: sent messages keep picked `@` mentions highlighted in blue and clickable to open the referenced chat, app, routine, skill, or profile.
- Desktop: replies with two or more `###` item headings show an inline dropdown switcher with item stepping and a "Show all" view.
- Desktop and phone: pictures in a chat have an Edit button that opens the
  image editor in the side panel, keeping only the initial picture card in the
  chat scroll while follow-up edits show as compact version updates.
- Desktop and phone: click or drag on a picture to mark multiple color-coded
  regions (Red, Blue, Green, Amber) or brush highlights, pick an editing model
  such as Qwen-Image-3.5, lock unmarked pixels, and browse or compare stored
  versions.
- Desktop and phone: `@` in the chat composer can reference pictures kept in
  the chat.
- Desktop: clicking an accepted call in Settings > Webhooks expands its
  formatted request payload.
- Desktop: a Kitesurf toggle under Settings > Apps > Integrations runs the
  assistant's browser over CDP on `wss://kitesurf.dev/devtools/browser` instead
  of local Chrome.
- Desktop: Turn on Preview memories in General settings to see related memories after a 400 ms typing pause.
- Desktop: Click the pencil on an attached image to mark changes before sending. Use the chat input for instructions and the model picker to choose an image provider.
- Desktop: Right-click a chat link and select Copy link address to copy its full URL.
- Desktop: See which memories were in context for a reply. Click a memory to open it in Memories.
- Desktop: Inspect, edit and delete private memories in bot settings. Read access to assistant memory is on by default for new bots. You can turn it off for each bot.
- Desktop: Select a bot thread for a routine or start a new thread on every run. Click a bot to open its first pinned chat, or its latest chat if none are pinned.
- Desktop: A green dot shows which listeners are connected.
- Desktop: Each image version shows its cost when the provider reports it. The editor remembers recent model choices on this device.
- Desktop: Add a Kling bearer token in Settings under Models to make videos from chat.
- Desktop: Select Kling 4.0 in the chat prompt to make videos from text or attached reference images.
- Desktop: unsent drafts are saved per chat and kept on the server, so
  switching chats or devices keeps what you typed. Needs an updated server.
- Android and phone: tap the pencil on an attached photo, or tap Edit in Photos,
  to mark regions or brush highlights, choose an image model and send or add the
  edit before sending.
- Desktop: add local URL or command MCP servers under Settings > Apps that stay saved on this computer and bridge tool calls while Thingy is open. Loopback URLs such as `http://127.0.0.1` select Local automatically.
- Desktop: Select image generation models in the chat prompt to make pictures from text or attached reference images.
- Desktop: choose an output resolution when editing a picture, or edit only a cropped region while keeping untouched pixels lossless at up to 4096 × 4096 px.
- Desktop: the Memories `Improve` tab shows folded and pruned memory counts on consolidation runs and adds an `Undo` button to restore a run's earlier memories.
- Desktop: the model picker shows input token prices (`$/M` or `free`) on OpenRouter chat models, per-image or per-megapixel prices (`$` or `$/MP`) on image and image-edit models, and per-second prices (`$/s`) on video models when reported by the provider.
- Desktop: Settings -> General -> Chat now includes a Recall sensitivity picker (`Off`, `Strict`, `Balanced`, `Broad`) for automatic memory recall and draft previews.
- Desktop: Memory backend and migration controls in Settings > General to switch between the built-in memory store and Honcho at runtime, copy memories between backends when migrating, and export or import memories as JSON.
- Desktop: dragging an image onto a chat shows two drop squares so you can
  attach it to your message on top or open the image editor directly on bottom.
- Desktop: fenced code blocks of 15 lines or more show as code artifact cards that open in the right side panel with syntax highlighting, line numbers, Copy, and Save (including from the quick bar), while shorter code snippets stay inline with syntax highlighting and a Panel button.
- Desktop: drag the left edge of the side panel (browser, files, email) to change its width. Double-click the edge to reset it.
- Desktop and phone: chat on Venice's private models. Add a Venice key in
  Settings > Models, then pick a model from the new Venice tab in the model menu.
- Desktop: image editing opens in a main-pane Image Studio with minimize and
  cancel controls, so you can return to the conversation or stop a running edit
  while keeping marked boxes and notes.
- Desktop, Android and iOS: generated and edited images show tokens used and
  USD cost on chat cards and in the version strip, and show a live spotlight
  and progress timer while generating.
- Desktop and phone: chat on Mistral and Z.ai models with the server's keys.
  Add a key in Settings > Models, then pick a model from its tab in the model
  menu.
- Desktop: drag and drop two images onto Image Studio (or onto Edit directly) to
  view, zoom, swap, and edit them side by side.
- Desktop: side-by-side Image Studio syncs zoom and focus across both images, with a link toggle to zoom independently.
- Desktop: the image, edit and video model pickers load all connected models sorted newest release first, and display output-token rates (`/M`) for token-billed image models.
- Desktop: Settings > Models and Shared API keys now have per-provider switches to allow or turn off Chat, Images, and Video for each connected provider that supports them.
- Desktop: right-click any edited image version in Image Studio or the chat to retry that edit with another model.
- Desktop: Image Studio shows a live model input frame on the canvas with adapted input dimensions, aspect-ratio padding, per-model output resolution pills, and Crop box size limits matching the selected model.
- Desktop: connect your Grok subscription in Settings > Models and chat on its models.
- Desktop: the image editor adds an Expand scope with aspect-ratio presets and
  draggable edges to outpaint around a picture while keeping its original
  interior pixels locked.
- Desktop: Image Studio adds a freeform Lasso tool next to Box so you can draw
  closed colored loops around irregular subjects, move or recolor them, and
  lock all pixels outside the polygon.
- Desktop: Image Studio marks branched image versions with their parent version, reloads a version's marks and prompt onto the canvas to adjust them, and lets you star or hide versions.
- Desktop: Image Studio can run an edit across up to three models at once and compare their results in a synced multi-up stage grid.
- Desktop: Image Studio offers 1-click quick action chips (`Remove BG` and `Enhance` on whole images, or `Remove` and `Fix detail` when areas are marked) that run immediately without typing.
- Desktop: compare image edits in Image Studio with a draggable before-and-after
  wipe slider that stays aligned while zoomed, or hold `\` to peek at the
  previous version.
- Desktop: the `@` menu lists picture and video models from the connected providers. A pick such as `@Kling 4.5 Preview` makes that message use this model.

### Changed

- Desktop: the webhook form has a new menu to pick the bot and the chat.
- Desktop: pictures and expanded diagrams fade into place when you open them.
- Desktop: models in the `@` menu show their maker's logo, such as Meta for
  Muse, as the model picker does. Models from fal now show their maker's logo too.
- Desktop: links in replies show their site's icon. The server fetches it, so the app does
  not contact the site.
- Desktop: Image Studio moves editing controls and scrollable version rows into a collapsible right panel, trims verbose version summaries, removes the color tint inside edited area outlines, auto-hides the outline in 1:1 side-by-side comparison, lets `Escape` minimize the editor while an edit is running, and updates the before/after wipe slider without lag.
- Desktop: Photo Studio edits update photos and album tiles in place as silent versions without creating extra chat prompts, support concurrent background edits across photos, and step between album photos with Left and Right arrow keys (and versions with Up and Down).
- Desktop and phone: the chat list groups chats under Pinned and the day they were last
  active, instead of showing a letter or icon before each title. The collapsed
  sidebar shows the pinned chats only.
- Desktop: removed the floating previous and next arrows from the sides of the picture in Photo Studio.
- Android and iOS: tap a dashboard to open it, and hold it to delete it.
- Android and iOS: the full chat list shows at launch, and up to 50 chats open from the phone without a connection.
- Desktop: a chat saved on this computer opens at once, and tool names that arrive later fill in.
- Desktop: the sidebar slides between chats and archived chats, and the archive button stays in place so you can click it again to go back.
- Android and iOS: a reply's sources show as small site chips, the time and edit button of a message you sent sit under its bubble, tool lines sit with their reply, and text fades out at the header and the message field.
- Android and iOS: a reply with five tool calls or fewer shows them without opening anything. Pick Collapsed or Expanded under Tool details to always fold or open them.
- Android and iOS: tool calls fold under one line, as on the desktop, unless Tool details is set to Expanded.
- Android and iOS: the open chat stands out in the list, headings in replies are larger, and sources sit above a reply's time.
- Desktop: search lists chats newest first.
- Desktop: a diagram, drawing or 3D scene shows "Generating..." while it is written, instead of its source.
- Desktop: the main window has a new look. The page is a rounded sheet beside
  the sidebar, text in chats is larger and easier to read, and menus, search,
  dialogs and Settings share one style. All themes follow it.
- Desktop: a new chat has the prompt in the middle, with the suggestions under
  it.
- Desktop: the prompt has its text on its own line, with the model, microphone
  and send buttons below.
- Desktop: unread chats show a dot in the sidebar instead of a colored row.
- Desktop: the simple look leaves shortcut keys out of every page, not only the
  chat.
- Desktop: an app's page lists every tool the app has, with their number and a search.
- Android and iOS: the phone keeps up to 256 MB of chats, instead of the last 50 or 8 MB, so older chats open at once too.
- Android and iOS: the bar for a chat that needs your input shows its title on one line, with the reason under it.
- Desktop: the routine popover in a chat shows icons for run, pause, edit and delete. Point at one to see its name.
- Android and iOS: a new look for approvals, questions, settings and sheets, with one Settings screen for everything.
- Android and iOS: routines say when they run in words, and are edited with a day and a time.
- Desktop: a reply that was stopped or cut short shows only its last tool call. Open the summary line to see the rest.
- Phone: a running reply shows the desktop's highlighted line, with what the
  model is thinking about and the time so far, instead of a spinner.
- Mobile: unify the mobile app onto the shared desktop Tauri frontend and core, with a slide-over sidebar drawer, safe-area insets and native Android back gesture support.
- Desktop: connected Composio, Fastmail, Telegram and custom MCP apps now share the same row layout with tool counts and per-app refresh buttons.
- Desktop: Integrations and the `+ New connection` button now sit above the apps list.
- Desktop and phone: the app stays usable while it reconnects. A message sent
  meanwhile says it is not sent yet and goes out once the server is reached.
- Desktop: Settings > Models and Settings > Voice show far less text under
  each row. Memory search and the spoken voice now use the same searchable
  picker as the other rows, with prices inside the list.
- Desktop and phone: "Disconnected" shows only when reconnecting takes longer
  than two seconds. Messages sent meanwhile still wait and go out.
- Phone: Enter adds a new line in the message box, and the Send button sends.
  Send stays next to Stop while a reply runs.
- Phone: the line under the message box no longer lists computer keys.
- Desktop and phone: the sidebar shows one Chats list. Pinned chats come first
  with a pin, and a pinned bot chat shows its bot.
- Phone: replies use the full width of the screen, with no face beside them.
- Phone: buttons, menus and switches are larger, and Settings fills the
  screen. Options that only a computer has are gone.
- Desktop and phone: 3D scenes have shadows and reflections, so metal, glass and glossy parts
  look like what they are.
- Desktop: in a wide window the chat sits in the middle.
- Desktop: the scrollbar under wide code and tables in a chat is thin.
- Desktop and phone: the message box no longer shows the avatar, so your text
  starts at the top.
- Desktop: Profile, Memories, Routines, Skills, Apps and Settings are one row
  of icons at the bottom of the sidebar, with their names on hover, so more
  chats fit. The line about the connection shows only when you are not signed in.
- Desktop: a reply types out at an even pace instead of in bursts, and the chat
  glides down after it instead of jumping. Reduce motion turns both off.
- Desktop: new steps, cards, files and sent messages fade in as they arrive.
- Phone: new steps fade in as they arrive.
- Desktop: the sidebar no longer has an Apps button. Find your apps in
  Settings > Apps.
- Desktop: an app's page in Settings shows its icon once, at the top, instead of
  two titles.
- Desktop: steps that manage MCP servers, webhooks, app triggers, bots, dashboards and
  documents say what they do in plain words.
- Desktop: the Cloudflare page has its logo and a simpler form, and says that
  only webhooks are open to the internet.
- Desktop: Thingy stays signed in to Cloudflare until you sign out or
  Cloudflare ends it after 30 days, and a stopped address starts again with one
  click.
- Android and iPhone: the app asks for your location once, the first time it
  opens. If a place question still lacks it, an Allow location button shows in
  the chat, so there is no need to find the switch in Profile.
- Phone: an open chat no longer shows the usage at the top, so its title has
  room. The usage stays on Home.
- Desktop: a setting picked in ⌘K opens scrolled to its row, ready to change.
- Desktop: ⌘↵ saves the forms that add or edit secrets, webhooks and MCP servers, from any field.
- Desktop: the connect screen says how to start a server, and asks for an
  invitation code only when you have one.
- Phone: an open chat no longer shows the pin and archive buttons at the top,
  so its title has room. Both stay in the chat's menu in the chat list.
- Desktop: the model picker in the quick bar uses the same colors as the bar.
- Desktop: the model picker in the quick bar floats over it as a smaller menu,
  and the bar keeps its size.
- Desktop: the key hints at the bottom of the model picker look like the ones in
  the quick bar.
- Desktop: the window grows to the side to uncover the side panel, and shrinks back over it
  when it closes, so the chat keeps its size and place.
- Desktop: the browser beside a chat shows that chat's own page.
- Desktop: replies are easier to read, with larger text, more space between
  lines, a narrower column, clearer headings, and simpler tables, quotes and
  code.
- Desktop: the words of a reply fade in as it is written. With Reduce motion
  on, they show at once.
- Desktop: the pages in Thingy's browser are sharper.
- Phone and web on a phone: going back from a chat, with the gesture, a swipe
  right or the arrow, opens the list of chats instead of a new chat.
- Desktop: replies have shorter lines, clearer sections, and closer rows in
  tables and lists. The chat sits further left in a wide window.
- Desktop: holding Command (Control on Windows) in a chat shows the numbered
  chats after 3 seconds instead of almost at once.
- Desktop: in a wide window the chat starts near the left edge, just right of
  its title.
- Desktop: the calls a script makes show indented under its Js step, so it is
  clear the script made them.
- Desktop: the chat sits in the middle of the window again, and a table too
  wide for the text reaches into the room on its right.
- Desktop and web: the buttons beside selected text are icons.
- Desktop: the title at the top of a chat or page is larger.
- Desktop: a chat uses more of a large window. Your messages sit further to the
  right, replies stay on the left, and there is more room between turns.
- Desktop: drawings and diagrams in a chat look like part of the reply. They
  have no box around them, new drawings use your theme's colors, and copy, save
  and expand are icons that show when you point at one.
- Desktop and Android: pictures you attach are sent at up to 2048 pixels
  instead of 1024, so the assistant can read smaller text in them.
- Desktop: the assistant can sign you in to an MCP server it adds through this
  computer's browser, also when the server refuses links back to an app, as AWS
  does.
- Desktop: the form for a new MCP server finds out how it signs in unless you
  pick a way.
- Desktop: a sign-in started from a link in a chat brings you back to the chat
  instead of Settings > Apps.
- Desktop: Settings > Apps shows the 1Password logo.
- Desktop: the window has a flat new look, with the sidebar and the page on one background.
- Desktop: the collapsed sidebar keeps your dashboards, chats and bots in reach, and names each one under the pointer.
- Desktop: Profile, Memories, Routines, Skills and Settings show their names in the sidebar.
- Desktop: when Thingy asks for permission, you answer on top of the prompt, and the question folds away.
- Desktop: the prompt takes one line until you write more, and slides down from the middle when you send a new chat's first message.
- Desktop: Settings opens as a page beside the sidebar instead of over the window.
- Desktop: the Classic theme, light and dark, has plain greys and black or white buttons. Its one color is Thingy's coral, and a bot's chat takes the bot's own color.
- Desktop: a question you answered stays where it was asked in the reply,
  folded to the question and your answer. Click it to see the options.
- Desktop: how you answered an approval shows on the step it was for, instead
  of under the reply.
- Desktop and Android: a picture or file sent alone goes out as it is, without
  "What is this?" added to it.
- Desktop: Settings > Usage draws tokens over time and shows how much each
  agent, model, provider or chat took, with totals, share bars and filters.
  Click an agent to see its models, or a model to see its agents.
- Desktop and phone: cards for products, places, films and events have
  buttons to book, buy tickets or watch, and cards without a picture look for
  one.
- Desktop: an open tool step shows what it was called with while it still runs, not only once the reply finishes. This needs an updated server.
- Desktop: a reply you stop shows a small Retry icon instead of a red
  "Stopped" and a boxed button.
- Desktop: buttons have a softer look without borders, and respond when
  pressed.
- Desktop: less empty space between a reply and your next message.
- Desktop: the book icon beside a long reply opens it in Read mode, on its own
  and a page at a time. It replaces the icons for scrolling and pages. Turn
  pages with the left and right arrow keys, and go back to the chat with Esc.
- Desktop: in Read mode, scroll past the end or start of a page to go to the
  next or previous message. A bar shows how much further to scroll.
- Desktop: the Usage chart uses finer time spans (every 30 minutes for 24 hours, hourly for 7 days, and every 3 hours for 30 days) with smooth curves and fading dot fills.
- Desktop: the Usage agent and model filters use styled dropdown menus instead of native selects.
- Desktop & Android: Memories moves project, account, machine, and import
  filters into compact searchable dropdowns and uses the styled sort menu.
- Desktop & Android: Memory Graph hides single-fact leaf nodes by default
  (with a Show facts toggle), collapses parallel links between entities, and
  caps large hubs so labels stay readable.
- Desktop: long webhook instructions in Settings > Webhooks clamp to two lines
  until you edit them.
- Desktop, phone and web: pinned chats stay in a fixed order instead of moving
  by recency when new messages arrive. Drag and drop pinned chats in the sidebar
  to reorder them.
- Desktop: problem reports open GitHub issues in Thingy's own repository.
- Desktop, web, Android and iOS: links in messages show as chips, like `@`
  mentions. A bare web address shows cut short, and its whole address shows on
  hover.
- Desktop: the macOS menu bar robot has a solid head and larger eyes.
- Desktop: Sent links show an underlined title or readable address beside the site icon. Hover to see the full URL.
- Desktop: Mention highlights leave more space between the mention and nearby words as you type.
- Desktop: Cmd+N in a bot chat starts a new conversation with the same bot.
- Desktop: Draft memory tags are smaller and clickable. The attach button stays beside the prompt.
- Desktop: Manage shared API keys in Settings under Thingy server. Your personal Firecrawl key stays in Models and takes priority in your chats.
- Desktop: Replace the Kling tab in the chat model picker with a Video tab listing all connected video providers, and drop the duplicate provider name from attachment image editing models.
- Desktop: attached JPEG, PNG and WebP photos keep their original file bytes for full-resolution crop edits up to 8192 px per side, 32 MP, and 16 MiB of picture data per message, with clear size notices instead of downscaling.
- Desktop, Android and iOS: removed the separate Routines model row from
  Settings > Models, since routines run on their chat's model and event wakes
  use Event triage.
- Desktop: the image editor now keeps its model picker, area mode (`Whole`, `Lock rest`, `Crop`), resolution pills, hover help, color-coded box and brush inputs, 8-way box resize handles, brush eraser, and Cmd+scroll zoom inside the editor panel.
- Desktop: chat replies now show every edited picture version inline with hold-to-compare and compact color-tagged edit messages.
- Desktop: drag the meeting notes window from its header or body to move it
  around the screen.
- Desktop: the chat composer always shows the model picker and action buttons on the row below the text field, so typing past the model picker no longer drops the toolbar down and shifts the chat.
- Desktop: interactive pages that Thingy builds show as clean interactive view cards without `.html` or file-size labels, receive Thingy's live theme tokens and dark/light mode, and open in the main window's right panel when clicked from the quick bar.
- Desktop: applying an edit in the image editor calls the chosen image model
  directly instead of sending a chat LLM turn.
- Desktop: when an image model refuses an edit, the editor stays open with your
  marked boxes, prompt and one-click retry buttons for other connected models.
- Desktop: the notification for a finished reply shows the start of the reply.
- Desktop and phone: Settings > Models has an "Allow for chat" switch under
  OpenRouter, Mistral, Venice and Z.ai, in place of "Use OpenRouter for chat".
- Desktop: chat pictures open directly in the inline Image Studio overlay inside
  the conversation pane instead of the side panel. Press Esc to close it, or
  right-click a picture to open it in the side panel.
- Desktop: Image Studio stays open after each completed edit so you can keep
  iterating across versions without reopening it, and uses compact icon actions
  across the Studio header, side-by-side pane, marking toolbar, edit bar, and
  chat picture cards.
- Desktop: the quick bar no longer shows the "Disconnected" bar while it
  reconnects. A message sent meanwhile still waits and says so.
- Desktop: Auto-compact in Settings offers No cap, the new default, so only
  the share of the model's window decides when a chat compacts.
- Android and iOS: the suggestions on a new chat are compact cards, two to a row.
- Desktop: an MCP server's name, sign-in and proxy settings use icons in place of text buttons.
- Desktop: the form that adds an MCP server, and the ones that change its settings, are compact rows with each label beside its field.
- Desktop: Settings, Secrets lists each secret on one compact row with icons to edit and delete it, and the form to add one opens from a plus button.
- Desktop: Settings, Webhooks lists each webhook on one compact row with icons to copy, edit and delete it and a switch to turn it off, and the form to add one opens from a plus button.
- Desktop: Settings, People looks like the other settings pages, with a row per person and an
  invitation that shows its QR code beside the link.
- Desktop and phone: pinned chats in the sidebar are no longer bold and bright.
  They look like the other chats, with a pin for their icon.
- Desktop: chats and dashboards in the sidebar no longer repeat an icon on each row.

### Fixed

- Desktop: the Apps page shows integrations without waiting for the app list.
- Desktop: expanding a diagram no longer flashes white.
- Desktop: the message box stays at the bottom while a chat loads.
- Desktop: an opened chat stays at its end while its diagrams and memories arrive,
  without jumping up and scrolling back.
- Desktop: typing no longer moves the message box a few pixels.
- Desktop: newly edited pictures no longer flash `Picture no longer available` when the chat and Image Studio load them at the same time, padded model frames hatch only the outer margins instead of covering the photo, album tiles update to each photo's latest edited version, and the Image Studio version summary bar uses short labels for quick actions.
- Desktop: multi-photo albums and Image Studio strips fetch compact server thumbnails, preview thumbnails immediately while full-resolution photos download, retry timed-out loads over slow relay links, and hide duplicate file cards when an agent also passes a turn's edited pictures to `show`.
- Desktop: the details of a video, picture or audio step now show its model and provider.
- Desktop: Before and After Wipe preloads the full-resolution comparison photo and keeps zoom and pan aligned while images finish loading.
- Android and iOS: a chat with an approval that waits stays saved on the phone.
- Android and iOS: a refresh keeps the older messages that you loaded, and long chats keep updating.
- Android and iOS: saved copies of deleted chats are removed.
- Desktop: a first sync of chats that you interrupt by quitting is not shown as complete.
- Desktop: the "Latest" button sits above the message box instead of over it.
- Desktop: Run now is off and shows Running while a routine's chat has a reply in
  progress.
- Android and iOS: a tool that starts after the reply has text shows at once.
- Android and iOS: a long command in a tool call stays on one line until you tap it.
- macOS: a reply with pictures no longer leaves the chat short of its end, and Latest stays at the end while more arrives.
- Android and iOS: the chat stays at its end when pictures load late, and goes there when you send a message.
- Android and iOS: the line under a running reply no longer repeats the whole command its tool call already shows.
- macOS, Android and iOS: Latest no longer shows when the chat is already at its end.
- Android and iOS: a reply that fails keeps its message and says why, with Retry.
- Android and iOS: prices such as $5 and $10 are no longer drawn as math.
- Android and iOS: a long reply picks up again after more than one lost connection.
- Android and iOS: the thinking options of the model picker can be reached on a narrow screen.
- macOS: a window that fills the screen opens at that size and place again, and one whose monitor is gone keeps its size.
- Desktop: search no longer keeps settings from an earlier query above the top hit.
- Desktop: finished diagrams and drawings no longer flash back to source while the rest of a reply is written.
- Desktop: an app's page and an added server's page have an arrow back to the list of apps.
- Desktop: A server tool that cannot be used now says that another tool has the same name.
- Android and iOS: turning a routine or skill on or off no longer jumps to the top of the list.
- Android and iOS: an MCP server that could not be added keeps what you typed.
- Phone: the app loads chats, models and routines by itself once the network
  is back. Before, one failed start left "Couldn't load chats" and "Default
  Model" on screen until you tapped Retry.
- Phone: the model button shows your last model at once when the app starts.
- Phone: the model picker no longer opens on OpenRouter with a made-up
  "Default Model" while your default is not loaded.
- macOS, Windows and Linux: an approval answered on your phone goes from the chat here too, and the chat follows the rest of the reply.
- Android and iOS: a reply you start on your computer shows in the open chat as it is written, and new chats show in the list at once.
- Android and iOS: press and hold a suggestion on the start screen opens its whole prompt again, in a sheet with Edit and Send that you drag down to dismiss.
- Android and iOS: text on the start screen is no longer selected by a long press.
- Desktop (macOS): macOS now asks when a command needs Photos, Contacts, Calendars, Reminders, your media library or a protected folder, instead of denying it without asking.
- Phone: opening the app again drops a connection that died in the background
  and connects anew at once, instead of waiting for the old one to time out.
- Desktop: pinning or unpinning a chat shows at once instead of after the server answers. If the server refuses, the chat goes back and the app says why.
- Android: holding text in a chat shows the Copy toolbar again, so selected
  text can be copied.
- Phone: opening the keyboard in a chat moves the newest messages up with the
  message box, instead of leaving them hidden behind it.
- Phone: the closed menu no longer casts a shadow over the left edge of a chat.
- Android: no more empty strip above the title.
- Phone: going back closes a full screen drawing, diagram or 3D scene, and
  stays in the chat.
- Phone: tapping Send or another button no longer flashes a square over it.
- Phone: going back closes a chat's menu and an open list of choices, instead
  of the page under them.
- Phone: tapping near the end of a chat in the sidebar no longer pins or
  archives it by accident. Hold the chat for its menu.
- Phone: a tapped button no longer stays highlighted or outlined.
- Phone: Chats and Memories open without the keyboard, and the search in
  Memories is no longer cut off.
- Phone: after you clear a drawing and fold the phone, undo shows the whole
  drawing again.
- Desktop: a stroke stays under the pen after the window moves to another
  screen.
- Desktop: Find in chat highlights every match, marks the current one and scrolls the chat to it.
- Desktop: Find in chat also finds the sources and files under a message, and counts only text that the chat can show.
- Web: on a phone, Back in a chat goes to Home instead of leaving the app.
- Phone: the card that opens from a chat's routine button fits the screen.
- Desktop and phone: a routine that runs every few minutes or hours says so in
  words.
- Web: the app follows the light or dark mode of your device, and keeps the theme you pick after a reload.
- Android: opening a chat no longer opens the keyboard. It opens when you tap the message box, and Back closes it first.
- Android, iPhone and desktop: a place or nearby search shows its places on a
  map under the reply, with how far each one is. The reply used to mention a
  map that was not there.
- Desktop: a finished agent shows how many steps it really took, and says when
  the earlier ones are not kept.
- Desktop: ⌘K opened General for settings that are on the Voice page.
- macOS: no faint second outline around the model picker in the quick bar.
- Desktop: the keys at the bottom of the model picker are no longer cut off.
- Android and iPhone: the microphone button works again. The words show in the
  message as you speak, instead of "Dictation is not available on this computer
  yet".
- Desktop: holding down the shortcut that allows or denies no longer answers a card that has just come.
- Desktop, phone and web: a dialog with a question no longer runs off the side of a narrow screen.
- Web: a message, an answer to an approval and a request to follow a reply go out in the form that the server reads.
- Desktop: when a page in Thingy's browser asks you to confirm something, the question shows
  above the page with OK and Cancel.
- Desktop and phone: when a page in Thingy's browser stops responding, or the browser crashes, the
  panel says so and can open it again, instead of showing a frozen picture.
- Desktop: on a narrow screen, the model picker shows every thinking level
  instead of cutting off the last ones.
- Desktop and Android: Retry sends a message's pictures and files again, not
  only its words.
- Desktop: live mode no longer shows the code of an interface block in a
  reply; its cards show as rows instead.
- Desktop, macOS: notifications show their banner while Thingy is the front
  app.
- Web: the Minimal, Extra high and Max thinking levels are used instead of
  being ignored.
- Desktop, web, Android and iOS: while a reply writes a Markdown link or image,
  its in-progress URL no longer spills into the chat. The link shows as a dim
  chip with its label and opens once the address is complete.
- Desktop: a failed sign-in to an added MCP server shows on that server's row in Apps,
  not at the top of the list.
- Desktop: an added MCP server that is not connected opens, so its sign-in can be changed.
- Desktop: the sign-in to a server that refuses local redirects finishes through the
  `thingy://` link.
- Desktop: New bot chats keep space below the input in short windows.
- Desktop: Kitesurf has its own icon in Integrations, even when offline.
- Desktop: Chat hides image editing instructions and coordinates. Marking controls stay readable over photos. Command+Z undoes a mark after you draw it.
- Desktop: Links in replies now show inline titles. GitHub pull requests show the repository and pull request number when no title is available.
- Desktop: memory chips under a reply now list only the memories brought in on that turn instead of repeating earlier turns' memories across the chat.
- Desktop: editing an attached picture in a new chat no longer hides the welcome view or jumps the chat prompt to the top of the window.
- Android and iOS: provider and service API key rows in Settings > Models sit
  closer together and align their icons with neighboring rows.
- Desktop: a link you send shows its site's icon when the site has no `/favicon.ico`, such
  as discord.com. This needs an updated server.
- Desktop, Android and iOS: the version strip shows your edit description
  instead of internal grounding instructions.
- Desktop: typing only a thinking level in the model picker, such as `high`,
  keeps the chat's model when you press Enter, lists the shown provider's
  models at that level, and no longer also offers Extra high.
- Desktop: streaming a reply with an inline code block under 15 lines no longer crashes the chat window.
- Desktop: streaming replies with inline code blocks no longer crash the chat view.
- Desktop and phone: a provider switch in Settings > Models changes as soon as it
  is saved, without the wait for the model lists.
- Desktop: on a Mac, the spinners of running agents and steps no longer stay
  frozen after you come back to the window.
- Android: HTML dashboards and HTML chat previews now load in the app.
- Desktop, phone and web: a field in a card keeps the focus, and what you type, while the reply under it is still written.
- Desktop: a table in a reply copies as a Markdown table, with the Copy button
  and when only some of its rows are selected. The Copy button also keeps
  the reply's other formatting, such as bold text, links and lists.
- Desktop: copying text from a chat reply no longer adds backslash escapes like `\_`, and copying part of a code block keeps its line breaks and indentation.
- Android: a web dashboard opens with one tap, and Close returns to the list instead of an extra screen. Chat at the top opens its chat.
- Desktop: diagrams in a chat no longer show a white stripe on the right.
- Desktop: code from a reply in another chat no longer opens in the side panel.
- Desktop: adding a webhook, changing one, and turning one on or off no longer fail.
- Desktop: switching a new MCP server from URL to Command no longer leaves the URL in the command field.
- Desktop: connected apps and MCP servers in the `@` menu show their own logos instead of a generic app icon.
- Desktop: picked `@` mentions are highlighted in blue in the prompt and deleted whole on Backspace or Delete.
- Desktop, macOS: clicking a notification, or its Allow and Deny, works after
  Thingy restarts or updates, and when many notifications are waiting.
- Desktop: drawings made before the new look fit in with it. They show larger
  and centered, closer to the text, and without their own dark panel in a dark
  theme.
- Android: the camera in Photos uses the main lens at 1×, not the ultra-wide one.
- Phone: dictation no longer loses or scrambles what you say while the app is
  busy, such as in a long chat, and keeps the last word when you stop.
- Desktop: in Read mode, diagrams, drawings and 3D scenes stay on their own page
  instead of showing on other pages of the reply.
- macOS: text is selected only in the chat and in fields, not in the sidebar or buttons.
- macOS: a terminal shows what is typed again when typing a secret into it was
  cancelled.
- Desktop and phone: the sidebar's Newer chats button no longer covers the
  Archived chats button.
- Desktop: on a Mac, the spinners of running agents make full turns instead of
  twitching in place.
- Desktop: spinners of running work keep turning on macOS instead of freezing.
- Desktop: allowing a call in a reopened chat no longer shows a thought time of
  hundreds of thousands of hours.
- Web: decoded `HistoryEntry` wire enums in `open_session` so saved chats render their messages, reasoning, and tool steps.
- Web: polled authentication while showing the device-link QR code so linking from a phone transitions straight to chats and apps without refreshing.
- Web: fixed transparent model picker, command palette, and menus by applying the desktop skin tokens in `web.html`.

### Security

- Android and iOS: a phone that was removed from the account clears its saved chats and drafts.
- Android: the app's data is no longer included in cloud backups.
- Desktop: the saved chats are removed when you unlink this computer or remove it from your account. Sign-out keeps them.
- macOS and Linux: only your user can open the folder of saved chats.
- Android and iOS: passwords, keys and tokens are blanked in tool details.
- Desktop, phone and web: a card in a chat asks before it loads from a web address, or gives a connected app something it
  loaded or you typed. The button names whom it reaches. Your places, your routines and prices load at once, as before.
- Desktop, phone and web: a card's links show their host. A card shows the whole address before it opens one that holds
  something it loaded or you typed.
- Desktop, phone and web: a card or dashboard that reads your data asks before it loads pictures. An address that holds your
  data shows whole, and each new one asks again. The others ask once for each host. Cards with no query, or only prices, show
  their pictures at once.
- Desktop, phone and web: a dashboard asks the same, once for each request, and remembers your answer on that device. For
  pictures it asks again after the dashboard changed. One that is a web page asks before it reads your data, and again
  after it was saved anew.
- Desktop, phone and web: a card that asks to keep something from an outside event, such as a mail, shows all of its text
  before you can allow it, and offers no Always. No notification allows it.
- macOS: a secret typed into a command running on the Mac is hidden from the
  moment typing starts, so the assistant cannot read it if the command prints
  it back at once.
- Desktop, web, Android and iOS: HTML or a formula in a message can no longer draw as a live card.
- Web: HTML in a message can no longer change the page around it.

### Performance

- Desktop: chat pictures, photo albums and Image Studio strips load cached
  thumbnails instead of full-size originals, and long chats reuse picture
  version history across turns.
- Android and iOS: a chat opens on its latest 100 messages, and older ones load as you scroll up, without losing your place.
- Android and iOS: a chat opens on its latest 10 turns, and older ones load as you scroll up.
- Desktop: the model picker, command palette, Settings and overlays open
  instantly without fade animations, backdrop blur or double-render layout
  passes.
- Desktop: Settings dropdowns skip filtering while closed, the command palette
  reuses its highlight regex across renders, and buttons, welcome screens,
  sent messages and tool steps render immediately without entrance animations.
- Desktop, web and phone: a moving 3D scene stops drawing while it is scrolled out of view.
- Desktop, phone and web: chats use less data. What a tool returned loads when
  you open its step, instead of with every chat.
- Desktop, phone and web: chats and lists use less data, as what
  the server and the app send each other is compressed.
- Desktop and phone: dictating or typing more than one line in a long chat no
  longer slows down the app.
- Desktop: the chat list and settings no longer wait while chats or settings are
  saved to disk.

## [0.1.6] - 2026-12-22

### Added

- Android and iOS: a brief checkmark confirms a successful device link.
- Android and iOS: view chats beside the conversation on tablets and unfolded phones.
- Android and iOS: create and edit bots, chat with them, choose a model, use research and see personalized prompts.
- Android and iOS: manage memories, routines, skills and webhooks, and check connected apps and MCP servers.
- Android and iOS: Apps and bot permissions show service logos or initials for apps and MCP servers.
- Android and iOS now show Markdown in sent messages and preserve typed line breaks. Both sides of a chat support tables, task lists, math and links that open in the browser.
- Android and iOS now have a Copy button below each reply and beside each code block.
- Android and iOS: attach files and images, choose a model and thinking level per chat, stop replies, queue messages and answer requests in the conversation.
- Android and iOS: open interactive dashboards, edit your profile and manage apps, providers, secrets and linked devices from the sidebar.
- Android and iOS: connect ChatGPT or OpenRouter in Models when the server supports sign-in. See the connected account and manage access.
- Android and iOS: view organizer activity, add quick notes about a person and start a chat from Profile.
- Desktop: Settings > Models now lets the owner configure, replace, or disconnect server API keys (Firecrawl, ElevenLabs, Mistral, and OpenAI).
- Desktop: the top-bar usage pill now shows provider icons (like Beep), ElevenLabs remaining character limits when configured, and ChatGPT plan info with tracked usage and a usage link in the popover.
- Desktop: the composer model picker now includes a left provider column (ChatGPT and OpenRouter) with icons, matching Beep.
- Android and iOS: open Notifications from the chat header to read, reply to or dismiss alerts and return to chats that need your attention.
- Android and iOS: search messages across chats and see matching text in the chat list.
- Android and iOS: send a follow-up while a reply runs. Attachments wait for the next turn.
- Android and iOS: retry a stopped reply or one interrupted by a server restart. The app asks before replacing later messages.
- Android and iOS: connect Fastmail and add another account from Apps.
- Desktop, Android and iOS: Images and files sent while a reply runs go into that reply with their text. The assistant reads them at its next step. With an older server they wait in the queue and go out once the reply ends.
- Desktop: edit a message you already sent and send it again. The old message, its reply and everything after it are replaced, and its pictures and files stay attached.
- Android and iOS: edit a message you already sent and send it again, with the same rules.
- macOS and Linux: dashboards can be web pages, shown in their own frame that cannot reach
  the app. They follow your theme, open links in your browser and reload with Refresh.
- Desktop: Settings > Voice picks what hears you and the voice that reads
  aloud. Voice input lists every speech-to-text model with how many languages
  it knows and when it came out, and sorts by newest, most languages or name.
  Models your OpenRouter privacy settings block are marked. The spoken voice
  has a button to hear it.
- Desktop: search shows when each chat was last active, on the right of its row.
- Desktop: model lists show the logos of more model makers, fetched from OpenRouter.
- Desktop: each agent shows the model that runs it. This needs an updated server.
- Desktop: Settings > Models shows the provider (OpenRouter or ChatGPT) under each model.
- Desktop: Shift+Cmd+M (Ctrl+Shift+M on Windows) opens and closes the model picker, as in Beep. A search looks in every provider.
- Android and iOS: chat messages show their local time and the app follows system light and dark mode.

### Changed

- Desktop: open the pairing QR code from Link a device below Search in the sidebar.
- Android and iOS: open directly in chat. Swipe from the left or tap Chats for search, pinned chats, bots and device linking.
- Android and iOS: swipe to reveal chats with a drawer that follows your finger and eases into place.
- Android and iOS: pinned chats have their own section. Hold a chat to rename, pin, unpin or delete it.
- Android and iOS: long presses select text in messages and editable fields without selecting app controls.
- Android and iOS: swipe right in a conversation to open chat history. Swipe left to close history or start a fresh chat when the composer is empty.
- Android and iOS: start a bot chat or create a bot above the scrollable history. The drawer shows pinned chats and the ten most recent others. Search or choose Show all to find older chats.
- Android and iOS: switch Settings sections from the bottom bar, search compact memory previews and open a single memory to edit it. Routine instructions stay collapsed until you need them.
- Android and iOS now use Thingy’s coral pager avatar on the home screen.
- Desktop: OpenRouter connected via `config.toml` can now be disconnected and re-authenticated from Settings > Models.
- Android and iOS: removed the retired Research mode from chat. Saved drafts and retries now send as regular messages.
- Android and iOS: The message field uses the desktop composer. You can still queue messages and stop a reply from the same bar.
- Desktop: Settings no longer lists your connected apps under Apps in the left
  pane. Open an app from the Apps page.
- Phone: a cleaner chat screen. Attach, model, dictation and send sit in the
  message box, search is in the header, and the chat list shows when each chat
  last changed.
- Desktop: replaced the ChatGPT token-count card in the credits popover with a direct ChatGPT usage link button.
- Desktop: moved the OpenRouter credits and ChatGPT usage buttons in the credits popover directly below the OpenRouter and ElevenLabs balance cards.
- Desktop: with a trackpad, the sidebar's lists stop where you leave them
  instead of settling on a row.
- Desktop: agents that a chat starts show as one card, with a short title, what
  each does now, its time, and Stop all. A card with several agents folds when
  they all finish.
- Desktop: the voice input list says that OpenRouter also runs ElevenLabs'
  live model.
- Desktop: the privacy shield and blocked apps are on the Computer page in Settings, under the screen switch. The Privacy page is gone.
- Desktop: hide the `(default)` suffix in the Settings model picker buttons.
- Android and iOS: search for a model and choose a thinking level in the same menu as desktop. Follow a running routine in its chat.
- Desktop: format model names in the chat model picker like Beep and disambiguate ChatGPT plan vs OpenRouter rows cleanly during search instead of showing raw `openai`.

### Fixed

- Android and iOS: opening Thingy no longer leaves a blank screen.
- Android and iOS: pinching no longer magnifies the whole app.
- Android and iOS: linked devices open at home immediately, even while the server is unreachable.
- Android and iOS: the Fastmail logo sits directly on the app background, with a light envelope in dark mode.
- Android and iOS: service logos now sit directly on the Apps and bot permissions screens without white tiles.
- Android and iOS: chats reconnect after a stale connection, show loading and tool progress, and recover interrupted replies.
- Android and iOS: switching chats or reopening the app keeps your draft and any message awaiting delivery separate.
- Android and iOS: pending approvals reappear when you open a chat. Eligible tools can be allowed once, for this chat or permanently. Actions that always ask offer only Allow and Deny.
- Desktop: background approvals now follow the same one-time restrictions as chat approvals.
- Android and iOS: the model picker shows provider logos and fits thinking levels on small screens. Tap Search to open the keyboard.
- Desktop: A queued message that goes out no longer clears what you are typing.
- Android: the header and the message box stay on screen when the keyboard opens.
- Android and iOS: the microphone button records in the app and writes the words
  in the message box. It opened a file picker before.
- Desktop: the sidebar's chats and the tool lists in Settings scroll smoothly
  with a mouse wheel on macOS, without pausing or slipping between rows.
- Desktop: the button back to the newest chats sits beside the Chats heading,
  so it no longer pushes the list down when it appears.
- Desktop: the prompt scrolls to show the newest words while you dictate.
- Desktop: ElevenLabs models show the ElevenLabs logo in the voice model list.
- Desktop: scrolling through a reply while it is still being written no longer jumps back to the reply's start.

### Performance

- Android and iOS: Reopen recent chats from local storage and load older messages on demand. The cache keeps up to 100 messages per chat across eight chats, with an 8 MiB total limit.

## [0.1.5] - 2026-12-22

### Added

- Desktop: connect or disconnect ChatGPT plan usage ("Continue with ChatGPT")
  and OpenRouter via browser OAuth from first-run chat setup or Settings >
  Models, and switch between ChatGPT plan and OpenRouter models per job or per
  turn.
- Desktop: live collapsible organizer activity log in Profile, inline quick notes on People profiles, and Chat shortcuts on Profile and People to update or collapse memories in conversation.

### Changed

- Desktop: the chat composer's model and thinking pickers are combined into a single two-column popover with searchable single-line models on the left, thinking levels on the right, and keyboard hints below.

### Fixed

- Desktop: removed the redundant `Organizing…` label next to the spinning Organize button.
- Desktop: clicking Retry after a chat refresh now removes the stopped turn and later turns in place instead of keeping the old turn above the new one.
- Desktop: stopping a reply now releases prompts waiting to steer into it so they send as the next message instead of staying stuck in Sending.

## [0.1.4] - 2026-12-22

### Added

- Desktop: switch the chat model from the composer across turns.
- Desktop: configure the server decision model under Settings > Models.
- Desktop: shows an in-app notification in the bell when another chat asks for
  an approval, choice, or secret, and clears it when you open that chat or
  answer the prompt.
- Desktop: routine runs on a chat now appear right away with their separator and stream thinking, tool calls, and text live as they run.

### Changed

- Desktop: removed Auto thinking routing; chats default to the Chat thinking level from Settings.
- Desktop: redesigned Profile and People views into a cleaner centered editorial layout with chip sections for likes, dislikes, and places visited, hairline lists with hover actions, section filter pills, and monogram avatars.

## [0.1.3] - 2026-12-22

### Added

- Desktop: shows an OS notification when the assistant is waiting for user
  input such as a secret or a choice and that chat is not on screen, instead of
  checking alerts or reading it as a voice note.
- Desktop: removes delivered OS notifications for a chat or alert when you open
  or focus it in the app, or answer its prompt, without clicking the banner.
- Desktop: added an Integrations section inside Settings > Apps to configure a Composio Platform API key, plus live search to connect any Composio app directly under Apps.
- Desktop: OpenUI blocks support `Image` photos and interactive `Map` + `Pin` views synced with `$state` filters and cards.
- Desktop: saved OpenUI dashboards appear in a `Dashboards` left-panel group (hidden until one exists), open full-pane, and include a collapsible linked-chat bar to update them in place.
- Desktop: OpenUI dashboards can load and refresh live read-only data with
  `Query(...)` and `@Run(...)`.
- Desktop: top-level Profile view showing and editing your timezone (with automatic OS timezone sync on connect and manual override), current location, saved places, structured profile sections, and profiles of people with their relationships.
- Desktop: replies in Simple mode now show the collapsible steps toggle so you
  can list and inspect the commands and tool calls that ran, along with their
  arguments and output.

### Changed

- Desktop: scheduled routine runs now display a horizontal separator between runs in the chat.
- Desktop: Composio under Settings > Apps > Integrations always uses your own Platform API key instead of a shared server key.
- Desktop: saved tool steps for memories, skills, and habits recognize both Markdown and older JSON tool outputs when inferring fallback step labels.
- Desktop: OpenUI maps now use keyless OpenFreeMap vector tiles via MapLibre GL
  instead of CARTO raster tiles.
- Desktop: the dashboard chat drawer now reuses Thingy's chat composer, loads
  linked chat history, and refines card and drawer layout.
- Desktop: unpicked model rows in Settings > Models now show `(default)` on
  their picker button so inherited defaults stand out from explicit picks.
- Desktop: live voice mode is disabled for now and its controls are hidden from the bar, shortcuts, avatar menu and Voice settings.

### Fixed

- Desktop: a bot the assistant creates, edits or deletes in chat shows up in
  the sidebar and the Bots page right away, without reopening Bots.
- Desktop: bar and category chart labels wrap and fit inside their slots without overlapping, and value axes size their margin and tick steps to fit currency labels.
- Desktop: OpenUI maps now load vector tiles cleanly in the macOS app and use
  the readable OpenFreeMap Fiord dark basemap instead of a blank dark canvas.

## [0.1.2] - 2026-12-21

### Added

- Desktop Appearance now switches between Classic light and Classic dark with your system. Existing theme choices stay in place until you select System.
- Desktop chats show the local time beneath each prompt and reply, with the full date and time on hover.

### Changed

- Desktop Settings now groups related controls, highlights the current page and keeps navigation available in narrow windows. The Secrets form shows where each value can be sent.
- Desktop: unified connected MCP servers into the Connected section under Settings > Apps (and the Settings sidebar/overview) instead of showing a separate Your MCP servers section.
- Desktop: removed the bundled local server ("Run on this Mac") and Postgres sidecar so the desktop app stays lightweight and always connects to a hosted or self-hosted server (including local Docker).
- Desktop: Settings > Apps now suggests only Composio alongside Fastmail.

## [0.1.1] - 2026-12-21

### Added

- Desktop: Thingy has its avatars back. Pick Pager, Clay or Jelly in Settings,
  Appearance; it sits in the sidebar and beside the prompt, and plays its
  thinking loop while a reply runs.
- Desktop: the app can reach a server by its iroh endpoint id, from any
  network, when `THINGY_SERVER_URL` is `iroh:<endpoint id>`. A URL works as
  before.
- Desktop: `THINGY_SERVER_URL` set when the app starts picks the server, before
  the one the app was built with.
- Desktop: Thingy can answer with an interface instead of a wall of text. A
  reply can now show cards, numbers, lists, tables, bar charts, notices and
  short forms in the look of your skin, drawn as the reply streams in.
  Clicking a button or sending a form puts your choice in the chat as your
  next message.
- Desktop: an app with no assistant yet opens on a connect screen. "Create my
  assistant" opens the website, and the address the website shows (`iroh:` and 64 letters and numbers) is pasted there to
  connect, with no restart.
- Desktop: a `thingy://assistant?address=iroh:...` link connects the app the
  same way as pasting the address.
- Desktop: Settings, Thingy server shows the assistant's address and this
  app's key with Copy, and Change returns to the connect screen. An address
  set with `THINGY_SERVER_URL` when the app starts is shown and cannot be
  changed there.
- Desktop: on a Mac, the assistant can use the screen, keyboard and mouse
  when its server asks. While it works, a strip at the top of the screen
  says what it is working on with a Stop button, a glowing ring shows where
  it clicks, and pressing Escape twice also stops it.
- Desktop: when the assistant needs Accessibility or Screen Recording on a
  Mac, the main window says so with a button that opens the right page of
  System Settings.
- Desktop: a mic button in the chat prompt. Press it and speak, and your words
  appear in the prompt as you say them; press it again or Esc to stop, then
  edit and send. macOS asks for the microphone the first time, and the button
  says so plainly when your assistant has no voice set up.
- Desktop (macOS): hold Control+Space anywhere to tell Thingy what to do
  on your Mac, and let go to send. A companion beside the pointer shows
  that it is listening, your words, what Thingy is doing and its short
  reply, with Stop. Escape twice also stops it. When macOS switches input
  sources with Control+Space, the key is Option+Space.
- Desktop (macOS): Thingy can start on a request while you are still
  talking, and corrects course when you add more before letting go.
- Desktop (macOS): asking to use your Mac, or to send an email, shows in
  the companion with Allow, Always and Deny, so the chat window can stay
  closed.
- Desktop (macOS): live mode is on. Tap Control+Space twice to talk with
  Thingy out loud: it listens, answers, and listens again until you tap
  twice more or press Escape twice. Talking over Thingy stops it and
  starts your next message.
- Desktop (macOS): Settings has a "Let Thingy use this Mac" switch, on by
  default. Off, the assistant cannot see or use the Mac and its Mac tools go
  away until you turn it back on.
- Desktop: Thingy's little robot stays on screen, in the bottom right corner
  by default. It blinks at rest, its mouth follows your voice while it
  listens, and a chip beside it says what it is doing. Click it to talk,
  drag it anywhere, and right click for Talk, Hide and Open Thingy. Hide
  tucks it into the screen's edge as a small tab. On a Mac it shows on every
  Space and over full-screen apps.
- Desktop: Settings, General has "Show the assistant on screen", and the
  quick chat bar has Show avatar and Hide avatar.
- Desktop (Mac): words show in the bar as you speak while you hold Option,
  muted until they settle.
- Desktop (Mac): the Mac access sheet has a third step, Microphone, whose
  Allow asks macOS or opens its page in System Settings.
- Desktop: a Live button in the bar starts and leaves live mode with a click.
- Desktop (macOS): the assistant can list Chrome's tabs, open pages, and read,
  click and type in pages by their elements, in the Chrome you already have
  open. The Mac access sheet has an optional Chrome step that checks Chrome
  and turns on its Allow JavaScript from Apple Events switch.
- Desktop: each app's page in Settings lists its tools in groups: those that
  run without asking, those that ask first and those that always ask because
  they send or delete. Each tool can be set to Allow or Ask, and letting one
  that sends or deletes run without asking takes a confirm.
- Desktop: an added MCP server's page groups its tools the same way, by what
  the server says each tool does.
- Desktop: This Mac has its own page under Apps, where each of the Mac's
  actions can be set to Allow or Ask.
- Desktop: in live mode, short commands run on the Mac at once with no
  model: "scroll down", "scroll up 3 times", "next tab", "new tab", "close
  tab", "go back", "zoom in", "open Safari", "press command shift T",
  "click", "type hello", and "again" or "a little more" after a scroll.
  They run only while "Let Thingy use this Mac" is on.
- Desktop: other requests in live mode drive the Mac step by step while the
  reply is still being written, and the reply streams in as text.

- Desktop: Settings, General, "Live engine" picks what hears you and
  answers in live mode: ElevenLabs with the server's model (the default), or
  OpenAI Realtime, which answers in text and drives the Mac itself. An
  engine the server is not set up for is shown but cannot be picked, with
  what it needs.
- macOS: when you ask Thingy to connect Fastmail, the Mac opens its sign-in in
  the browser and finishes connecting, and the chat shows "Connecting
  Fastmail" then "Connected Fastmail". Apps refreshes once it is done.
- Desktop (macOS): three quick taps of Option start live mode from anywhere, and three more leave it. Two taps still open Thingy, and the bar's hints and the keyboard shortcuts list show ⌥⌥⌥.
- Desktop (macOS): in live mode the Mac sends a picture of the screen with
  its elements whenever the pixels change, without Thingy's own windows or
  the pointer.
- macOS: Thingy runs the assistant's shell commands with your login shell,
  in your home folder by default, and stops everything a command started
  when it runs out of time.
- Desktop: Search the memory graph, explore connections, inspect their sources and history, edit relationship labels and merge duplicate entities.
- Desktop: audit memories alongside their sources, build relationships by hand or in batches, and mark facts as reviewed.
- Desktop: Open a chat from the notification bell when its reply finishes in the background.
- Desktop: follow memory runs in Improve, see which relationships and search topics were saved, and pause or retry a manual run.
- Android and iOS: Connect to your assistant, browse chats and send text messages.
- Desktop: Scroll through older sidebar chats one row at a time.
- Desktop: Motion light is a new theme, with a warm background, pastel highlights and animated lists. Your saved theme stays selected.
- Desktop: Motion dark is the new default theme. Both Motion themes keep the original assistant avatar.
- Desktop, Android and iOS: Scan a server or device QR code with the camera or open a saved image.
- Desktop: set, replace or remove a proxy for a custom HTTP MCP server in Apps.
- Desktop: when Thingy loses its server connection, the top bar shows automatic retries and a Retry now button. The rest of the window dims until the connection returns.
- Desktop: Settings > Webhooks page to configure the server's public URL /
  custom domain and create, copy, enable/disable, edit, or delete inbound
  webhooks.
- Desktop: clicking a routine (or choosing Open chat in its menu or actions)
  opens its dedicated chat.
- Desktop: inline 2D SVG drawings (`svg` blocks) and interactive 3D scenes (`3d` blocks with orbit, pan, zoom, wireframe, animation play/pause, reset, and PNG export) render in chat replies inside sandboxed viewers.
- Desktop: press Cmd+O (Ctrl+O on Windows) in the quick bar or tray menu to
  open Thingy.
- Desktop: the back and forward buttons on a mouse go one page back or
  forward, the same as Cmd+[ and Cmd+].
- Desktop: custom Bots section in the sidebar with collapsible per-bot chat lists, a Bots manager and editor, and bot selection on routines and webhooks.
- Desktop: scroll-position indicator ("Newer chats above") and compact relative timestamps (such as `5m ago`) on sidebar chats.
- Desktop: chats with attached routines show a routine pill in the header with a popover to inspect, run, pause or resume, edit, and delete them.
- Desktop: OpenUI blocks support clickable `ProductRow` items with product thumbnails, prices, and badges.
- Desktop: Settings > Apps offers one-click OAuth Connect for Composio, GitHub, Linear, Notion and Stripe alongside Fastmail.
- Desktop: the machine page offers updates for coding agents (Codex, Claude
  Code, pi, OpenCode, Gemini) next to gh, teacli and flsh, checked hourly
  against their newest release.
- Desktop: click an email listed on an approval card, or press Enter on it,
  to read it inside the app with its sender, recipients, date, attachments
  and body. HTML emails show in a locked-down frame that runs no scripts;
  their links open in the browser, and remote pictures stay hidden until you
  choose Show images.
- Desktop: questions from the assistant show as a card of answers to click,
  in the chat and the tray bar. Press 1 to 6 to pick one, or type your own
  answer. The card stays in the chat showing what you chose.
- Desktop: pictures and files Thingy sends from its server show in its reply,
  and a file card has a button that saves it to Downloads.
- Desktop: on the Mac you can throw the floating Thingy. Let go of a drag
  while moving and it glides on, slows down, bounces softly off the screen's
  edges, the menu bar and the Dock, and can fly onto another display. It
  sticks to an edge it stops near, and stays where it lands. A click still
  starts live mode, and with Reduce motion on it stays where you let go.
- Desktop: the quick bar lists your nine latest chats under a new chat's
  prompt, live mode's included. Press ⌘1 to ⌘9, or click one, to go on with
  that chat in the bar.
- macOS: voice notes in the quick bar. Hold Option, or press the mic button,
  and speak; let go or press the mic again to send your words as a message.
  The bar shows the time and how loud you are while it listens, and Esc
  throws the note away.
- Desktop (Mac): Option+Escape stops what Thingy is doing at once, in any app, as Escape twice does. Both now also work in live mode while Thingy thinks or talks, not only while it uses the Mac.

- Desktop (Mac): new instant commands in live mode, run at once with no model: "quit Slack", "close YouTube" (closes its tabs), "tile left", "tile right", "maximize", "full screen", "pause the video", "skip ahead", "jump to halfway" on YouTube, "launch", "pull up" and "switch to" an app, and sites said aloud such as "open github dot com".
- Desktop (Mac): "undo all of that" takes back what Thingy last did on the Mac, step by step: pages it opened close, text it typed is undone, windows it moved go back, apps it quit reopen, and the app you were in comes back. Saying it again goes a task further back. "Undo that" and "redo that" press Command-Z and Command-Shift-Z.
- Desktop (Mac): live dictation. Say "type ..." or "dictate ..." in live mode and the words go into the field you are in as you speak; the pause at the end finishes it instead of sending a message. "Undo all of that" takes the whole dictation back.
- Desktop: every approval card has a folded "All parameters" section that
  lists each argument the call will send, nested values indented and long
  lists folded. Secrets show as hidden.
- Desktop: the main window's header shows how much of the open chat's context
  window is left, such as "142k left", with what is used and when the chat is
  compacted on hover. It updates after each reply and on chat switch, and
  stays hidden until the server has measured the chat.
- Desktop: Shift+Tab in a chat opens the next chat in the sidebar, pinned chats first, and goes back to the top after the last.
- Desktop: ⌘1 to ⌘9 (Ctrl on Windows) also switch chats from inside a
  conversation, in the bar and in the main window, numbered as the bar lists
  them. Hold the key in a chat to see which number is which.
- Desktop: Settings > Models has Auto-compact: turn it off, or pick when a
  long chat is summarized (50% to 95% of the model's window, at most 100K to
  1M tokens), with the point it gives on the chat model. The header's context
  gauge follows it and says when auto-compact is off.
- Desktop: a file an email carries can be saved from the email reader. Click
  its chip to save it to Downloads under a name not taken there, then Show in
  Finder; when it cannot be saved, the reader says why. Files up to 6 MB.
- Desktop: Settings > Models picks the model that finds memories by meaning,
  with each model's price and size. While memories move to a new model the
  list is greyed out and shows how many have moved; a move that stops says
  why, with Retry and a way back to the previous model.
- Desktop: Memories shows when each memory happened, to the hour, and what kind it is, such as an action Thingy took or a plan.
- Desktop (macOS): Thingy can search Homebrew and install a formula or cask
  on your Mac when you ask. Each install shows a card with the exact command
  and runs only once you allow it.
- Desktop (Mac): Thingy can work in the background. Turn on "Work in the background" in
  Settings and you keep your mouse, keyboard and front window while Thingy works in another
  app: it presses buttons and types through accessibility, sends keys and clicks to that app
  alone, uses Chrome pages through their own script, and opens apps behind your window.
  Screenshots show that app's window even when yours covers it, with the privacy shield
  applied.
- Desktop (Mac): when a step needs the real pointer, such as a drag, or your window covers the
  spot, Thingy tells you instead of clicking on your window. "Bring apps forward when needed"
  lets it bring the app to the front for that step instead.
- Desktop (Mac): the strip, the live pill and the assistant's chip say when Thingy works in the
  background and in which app.
- Desktop: live mode acts before you finish talking. In "open the
  calculator, then open Notes, then ...", each instant command runs as
  soon as "then" (or "y luego") is heard, in the order said. "No wait",
  "I mean" or "stop" drops the steps that have not run yet, and the rest
  of what you said goes to Thingy once you pause.
- Desktop: more instant commands in Spanish ("abre Safari", "baja",
  "sube", "siguiente pestaña", "nueva pestaña", "atrás"), and "open the
  calculator" works with "the".
- Desktop (macOS): when you click, type, scroll or move the mouse while
  Thingy works on the Mac in live mode, it pauses before its next step and
  the capsule says so. Say "go on" to let it continue, or say something
  else to ask for something new.
- Desktop (macOS): Settings > Thingy server takes optional Composio, Firecrawl
  and ElevenLabs keys when Thingy runs on this Mac, for connected apps, web
  search and page reads, and live voice. They are kept in the Keychain, and
  the server on this Mac starts again when one changes.
- Desktop (macOS): Thingy can run its own server on your Mac. On the setup
  screen pick "Run on this Mac" and paste your OpenRouter key, or switch any
  time in Settings > Thingy server. Your chats and memories stay on the Mac,
  and the key is kept in the Keychain. Connecting to your server stays the
  default, since routines and connected apps then keep running while the Mac
  sleeps.
- macOS: Thingy saves files the assistant sends to your Mac once you allow it,
  making missing folders and keeping any file already there.
- Desktop: adding an MCP server under Apps offers every sign-in method (none,
  OAuth, bearer token, custom headers, basic) and can change it later with
  Change sign-in.
- Desktop: MCP servers can be added as a command (stdio) that runs on this
  Mac or on the Thingy server. Apps shows whether its process is running or
  why it stopped. A Mac-run server works while this Mac is linked to Thingy.
- Desktop: adding an MCP server takes an optional token, for servers that give
  you one instead of a sign-in.
- Desktop: rename an added MCP server from its page in Settings > Apps,
  without removing and adding it again.
- Desktop: Apps can refresh a custom MCP server's tools without removing it, from a button on its row, in its page header, or "Refresh all" for every connected server. Tools you turned off stay off, your Allow and Ask choices stay, and new tools come in on.
- Desktop: custom MCP servers show their site's icon in Apps and on the server's page.
- Desktop: each memory has a History fold with its earlier versions and why
  they changed, and a Forgotten chip lists what Thingy learned was no longer
  true.
- Desktop: "Learned in a chat" on a memory opens that chat at the moment it
  was learned, briefly highlighted. A memory whose chat was deleted says so.
- macOS: Memories can be sorted newest first or oldest first, grouped under
  day headers, as well as by topic. The choice is kept between launches.
- macOS: pictures you send in a chat open in the image viewer when clicked.
- Desktop: the main window shows what is left of the assistant's OpenRouter
  credits at the top right, as Beep does. It updates after each reply and
  opens to the balance in cents with what was spent. It stays hidden when the
  server cannot say.
- Desktop: cards in chat can ask you to decide item by item. Each row has its own options (such as keep, archive or trash) with the assistant's suggestion picked first; your picks are kept when you switch tabs, and one send tells the assistant every choice in plain words.
- Desktop: Settings has a Models page where the assistant's owner picks the
  model for chats and the one for live mode and voice, from a short list of
  fast OpenRouter models or any OpenRouter model id.
- macOS: the paused strip has a Continue button, and sending "go on" or "continue" in the chat lets a paused task go on.
- Desktop: in live mode, "open github.com" opens the site at once.
- Desktop: the credits popover shows which provider served the last reply.
- Desktop: Settings > Models > Providers sets how the chat model picks
  among OpenRouter's providers: zero data retention, allowed quantizations,
  sort, fallbacks, and preferred, allowed and ignored providers. It lists
  the providers serving the model and which of them pass.
- Desktop: a prompt queued while a reply runs has a Send now button, and ⌘Return sends the first one, stopping the reply and running it right away.
- Desktop: select text in a chat message and press Q, or click the "Quote"
  chip by the selection, to quote it in the prompt. Quotes go after what is
  typed and stack in order.
- Desktop: Command-backslash (Ctrl+\ on Windows) collapses and expands the sidebar.
- Desktop: editing a routine offers "Suggest a name", which fills in a short
  title made from what the routine does. Save keeps it as the routine's name.
- Desktop: Settings > Models shows what each job uses (chat, live voice,
  background and memory search), each with a model picker and the host that
  served it last.
- Desktop: Settings > Models lists the hosts of every model the jobs run on,
  one card per model with filters for precision, zero data retention,
  fallbacks and sort, a host search, and hosts grouped as preferred (drag to
  reorder), also passing, and filtered out with the reason. Each host can be
  set to Any, Prefer, Only or Skip, and the card shows its calls per host
  over the last 24 hours. Jobs on the same model share its settings.
- Desktop: the usage popover shows which hosts served the chat's background
  work and each model's calls over the last 24 hours.
- Desktop: when a command the assistant runs asks for a password or code, a
  card in the chat shows exactly which command will receive it and where it
  runs; what you type goes straight to it, without the assistant seeing it.
  Secrets for commands on your Mac never leave the Mac.
- Desktop: the assistant can run interactive commands on your Mac when Run
  commands and use files is on.
- Desktop: Settings > Secrets lists the hosts each secret is always allowed
  on, with Remove to take one back so its next use asks again.
- Desktop (macOS): commands the assistant runs on the Mac can use saved
  secrets. The Mac gets placeholders only; the server swaps in real values
  for the hosts each secret allows.
- Desktop: Settings has a Secrets page for tokens the assistant's commands
  can use by name, each sent only to the hosts you allow. Values are
  write-only: the assistant never sees them and Thingy never shows them
  again.
- Desktop: Settings > Apps > Mac lists "Save files", so an "Always allow" on a
  save can be turned off there.
- Desktop: emails the assistant shows appear as a card in the chat; click
  one to read it in full in the reader. Shown files open as sent files do.
  The card stays in the chat's history.
- Desktop: each agent a reply starts shows as its own step, "Agent: <task>",
  that opens to what it is doing while it runs and to its report after. A
  running agent has its own Stop button, and an action it wants to take shows
  its approval card in the reply.
- Desktop: a tool step in the chat says what it did, such as the words it
  searched or the page it read, and clicking it (or pressing Return on it)
  shows what it was called with and what it returned, cut short with Show
  more and a copy button. Passwords, keys and card numbers stay blanked.
- Desktop: a thinking picker in the chat prompt of the main window. Auto
  stays the default; Off, Low, Medium or High fixes how long Thingy thinks
  in that chat until you change it, and Retry keeps it.
- Desktop (macOS): the assistant can send you a file from your Mac in the chat when
  you ask for it, read by Thingy on the Mac.
- Desktop: the line under a running reply says "Compacting the chat" while Thingy summarizes a long chat, with how long it has taken.
- Desktop: a message sent while a reply runs can be taken back before the
  reply reads it: x drops it, Edit puts it back in the prompt, and Up in an
  empty prompt takes back the last one. One the reply already read stays,
  and the app says so.
- Desktop: the OpenRouter credits popover shows what the account spent today,
  this week, this month and in all, and the open chat's cost, input, cached,
  output and reasoning tokens and model calls, with its background work and
  its last reply on their own. It reads again when opened and after each turn.
- Desktop: an "Open OpenRouter credits" button in the popover opens
  OpenRouter's credits page; it has the keys when the popover opens.
- Desktop: Settings has a Speaking language choice. Keep Automatic, which
  follows what Thingy knows about you, or pick the languages you speak to
  Thingy, such as English only, so voice is never heard as another language.
- Desktop: live mode plays short, quiet sounds when it is ready, takes a
  request, is done, stops or fails, never while you talk. Settings,
  General, Voice sounds turns them off.

### Changed

- Desktop: Thingy opens in its own green and coral look again, with rounder
  corners, the coral Thingy mark in the sidebar and your prompt as a bubble on
  the right. The other skins are still in Settings, Appearance.
- Desktop: group chats are switched off for now. The chat lists show only
  your own chats and ⌘G no longer starts a group.
- Desktop: the chat starts simple. The prompt is a card at the bottom with a
  Send button, a new chat greets you with a few things to ask, and shortcut
  keys, model names and run details stay hidden. Settings, Appearance, "How
  much to show" brings everything back.
- Desktop: interface blocks in a reply now run on the official OpenUI runtime.
  A block can keep state, so a menu or a switch changes what the rest of it
  shows without another message, and it can count and add up its own numbers.
  A button can open a web page in the browser or do several things in a row,
  and blocks gain links and tabs. Blocks from earlier chats draw as before.
- Desktop: the app and the assistant are now called Thingy, in the window,
  the menus, the tray, notifications and the chat. In a group, call it with
  `@thingy`.
- Desktop: Thingy keeps its data, settings and logs in new folders of its own,
  so an earlier test install starts fresh and has to sign in again.
- Desktop: links to the app start with `thingy://`, and the variable that
  names the server is `THINGY_SERVER_URL`.
- Desktop: the server is picked from `THINGY_SERVER_URL` as the app starts,
  then the saved address, then the one built in. A released app with none of
  them asks for the address instead of trying a server on this computer.
- Desktop: Thingy has its own icon on macOS, a coral pager face with a pixel
  smile, and a matching menu-bar icon.
- Desktop: the main window opens at 960 by 720, centred, and can be made as
  small as 720 by 520. On a small screen it opens at most 90% of it.
- Desktop (macOS): Thingy presses buttons, focuses fields and types
  through Accessibility where it can, so the pointer stays where you left
  it; a real click puts the pointer back afterwards.
- Desktop: the chat input is slimmer, with a smaller avatar, buttons and text.
- Desktop: an approval for an action on several items, such as moving eight
  emails, shows each item as its own row (subject in bold, sender under it),
  three at a time with previous and next buttons and the arrow keys.
- Desktop: a quieter, more compact look: flat grey surfaces, smaller text, a wider sidebar, Thingy's face beside its replies, and colour kept for Allow, Send and Deny.
- Desktop (macOS): at launch, while "Let Thingy use this Mac" is on, Thingy
  asks macOS once for Accessibility and Screen Recording if either is off,
  and shows the bar that opens their pages in System Settings.
- Desktop: the main window opens at the size and place you left it, or at
  the default when that screen is gone.
- Desktop: Thingy picks the model and how long it thinks for every message.
  Settings no longer has a Models page, the chat no longer shows model names
  or the model chip, and Rerun sends the prompt again without a model menu.
- Desktop (macOS): setting up Mac control is now a short step-by-step sheet. Allow on each step
  adds Thingy to the Accessibility or Screen Recording list, shows the macOS prompt and opens
  the right page of System Settings, and each step gets a check mark as soon as it is on. The
  sheet offers to reopen Thingy when Screen Recording needs it, and Settings > General has a
  Set up Mac access row that opens it any time.
- Desktop (Mac): hold Option in the open bar to talk, and let go to send. It
  starts after a quarter of a second, so a tap or Option with another key
  never records, and Thingy can start on a whole request before you let go.
- Desktop (Mac): tap Option twice in the open bar to start live mode, and
  twice again to leave it. A single tap no longer starts live mode, and
  Option twice no longer hides the bar while you are in it: Escape does.
- Desktop (Mac): the orb in the bar lights up as soon as you hold Option.
- Desktop (Mac): the Control+Space and Option+Space shortcuts for talking
  from anywhere are gone. Open the bar with Option twice and hold Option
  instead.
- Desktop: the robot replaces the orb outside the quick chat bar for live
  mode, its approvals and new messages.
- Desktop: once a message is sent by holding Option, live mode keeps listening after every reply until you leave, and you can talk over a reply read aloud.
- Desktop: Thingy no longer reads replies aloud by default. Live mode replies stream as a short line beside the assistant on screen, which hides after a few seconds or on a click; "Speak replies" in Settings turns the voice back on.
- Desktop: the approval card's Always button reads "Always allow this tool".
- Desktop: the chat uses more of a wide window, in a column up to 880px that starts beside the sidebar, and a reply's text, steps and the message it answers sit closer together, so a conversation reads denser.
- Desktop: live mode stays on until you leave it, instead of ending after
  2 minutes of quiet. It still ends after 30 minutes with nothing said.

- Desktop: live mode sends what you said after 1 second of quiet instead of
  1.5. Settings, General, "Pause before sending" picks 0.6, 1 or 1.5
  seconds, and the server settles your words just before that pause ends.
- Desktop: the Rerun action under a reply is gone, and Copy sits a little lower so it no longer crowds the sources and suggestions above it.
- Desktop: while live mode runs with the bar hidden, a small panel at the
  top of the screen shows what you say and Thingy's reply at once: your
  words as they are heard, the reply as it is written, and a short status
  while Thingy works. It never takes the keyboard from the app you are in,
  a click on it keeps live mode going, and its x button leaves. The avatar
  keeps only its face and its cards while the panel is up.
- Desktop: the live dock in the bar shows your words and Thingy's reply on
  two lines.
- Desktop (macOS): in live mode with the bar hidden, Thingy's avatar glides to the top centre of the screen, under the menu bar and the notch, and becomes a dark pill: it says Listening, then grows to show what you say and Thingy's reply beside the robot. It glides back to where you left it when live mode ends.
- Desktop (macOS): when Thingy clicks or scrolls on the Mac, your pointer
  stays where you left it. It presses the element through accessibility, or
  sends the click to that app's window alone, instead of moving the pointer
  and clicking for real.
- Desktop (macOS): typing through accessibility checks that the text showed
  up in the field, and sets the field's whole text when the app ignores the
  selection, before falling back to typing keys. Return and Escape use the
  focused field's own confirm and cancel when it has them.
- Desktop (macOS): live mode's capsule says "Starting…" with a spinner until
  the microphone sends sound, then its dot turns green and breathes and the
  ready sound plays, so you know it hears you.
- Desktop (macOS): while live mode works with a connected app, the capsule
  says what it does next to the app's logo, such as "Checking your Outlook
  inbox", instead of the raw tool call.
- Desktop: Escape goes back one step in every window. It closes the top
  reader, sheet, menu, picture or notifications first, then goes back a
  page, and only closes the window when there is nothing left to go back to.
- Desktop: Improve replaces the manual Audit form. Run the agent on the full list or a filtered selection and optionally let it check email and Slack.
- Desktop: Apps, Chats and other lists now fill the window vertically without an inset frame.
- Desktop: Chat shows the server name beside each custom MCP tool call.
- Android and iOS: Chats now use the desktop theme, welcome prompts and message styles. Search chats by title and read formatted replies.
- Desktop: Rename and Change sign-in now sit beside their values in app details.
- Desktop: Long tool lists scroll separately in Apps, keeping connection details and actions within reach.
- Desktop, Android and iOS: Scanning a server or device QR code connects immediately without typing an address or tapping Connect.
- Desktop: New chats suggest tasks based on your memories and recent activity. Using a suggestion refreshes the choices for your next chat.
- Desktop: Tool lists fit whole rows and move one row per mouse wheel tick. Trackpad scrolling snaps to the nearest row.
- Desktop: you can see the proxy URL as you type when adding or editing an MCP server.
- Desktop: expanded Mermaid and SVG views support double-click zoom, trackpad pinch and Ctrl/Cmd+scroll zoom at cursor, two-finger touch pinch/pan, actual-size (1:1) toggle, macOS window-chrome header inset, and live skin refresh.
- Desktop: show 10 visible chats in the sidebar Chats list and make mouse wheel and trackpad scrolling faster and more responsive.
- Desktop: reopening the quick bar with Option twice keeps the last view left
  open, including an open chat or the new-chat view. Pressing Escape in an open
  quick-bar chat returns to the new-chat view before hiding the bar.
- Desktop: removed the optional Composio API key from local server settings; connect Composio and other services as custom MCP servers instead.
- Desktop: a click on Thingy's robot opens the quick bar at once, and the robot
  glides over to sit just left of it; it goes back to its spot when the bar
  closes. The bar opened with Option twice brings the robot beside it too. A
  double click on the robot starts live mode.
- macOS: Flick the floating avatar to send it gliding across the screen. It bounces softly and settles into place near an edge.
- macOS: Throw the avatar at a screen edge and it stays there without bouncing back.
- Desktop: repeated calls of the same tool in a reply show as one step with a count, such as "Outlook move message ×22", which opens to each call. A batch call shows how many items it acts on.
- Desktop: a reopened chat names app steps the same way as while they ran.
- Desktop (Mac): "open YouTube" brings forward any YouTube tab already open in Chrome instead of opening another, and a blank new tab in front takes the page.

- Desktop (Mac): saying "stop", "cancel" or "abort" over a turn in live mode stops it as soon as it is heard, without waiting for a pause, and the Mac stops before the server hears of it.
- Desktop (Mac): stopping a turn, or taking over the mouse or keyboard, now cuts off text Thingy is typing partway instead of letting it finish.
- Desktop (Mac): in live mode, a correction said while Thingy works ("no, the other one") now goes into the task it is doing instead of cancelling it and starting over. What it was saying stops at once, and anything it planned before the correction is dropped.
- Desktop (macOS): the assistant's screenshots no longer show Thingy's own
  windows, such as the avatar and the bar.
- Desktop: creating or configuring a bot opens a compact modal sheet over the current view instead of a full-page form, tucking model, built-in tools, note, and routines under "More options".
- Desktop: Open in window is gone from the sidebar's chat menu, the quick bar's hints and its chat list, and ⌘O no longer does it.
- Desktop: Settings > Models > Auto-compact takes a typed share of the window (10 to 100%) and a typed cap (8K to 10M tokens, such as 180K or 1.5M) next to the quick picks.
- Desktop: the OpenRouter credits popover's "Last 24 hours" rows drop the host names. Each row is one line: the model on the left and its call count on the right.
- Desktop: Ctrl+Tab opens the next chat in the sidebar and Ctrl+Shift+Tab the one before, as with browser tabs; Shift+Tab moves focus again.
- Desktop: sending a message while an approval card waits denies the card and sends the
  message at once, instead of queueing it until you answer. The card reads "Denied: you
  sent a new message".
- Desktop: Thingy is the personal assistant again. The window opens on a new
  chat once signed in, or on the page that signs in, and the sidebar lists
  chats, Memories, Routines, Skills, Apps and Settings.
- Desktop: projects, agents, machines, terminals, review and research are out
  of the window's navigation, its settings and the shortcut list. Command N
  starts a chat.
- Desktop: steps for commands and files run on a device read as what they did there, and a
  picture sent with `send_file` shows as a picture. Older chats keep their steps.
- Desktop: group chats are gone. The chat lists, the sidebar and the
  notifications show only your own chats, and there is no way to start,
  join or invite to a group.
- Desktop: clicking a step in a reply shows its whole command or target when it is too long to fit.
- Desktop: a reply's thoughts and tool calls fold under one line per run, such as "Thought for 21s · Ran 8 commands, used 2 other tools (1 failed)". While it works, the chat shows that line, what Thingy is thinking now and the call running; a click opens the steps, and a failed last call stays in view.
- macOS: live mode sends what the Mac shows along with what you said, read while you talk, so Thingy can act without first looking at the screen.
- macOS: after a click, typing, a key or opening an app, Thingy waits only until the screen changes (at most a moment) and sees the result at once, instead of a fixed pause.
- Desktop: the context gauge after the chat title counts down to when the chat compacts on its own, such as "72k to compact", instead of the whole model window.
- Desktop: the context gauge in the chat header shows the tokens the chat has used, such as "36k", instead of what is left before it compacts.
- Desktop: saved memories no longer appear as chips under a reply; they show in Memories once the turn ends.
- Desktop: Settings > Models lists hosts only for the models your jobs use; the internal screen picker and image description models no longer get a card.
- Desktop: cards for installing a program or a skill offer only Allow and
  Deny, since each install asks again.
- Desktop: Speaking language in Settings is one dropdown instead of a row of
  buttons. It shows your choice, searches the languages, and still lets you
  pick several or keep Automatic.
- Desktop (Mac): while Thingy works in the background, moving the mouse or using your own apps
  no longer pauses the task; a click, key or scroll in the app Thingy works in still does.
  Option-Escape, Escape twice and "stop" still stop everything.
- Desktop (macOS): live mode always shows at the top of the screen as Thingy's pill, however it started (a click on
  Thingy, three Option taps or the bar), and the bar steps aside. The pill holds one line beside Thingy: your words as
  you say them, the ones still being heard greyed, then Thingy's reply in their place.
- Desktop: live mode listens the whole time it is on, while Thingy works on the Mac and speaks too. One transcription runs for all of it instead of a new one each turn, and words heard while Thingy works show in the pill at once.
- Desktop: talking while Thingy works stops what it is doing and acts on the new words, so "no, the other one" or "also open Slack" work mid-task. "Stop", "cancel", "para", "cancela" or "never mind" only stop it. The pill says "Stopped".
- Desktop: a dot in the live pill stays lit while live mode hears you.
- Desktop: live mode always starts a new chat, whether from the assistant on
  screen, three taps of Option or the bar. Everything said until you leave
  live mode stays in that chat.
- Desktop (macOS): Settings splits Mac access into two switches, "Run commands and use files" and "See and control the screen", so Thingy can run commands on your Mac without taking control of it. Running commands needs no Accessibility or Screen Recording permission. "Work in the background", "Bring apps forward when needed" and the privacy shield show under the screen switch. If "Let Thingy use this Mac" was on, both start on.
- macOS: the assistant's shell commands load your `.zshrc` as well as your
  `.zprofile`, so your aliases and PATH apply, and anything your profile
  prints is left out of the output.
- Desktop: adding an MCP server starts at its URL and names it after the site, such as "Notes" for `https://notes.example.com/mcp`, until you type a name.
- Desktop: a custom MCP server's tools have no cap; the counter shows how many of all its tools are on.
- Desktop: Settings > Models lists every job in its own row with what it
  does, the host that served it last, its model picker and a thinking level
  picker. A job without a pick shows "Same as Chat", "Same as Memory keeper"
  or "Same as default". The thinking picker offers only the levels the
  chosen model supports.
- Desktop: Settings, Models picks each model from a searchable dropdown over
  every OpenRouter model that writes text and calls tools: type "astra" to
  find GPT-6.3 Astra, or a full vendor/model id to try one not listed.
  Recommended models come first with how soon they start answering, and each
  row shows the price in and out per 1M tokens and the context. The page
  shows the running model's details, a Test button that tries it and reports
  how fast it answered, and why a model that cannot run with the privacy
  settings was refused.
- Desktop: while a reply writes, an accent dot breathes at the end of its text.
- Desktop: while a reply runs, a soft light circles the chat window's message box.
- Desktop: a message you send pops up from the message box; opening an older chat shows its messages without it.
- Desktop: buttons go down the moment you press them and spring back when you let go, instead of
  sinking slowly. With reduced motion on, they only change colour.
- Desktop: a step that starts while you watch rises into place, and when it
  finishes its spinner fades as the check draws itself. Reopened chats show
  plain checks.
- Desktop: chats can no longer be shared. "Copy share link", "Stop sharing" and the Share action in the chat list are gone.
- macOS: in the quick bar, Option must be held for 3 seconds before a voice note starts recording, so a short hold by mistake records nothing.
- Desktop: a form in a chat card locks once sent and shows what it sent.
- Desktop: Option no longer starts voice. Two taps open or hide the bar, also from inside it; only a double click on the avatar starts live mode. In live mode Option still talks, interrupts and leaves.
- Desktop: Thingy looks the same everywhere: the pager robot that floats on
  the desktop now also greets you on the welcome screen and sits in the
  sidebar, beside the prompt, beside replies and on the sign-in screen.
- Desktop: Pager is Thingy's only avatar. Clay, Jelly and the avatar picker in
  Settings, Appearance are gone; a saved Clay or Jelly pick shows Pager.
- macOS: live mode's pill text is larger and brighter, shows up to four lines, and no longer fades its first line.
- Desktop: the chat header pins and unpins with a pin icon instead of a Pin or Unpin button; a pinned chat shows it in the accent colour.
- Desktop: "close this tab" in live mode goes to the server, which closes it
  only when a browser is in front and checks that it closed.
- Desktop: a prompt typed while a reply waits on an approval, or before it has
  started, now goes into the reply as soon as it carries on, instead of
  waiting for the whole reply to end.
- Desktop: the collapsed sidebar is a slim rail of same-size icons: the sidebar button, New chat and Search at the top, the pages and Settings at the bottom, with a label and shortcut beside each icon on hover. Recent chats show in the open sidebar only.
- Desktop: New chat sits above Search in the open sidebar.
- Desktop: Apps has its own icon in the sidebar instead of a plus.
- Desktop: Settings, Models shows each model maker's real logo, such as
  OpenAI, Claude, Gemini, DeepSeek or Grok, instead of a coloured letter, and a
  plain model mark for a maker it has no logo for.
- Desktop: an app, MCP server or This Mac without a logo shows a plain icon
  instead of its first letter, and a live mode row with no app or picture
  shows an icon for what it is.
- Desktop: Skills shows "Off: unused for 30 days" under a skill the server
  switched off. Turning it back on keeps it on for another 30 days.
- Desktop: a new routine left without a name is named by Thingy from its task.
- Desktop: provider routing changes save as soon as they are made.
- Desktop (macOS): in live mode, with "Let Thingy use this Mac" on, Thingy
  watches the screen and tells the assistant each time it changes, so the
  assistant sees a page finish loading instead of guessing.
- Desktop: the connect screen explains how to start your own server and get
  its address, in place of the Create my assistant button.
- Desktop: the approval card's "Allow for this session" button is now "Allow
  in this chat".
- Desktop: Settings splits General into General, Computer, Privacy and Voice pages, with small headings over related rows. On macOS, the screen's options sit indented under its switch, and the privacy shield's blocked apps are a short list with the add field last.
- Desktop: the sidebar's chat list moves one chat per mouse wheel click, with a short glide, and a trackpad scroll settles on a chat.
- macOS: the page the browser shows after connecting an app now matches Thingy, with a clear connected or cancelled state, in light and dark.
- Desktop: the website sign-in screen is gone. An app with no account links to
  your phone, joins with a code, or starts the account on this computer, as it
  already did with a self-hosted server.
- Desktop: opening a "Thought for" or "Worked for" row at the bottom of the
  chat scrolls smoothly down so its details show, with no Latest button. Read
  further up, opening one leaves the view where it was.
- Desktop: a card of shown emails or files draws its first ten and a "Show
  all" button when it holds more.
- Desktop: a prompt typed while a reply runs goes into the reply right away,
  shown as your message with a "Sent during the reply" note, with no need to
  stop it. Prompts the reply could not take, or all queued prompts with an
  older server, go out together as one message when the reply ends, never
  one by one. Send now and Command-Return send into the reply.
- Desktop: stopping a reply sends the next queued prompt right away instead of holding it.
- Desktop: the app is the assistant only. The pages for projects, coding
  agents, machines, terminals, review and research are gone, with their
  settings (This computer, Machines, Agent accounts, Credentials,
  Instructions) and their shortcuts.
- Desktop: notifications list what the assistant told you; notes from
  machines and coding agents are gone with them.
- Desktop: search finds chats, memories, routines and settings.
- Desktop: on the Mac, live mode is a black capsule that grows sideways out
  of the notch, centred on it, or hangs from the top edge on a screen
  without one. Left of the notch it shows your words as you say them, what
  Thingy is doing or its reply in one line; right of it, bars that move
  with your voice, or how many steps of a task are done.
- Desktop: a reply with results grows the capsule downward with compact
  rows for the calendar events, emails, places and products Thingy found.
  Clicking a row shows its details and a button to open it.
- Desktop: the main window opens larger, at 1200 by 800, on a screen with room
  for it.

### Fixed

- Desktop: when an app cannot start connecting, Settings, Apps says so on that
  app's row instead of showing nothing.
- Desktop: a reply that thinks, writes, uses tools and writes again shows
  each step where it happened, live and when the chat is opened again. Each
  piece of thinking is its own small Thinking row, and text written after
  tools starts as its own paragraph instead of joining the text before.
- Desktop (Mac): holding Option with a microphone that gives only silence
  now says "Thingy heard nothing" and points to the microphone setting,
  instead of sending nothing without a word.
- Desktop: a chat the server does not have, such as one left behind by a
  spoken message that never reached it, opens as a new chat instead of
  showing "The turn did not finish: not found".
- Desktop: the assistant sees links and buttons on web pages in Chrome and other Chromium apps, so it clicks them instead of guessing from a screenshot.
- Desktop: a screenshot shows the display the front window is on, and clicks at a point land on that display.
- Desktop: a hold of Option is no longer thrown away when the assistant clicks or types on the Mac at the same time.
- Mac: the assistant on screen stays where it was dragged when clicked to talk, when its chip shows and after a restart, instead of jumping back to the bottom right corner of a Retina screen.
- Desktop: Copy and Rerun under a reply sit below its follow-up suggestions instead of
  hiding behind them.
- Desktop: Copy under a reply sits a little below the text, as it does below sources and suggestions, instead of right against the last line.
- Desktop: when a spoken reply fails, the pill and the bar say why, such as running out of model credits, and keep it up long enough to read, instead of "Thingy could not answer".
- macOS: the microphone no longer shows "Listening..." while hearing nothing. A microphone that sends no sound within 1.2 seconds is started again without echo cancellation, which then stays off until Thingy quits, and fails with a message if it still sends nothing. When a headset connects, switches modes or goes away, the microphone starts again on the new device.
- macOS: live mode sends the microphone channel that carries your voice. With echo cancellation on, macOS can hand a headset microphone over as several channels, and Thingy always sent the first, which could be near silent.
- Desktop (macOS): live mode starts listening much sooner with AirPods and
  other Bluetooth microphones. A microphone that stays silent with echo
  cancellation is remembered and opens without it on later launches.
- Desktop (macOS): words live mode has already understood show white in the
  capsule; only the words still being recognised are grey.
- Desktop: Escape closes the email reader after a click in the email,
  instead of leaving the chat behind it.
- Desktop: Improve shows the last known memory counts during a disconnect, retries automatically and resumes live progress when the server responds.
- Desktop: styled the Local HTTP origin display and signing secret checkboxes
  in Settings > Webhooks to match the rest of Settings.
- Desktop: emails listed on an approval card open in the reader again; the app had been dropping which email each row was.
- Desktop: approval card labels such as "Destination id" stay on one line.
- Desktop: the assistant no longer asks its server for projects, machines,
  coding agents or research, which that server does not have.
- Desktop: closing the quick bar with Esc no longer hides Thingy's robot.
- Desktop: on the Mac, dragging or throwing the floating Thingy, or catching
  it in flight, no longer starts live mode. Only a quick click does.
- Desktop on macOS: the floating robot follows your drag, coasts from the speed of your flick and settles after bouncing off screen edges. Dragging or catching it keeps live mode off.
- macOS: Thingy no longer quits when it reads the screen while one of its own windows is in front.
- Desktop: a prompt typed in the quick bar opened with Option twice starts a
  new chat instead of going into the chat live mode last talked in. An earlier
  chat goes on when you pick it, or when you left words unsent in it.
- Desktop: after live mode, a prompt sent from the quick bar shows its reply
  as it comes instead of waiting, out of sight, behind live mode's reply.
- Desktop (macOS): live mode's capsule at the notch shows all of what Thingy
  says. Words too long for the line beside the notch show whole under it,
  over as many lines as they need, instead of being cut off.
- Desktop (macOS): live mode's capsule stays centred on the notch as it grows
  and shrinks.
- Desktop: double-clicking an email on an approval card opens it once, and
  closing the reader puts focus back on the email's row.
- Desktop: a chat with no messages left shows no time in the chat list instead of "Jan 1".
- Desktop (macOS): in live mode, typing an address into Chrome's address bar on a new tab goes in. Typing is checked against the field, and keys sent to the app, then real keys, follow when the text did not land.
- Desktop (macOS): live mode's clicks and scrolls work in Chrome pages again. Each try is checked; when one sent to the app alone changes nothing, a real click or scroll follows and the pointer goes back where it was. A scroll that moved nothing says so.
- Desktop (macOS): saying "open Twitter" or another well known site in live mode opens the site instead of looking for an app.
- Desktop (macOS): input that comes right after one of Thingy's own clicks or keys no longer pauses live mode as if the user took over.
- Desktop: Opening a chat clears its Reply ready notification from the bell.
- Desktop (macOS): allowing or denying an approval card at the end of the chat
  no longer scrolls the chat up and shows Latest; it stays at the end and
  follows the reply.
- Desktop: clicking a button in the chat, such as opening a reply's steps or paging an approval card's items, keeps it where it was instead of scrolling the chat up.
- Desktop (macOS): in live mode, a click no longer fails with "Thingy's own
  window covers it" when only Thingy's main window behind the app, or its
  overlay, sits at that spot. When the avatar really is over part of the
  element, the click goes to a free part of it.
- Desktop (macOS): a click on a spot no longer presses a whole post or card
  around what is there, which clicked the middle of it.
- macOS: when an app accepts Thingy's press on a button but nothing happens, Thingy clicks it for real, and it never clicks through its own pill or Stop strip onto Thingy itself.
- Desktop: a single line in the chat prompt sits level with the avatar, mic
  and send buttons, also after the prompt was dragged taller, in the main
  window and the bar.
- Desktop: the OpenRouter credits popover keeps every "Last 24 hours" row inside it. Each model sits on its own line, cut short with the full id on hover, with its calls and hosts underneath.
- Desktop: on a long web page such as an X timeline, live mode sees the
  buttons of the post in view, so "like the tweet" likes it instead of
  getting lost in posts scrolled away.
- Desktop (macOS): Thingy can list and read Chrome's tabs again with newer
  Chrome versions, which gave tab ids Thingy did not understand.
- Desktop: a PDF or other file Thingy sends opens in its usual app, such as Preview, instead of as text; files named only by an ID get the extension of their type.
- Desktop: 3D scene labels now scale to fit compact, crowded, and zoomed-out views, float above objects instead of covering them, and separate to avoid overlapping.
- Desktop: the quick bar shrinks back to fit short replies instead of keeping
  empty space, and holding Command or selecting text in a reply no longer
  grows the bar to the screen cap.
- Desktop: clicking a button in the chat, such as a card's page arrows, no
  longer nudges the chat as the button springs back from the press.
- macOS: Thingy refuses to click a button that moved, changed or went away since it read the screen, instead of clicking whatever is there now.
- macOS: with Thingy's own window in front, it works on the app behind it instead of failing.
- Desktop: GitHub's logo shows in Apps and on approval cards instead of a dark square on the dark background.
- Desktop: the hosts table in Settings > Models fits the window again; long host names wrap instead of pushing the Use buttons out of view.
- Desktop: in Settings > Models, the model pickers, thinking pickers and Test
  buttons of every job line up in columns.
- Desktop: a long line in the live pill wraps to three lines and keeps the newest words and the end of the reply in
  sight instead of cutting them off.
- Desktop: the live pill shows what is said even when Thingy was hidden before live mode started.
- Desktop (macOS): while Thingy uses the Mac in live mode, the pill says what it is doing instead of a second strip
  showing behind it.
- Desktop: live mode no longer ends by itself while Thingy uses the Mac. Keys and clicks Thingy makes are never taken for a tap of Option or a click on the pill.
- Desktop: one request said with pauses in it goes as one message. Talking over Thingy only starts a new request once it has done something, and only after a full pause.
- Desktop: signing in to an MCP server you added comes back straight to
  Thingy on this computer, through a one-time local address, instead of
  through a website that no longer exists. The browser tab says when you can
  close it, and the sign-in gives up after 10 minutes.
- Desktop: a problem report with no server address to send it to says so,
  instead of trying a website that no longer exists.
- Desktop: the model picker's list in Settings stays inside the window and
  shows full model names instead of being cut off.
- Desktop: with Reduce Motion on, step and progress spinners keep turning, and
  things that used to rise or pop in fade in briefly instead.
- macOS: on a MacBook with a camera notch, the "working on your Mac" strip
  with Stop and the robot's spot stay below the notch when the menu bar is
  hidden or an app is full screen, instead of sliding under it.
- macOS: the live mode capsule and the robot move to the right place when a
  display is connected or removed or its resolution changes.
- Desktop: in live mode, clicking a post's text in Chrome opens the post. A click that only
  highlighted what was under the pointer no longer counts as done, and a real click follows.
- Desktop: paging through the items on an approval card no longer scrolls the chat.
- macOS: using Thingy's own windows (the bar, the main window, the avatar, the strip) while it works on the Mac no longer pauses the task; only clicks, keys, scrolls and deliberate mouse moves in other apps do.
- macOS: a chat task paused because you took over the mouse or keyboard waits
  until you press Continue or say "go on", however long that takes, instead of
  failing after about a minute. Stopping the reply while it waits drops the
  paused action.
- Desktop (macOS): live mode opening a page already open in Chrome brings its tab to the
  front instead of opening a new tab or window.
- Desktop: HTML emails opened from an approval card show their content in
  the reader on macOS instead of a blank white box.
- macOS: when Thingy clicks a button or link in Chrome or another web app, the click lands instead of only highlighting it.
- Desktop: a turn that was stopped or cut off by a server restart shows that under it with Retry when the chat is opened again, not only while it ran.
- Desktop (macOS): a web address typed into the browser's address bar
  opens when Return is pressed.
- Desktop: in the simple look, a long chat title in the sidebar ends with an
  ellipsis before the pin instead of running under it.
- macOS: a step that was running when you sent a message during the reply
  finishes with its check mark instead of spinning forever, and two messages
  sent at once no longer leave an empty "Worked for 0s" line between them.
- Desktop: while a reply runs, every tool it used stays in place between its
  thoughts, done or running, instead of only the newest one showing.
- Desktop: MCP connections such as Stripe use the main site’s favicon when the MCP subdomain has no icon.
- Desktop: an opened "Thought for" row, and the thought being written, push the
  steps and messages after them down instead of drawing over them, in the
  window and the bar.
- Desktop (macOS): a triple click in the chat selects only the paragraph, list
  item, quote line or message line clicked, instead of running on into the
  rest of the reply or the next message.
- Desktop: a reply that was stopped, failed, cut off or had a message sent
  into it keeps showing its thinking and every step as they were, also
  after the chat reloads.
- Desktop: Retry under a stopped reply sends that prompt again, also after
  a message sent during a reply or in a long chat, instead of saying the
  prompt is no longer in the chat.
- Desktop: when Thingy's server can't be reached during a reply, the line under it says so and keeps retrying, and the reply carries on when the server is back, including a reply the server picks up again after a restart, instead of showing "Thinking" forever.
- Desktop: on a Mac, Thingy brings the app it works in to the front before
  clicking, typing, pressing keys or scrolling, so typing into a web form
  from the quick bar goes into the page instead of failing or landing in
  the bar. A web page's fields get real keys, which forms take as typed.
- Desktop: your own messages in a chat show Markdown as replies do, so a
  pasted code block shows as code instead of backticks, and lists, links and
  inline code show formatted. Line breaks you typed stay.
- Desktop: pictures you attach to a message show on the right under your
  message, instead of on the left where they looked like Thingy's.

### Security

- Desktop (macOS): a privacy shield, on by default, keeps passwords and
  secrets on your Mac. Password managers and apps you block in Settings are
  left out of the assistant's screenshots and never read; password fields,
  API keys, tokens, private keys, card and social security numbers are
  blacked out in screenshots and blanked in the screen text the assistant
  reads.
- macOS: the app refuses keys from the assistant that quit an app, close a whole window or log out unless your request asked for that.

### Performance

- Desktop: the code that draws interface blocks loads when the first block
  appears, so a chat without one opens with less to load.
- Desktop: pressing the avatar opens the microphone right away, so live mode
  started from it hears from the first word.
- Desktop: when you pause, Thingy starts working out the step on your
  screen right away, so a one-step request acts as soon as the pause ends.

## [0.8.15] - 2026-11-12

### Changed

- Desktop: "Sync coding agent skills" is off until you turn it on.
- Desktop: a chat code block that holds only one web address, with no language or as text, opens it when clicked, like inline code.

### Performance

- Desktop: opening a session from the board and going back start their move at
  once instead of stalling first on a long session.

## [0.8.14] - 2026-11-12

### Changed

- Desktop: terminals are drawn with Ghostty's engine on the GPU, so
  full-screen programs such as btop, neovim and yazi look and respond as in
  Ghostty, with Kitty images, Nerd Font icons, Powerline shapes and block
  graphics that meet across cells.

### Fixed

- Desktop: the spinner on the "commands running" line above an agent's message
  field turns steadily instead of starting over when the line is drawn again.

## [0.8.13] - 2026-11-12

### Fixed

- Desktop: pull requests and issues on a git host this Mac cannot reach are read through another
  machine with repositories on that host, and "Could not reach" shows only when no machine can.
- Desktop: a git host no machine reaches is tried again every few minutes instead of on every
  refresh, and its failures no longer fill the log.
- Desktop: renaming a coding agent session shows the new title at once in the
  open session, the session lists and the Option+Tab switcher, also on other
  desktops and phones, instead of after reopening the session.

## [0.8.12] - 2026-11-12

### Changed

- Desktop: a new project on GitHub or Forgejo clones into `<folder>/<name>`
  instead of `<folder>/<owner>/<name>`.

### Fixed

- Desktop: Settings, Appearance highlights the picked Board or List.

## [0.8.11] - 2026-11-12

### Added

- Desktop: Home opens on a board with four lanes: Needs you, Working, Ready to
  review and Done today. A project opens on the same board for its own work.
- Desktop: opening a session from the board grows its card into the session,
  and going back shrinks it again. Option-Tab slides to the next conversation,
  and a card that changes lane travels there. None of it plays with Reduce
  motion on.
- Desktop: Settings, Appearance picks Board or List for Home and for
  projects, each on its own. List brings back the sections and rows from
  before the board.
- Desktop: New project has a folder for each machine, filled in with its
  Projects in folder and offering its folders as you type.
- Desktop: a conversation has a thin scrollbar again, with a tick at each
  message you sent. Click a tick to jump to that message, or drag the thumb.
  Hovering a tick shows that message.

### Changed

- Desktop: Running left the sidebar; the Working lane lists what runs.
- Desktop: a project's sections open from its status strip, which gained
  Sessions. The list of sections shows beside a section, not on the board.
- Desktop: a new or imported project goes in each machine's Projects in
  folder as `<folder>/<org>/<repo>`, instead of a fixed `projects` folder.

### Fixed

- Desktop: an offline machine shows when it was last connected, also after
  the desktop restarts, instead of when it joined.
- Desktop: a machine that does not list its sessions in time keeps its rows
  in Agents and is asked again, instead of its sessions vanishing until the
  next change.
- Plan usage shows the weekly limits of single models, such as the Fable only week, next to Opus and Sonnet.

### Performance

- Desktop: an idle desktop starts far fewer background processes. The
  machine's tool and sign-in check runs once for every open connection,
  path checks no longer run `git` for each removed worktree, and idle
  session process and open-file checks run less often.
- The search for checkouts skips media, app and cache folders such as Pictures, Music, Movies and Library, so it is quicker and macOS does not ask for photo or music access.

## [0.8.10] - 2026-11-12

### Changed

- Desktop: sessions are copied when you continue them on another machine
  that is online, no longer in the background. Continuing a session from a
  machine that is off is no longer offered.
- Desktop: a web address written as inline code in a chat reply or prompt is now
  a link, including addresses with an IPv6 host.

## [0.8.9] - 2026-11-12

### Performance

- Desktop: copying other machines' sessions in the background no longer
  causes CPU spikes every minute when the copy cache is full.
- Desktop: a GitHub or Forgejo host that a machine cannot reach is no longer
  asked again for every issue and pull request list. Beep waits a minute
  before trying it again on that machine, then longer up to 15 minutes, so
  startup no longer spends minutes of CPU on failed host commands.
- Desktop: the palette's prompt search reads only a session's new
  transcript entries, once the session has been quiet for a minute, instead
  of rereading whole transcripts every 30 seconds. A slow link keeps the
  pages it already read, and a session that fails to load waits longer
  before the next try.

## [0.8.8] - 2026-11-12

### Added

- Desktop: when a coding agent has replied but a background subagent or
  command still runs, the session shows what it waits for, such as "Waiting
  for 1 subagent · Upgrade all deps · 12 min", in place of "Working". A
  click opens that subagent or the Running tab.

### Changed

- Desktop: a Claude Code turn that was cut off shows a grey "Interrupted" note instead of a message from you.
- Desktop: the Option+Tab switcher lists a session's subagents indented under
  it, in the order they started, each with its own state. A quick Option+Tab
  still returns to the last conversation.
- Desktop: an agent review session is named `Review #<number>` and keeps that
  name. A pull request an agent already reviewed shows Open review, which opens
  that conversation from any window or machine; Review again in the row's menu
  sends the next review to the same session.

### Fixed

- Desktop: spinners and live updates in a window no longer stop when another
  Beep window, such as the bar, hides.

## [0.8.7] - 2026-11-12

### Added

- Desktop: ⌘O in the bar opens the agent session in the main window, also
  offered in the hint row.

### Changed

- Desktop: Coding agents lists live sessions first and folds ended ones under
  a closed Ended group with a count. Open it to see them, each with when it
  last ran. The summary counts live sessions only.
- Desktop: an agent session opened in the bar starts with its Files and
  Changes pane folded. Click the strip or press ⌘2 to show it.

### Fixed

- Desktop: typing `/` or `@` in a project's agent start field, or on the new
  agent page, offers the agent's commands and skills and the project's files,
  as a running session's field does.
- Desktop: a file moved without `git add` shows in the diff as a rename instead of a deleted file and an added one.
- Desktop: on a flaky network the app no longer climbs to several cores of CPU and gigabytes of memory; the networking library kept retrying the same connection paths in a queue that never stopped growing.

### Performance

- Desktop: a project that cannot sync on a machine (uncommitted changes, or
  ahead of the others) no longer keeps machines busy retrying; they wait
  until it changes.
- Desktop: synced files under 16 KB are no longer copied into the sync database, which kept it large and held much of it in memory.

## [0.8.6] - 2026-11-12

### Changed

- Desktop: diagrams in chats use the chat's colors instead of a white card, show at full size, and say what kind of diagram they are. Copy image, PNG and SVG moved into an Export menu next to Source and Copy. Sequence diagrams show each participant once, at the top.
- Desktop: the project menu (⋯) groups its sync settings under "Sync on all machines" as checkmarks instead of "On/Off (all machines)" labels. Choose ignored folders shows only while ignored folders sync, the Syncthing switch reads "Use Beep sync instead of Syncthing" (or back), and Remove project comes last after a line. All projects left the menu; Esc or Back goes there.

### Fixed

- Desktop: a connection to a machine that stops answering is dropped and dialed again after about 15 seconds instead of 30.
- Desktop: after the Mac wakes from sleep, machines reconnect within seconds instead of staying on connecting for up to a minute, and messages queued meanwhile go out once they do.
- Desktop: a right-click menu whose lines arrive after it opens stays inside the window instead of running off its edge.
- Desktop: ⌘M (Ctrl+M on Windows) in a project's task field opens the model picker, as its hint says.
- Desktop: the folder list in Sync gitignored takes the sheet's full width instead of a small box.
- Desktop: the sidebar says which machine it is connecting to ("Connecting to build-box and 1 more...", all of them on hover), and its connecting dot is a small ring again instead of a wide pill.
- Desktop: with more than 500 sessions in the lists, the app no longer asks every machine where each session works over and over, which kept a core busy and wrote thousands of log lines a minute.

### Performance

- Desktop: a session's place, a file, a worktree list or a folder listing asked for once no longer stays live on its machine, and live views no one reads again are dropped after half a minute. Machines stop reading them again after every change, which saves CPU on the machines and on the desktop.
- Desktop: the places of many sessions started outside Beep are asked of each machine in one request.

## [0.8.5] - 2026-11-11

### Added

- Desktop: switching pages fades the new page in. Reduce motion turns it off.

### Fixed

- Desktop: the Files tab no longer jumps to the top or flashes empty when you
  come back to a session; it shows the tree where you left it. A session
  working in a worktree stays on that worktree instead of briefly showing the
  session's own folder.

## [0.8.4] - 2026-11-11

### Fixed

- Desktop: a machine that stops taking new reads while still connected is
  connected to again, instead of leaving sessions, files and lists on
  "Lost the connection" until the app restarts.
- Desktop: the Agents list shows sessions that start, end or change while it is open, without leaving the page and coming back.

### Performance

- Desktop: opening Add a project no longer leaves Beep looking for checkouts
  again after every session update. On a Mac with active sessions it ran git
  thousands of times a minute until the app restarted. The list of checkouts
  is read once when the sheet asks, and a checkout's details are read again
  only after a commit, branch switch or remote change in it.

## [0.8.3] - 2026-11-11

### Added

- Desktop: a message sent to a session whose machine cannot be reached waits on
  this device, in the session's queue marked "waiting for connection", and
  goes in the order typed once the machine is back, even after the app
  restarts. Edit or remove it like other queued messages; one the machine
  refuses stays with the reason.
- Desktop: a Claude Code, Codex, pi, flsh or OpenCode session running in a
  terminal has a Continue here button. After you confirm, Beep waits for a
  running turn to end, closes the session in its terminal and continues it
  here. The wait can be cancelled.
- Desktop: fold a group on the Projects page by clicking its name. It
  stays folded on this computer; a search still shows its matches.

### Changed

- Desktop: each row in the Coding agents list shows its harness icon.

### Fixed

- Projects: a long group name stays on one line and ends in "..." instead of wrapping over several lines.
- Desktop: on opening or waking, sessions, Home and machines shown from what
  the app kept now say they are still connecting. A machine not reached yet
  has a hollow dot and reads "connecting", its sessions are dimmed, and an
  open conversation says "Connecting to" its machine until the first live
  update arrives. Before, the kept view looked live until it suddenly
  changed.
- Desktop: a long activity line on a running session no longer widens
  the Coding agents list past the window.

### Performance

- Desktop (macOS): Beep checks far less often whether a coding session
  running in a terminal is still open, which cuts its background CPU use and
  the `lsof` and `ps` processes it starts. A session that starts, ends or is
  resumed still shows within seconds.

## [0.8.2] - 2026-11-11

### Fixed

- Desktop: Codex installed with its own installer shows its updates and
  updates with `codex update`.
- Desktop: the Files tab of a session no longer flickers while the agent
  works; an update redraws only the files that changed and keeps the scroll
  and selection.

### Performance

- Desktop: the Files tab draws only the rows in view, so folders with
  thousands of files scroll and update without stalling.

## [0.8.1] - 2026-11-11

### Performance

- Desktop: while a Claude Code, Codex or flsh session runs outside Beep,
  the lists of such sessions are read again at most every 2 seconds instead
  of 4 times a second each, so the machine scans its agents' files far less.
- Desktop: the Files tab draws only the rows in view, so folders with
  thousands of files scroll and update without stalling.

## [0.8.0] - 2026-11-11

### Added

- Desktop: records how quickly pages open and respond to clicks and keys,
  by page only and never with content, in the app's local metrics, so slow
  pages can be found afterwards.
- Desktop: Stop all, in a session's menu, ends its turn, subagents, background
  commands and the agents it started. It asks first while any of those
  run, and messages not yet delivered go back in the field.
- Desktop: search the Projects page by project name, folder or remote; press
  / or ⌘F to start typing.
- macOS: check for updates hourly and show release notes in Sparkle's standard
  native update dialog.
- Release notes are kept for each version and included in desktop update feeds.

### Changed

- Desktop: every window and the bar draw their pages in one consistent way,
  so lists, drafts, focus, selections and scroll stay where they were while
  live updates arrive, and pages open without flicker.
- Desktop: the model picker shows flsh models by name, with their provider
  and full id under each, so a name offered by several providers can be told
  apart. Search matches the name, the id or the provider.
- Desktop: a double tap of Option opens the bar on the sessions waiting for
  you: questions first, then finished turns you have not read, then running
  and recent sessions. Return opens one with its composer, Esc comes back, ⌘N
  starts a new agent. With nothing recent the bar opens on the new agent form.
- Desktop: a session's background commands and queued messages take at
  most about a third of the window and scroll inside it.
- Desktop: a session's background commands show as one line above the
  message field, such as "3 commands running", instead of a row each. Click
  it to open the Running tab, which lists each command with its Stop button.
- Desktop: the usage pill shows each harness's icon and the share of its
  most used limit, without bars. The popover hides empty sections and keeps
  its note on dollars to periods that show dollars.
- Desktop: the usage pill shows provider balances in whole dollars, such as
  "$622 left"; the popover shows them to the cent.
- Desktop: the Projects page lists the most recently active projects first
  within each group, after pinned ones.
- Desktop: a running agent session, or one waiting on a question, stays
  followed after you leave it or hide the window, and shows what it did at
  once when opened again. Idle sessions are let go after five minutes.

### Fixed

- Desktop: project counts in the sidebar line up with the counts above them;
  the pin shows in the count's place on hover.

- Desktop: right after the app starts, session rows ask each machine once
  for where their sessions work and try again a few seconds later while a
  machine is still starting, instead of failing and waiting half a minute.
- Desktop: a session on a busy machine opens instead of reporting a lost
  connection when its log takes more than a few seconds to read.
- Desktop: Stop all asks first when a session that is not open still has
  subagents running.
- Desktop: Stop ends only the main agent's turn. Its subagents, background
  commands and the agents it started keep running, and the session shows
  as working until they finish.
- Desktop: the model search in a project's new-agent composer keeps what
  you type, its caret, focus and highlighted model while the project or the
  model list is still loading.
- Desktop: a Claude Code skill that runs in its own subagent shows as
  "Skill: <name> (subagent)" in the session log, so its steps no longer
  look like a plain skill load. Loading an ordinary skill stays a normal step.
- Desktop: a session whose turn ended while its subagents still run shows
  as working until they finish, not idle.
- Desktop: in a narrow window the Projects page no longer runs off the
  side with long names, folders or group headings.
- Desktop: panels keep their scroll position, drafts and selections while
  live updates arrive.
- Desktop: an approval no longer goes to a question or session that changed
  since it was shown.
- Desktop: a session's terminal controls stay when you return to it.
- Desktop: a notification read, dismissed or opened on any desktop or phone
  is read on all of them, and one read elsewhere no longer pops up again
  after the Mac wakes.
- Desktop: view-only terminals on the Terminals page refresh their output again,
  and keep focus, selection and scroll position between reads.
- Desktop: typing in the worktree search no longer loses the caret or scrambles the text when the list refreshes.
- Desktop: a session's Files and Changes no longer switch to a folder on another machine after the agent runs a command there.
- Desktop: failed model lookups show Retry, preserve loaded models, and retry sooner.
- Desktop: Stop all on a session of a node from 0.5.0 or earlier stops its
  turn, instead of breaking every live view of that machine.
- Desktop: an agent's question reaches the desktop at once after its node
  restarts, instead of up to a minute later.
- Desktop: after a sleep or a Wi-Fi drop, machines reconnect at once.

### Performance

- Desktop: while agents work, a change on one machine updates only that
  machine's sessions instead of listing every machine again, which before
  could repeat dozens of times a second and fill the log with hundreds of
  megabytes a day. Home redraws for session changes at most once a second.

- Desktop: a diff of thousands of files opens faster and scrolls without
  dropped frames, a project page opens with less work, and the model picker
  opens and filters quickly with hundreds of models.
- Desktop: switching between recent sessions puts their messages back as
  they were instead of drawing them again, and a streaming reply redraws
  only its newest turn.
- Desktop: sessions that stream in the background save their last messages
  to disk at most once a minute and when a turn ends, instead of every few
  seconds, with less work in the window.
- Desktop: a conversation opened after a restart or in a new window shows
  its last messages at once from disk, then catches up.
- Desktop: a session shows its messages as soon as they arrive, without
  waiting for its modes, tasks and processes, and is read again only when
  following it fails.
- Desktop: Home starts loading as the window opens, and on first launch
  the welcome screen no longer holds Home back for up to 3 seconds.
- Desktop: windows load less than half the code at start; the terminal
  view loads when a terminal first shows.
- Desktop: scrolling back in a conversation no longer lists every session
  on its machine for each page.
- Desktop: Home draws from what the last run kept at about the moment the
  window opens, instead of showing "Connecting" until every machine answers.
  Machines, projects and accounts no longer wait for each other, the main
  window loads before the hidden bar, and on a Mac the login shell is no
  longer read before the window opens, except on the first launch.
- Desktop: spinners stop turning while the window is hidden, sync progress
  and review and Actions status follow at most once a second, and turning on
  "Use this Mac" no longer reloads all of Home twice. Chat diagrams and the
  picture viewer no longer watch every change to the page.
- Desktop: a chat redraws only the rows that changed, and long project
  session lists draw only the rows on screen.
- Desktop: windows that ask for the machine or chat list at the same time
  share one read.
- Desktop: use less CPU in the background while projects sync: a sync change
  reads only the projects it touched, and machine clock checks are shared.
- Desktop: Home, File sync and the saved window views do less work while agents
  run and files sync: one session's change no longer lists every machine,
  unchanged views are not sent again, and transfer progress redraws at most
  once a second.
- Desktop: a hidden window stops streaming terminals, polling research and
  reloading the bar's chat list. Terminals catch up on the output from
  meanwhile when shown again.
- Desktop: a minimized window, or on macOS one that is fully covered or on
  another Space, pauses its background updates like a closed one.
- Desktop: "Thinking" and "Working" sweep at 15 frames a second instead of
  every frame, and spinners pause while the window is hidden. Pages also watch fewer changes.
- Desktop: while agents run, Home, the sidebar, the usage pill and project
  pages update at most once a second (project sessions every two seconds)
  and skip redraws when nothing changed. Approvals and questions still show
  at once.
- Desktop: Home, Terminals, Sync, project pages, Coding agents and the agent
  list open at once from what the window already holds. They read again only
  after something they show changed, instead of on every visit.
- Desktop: a session's Changes and Files tabs show what they had at once when
  you return to them, for the last four sessions and folders, and read the
  diff or folders again only when something in the folder changed.
- Desktop: large diffs and reviews open and scroll smoothly. Only the files
  and lines near the viewport are drawn, in the diff and in its file list, so
  a branch with hundreds of changed files no longer slows the whole window.
- Desktop: hiding and showing a window no longer reloads every view. Live
  updates pause while it is hidden and, if it shows again within five
  minutes, only what changed meanwhile is sent. Sending a prompt or another
  action reloads only the views it affects.
- Desktop: mesh links ping every 5 seconds instead of 3 and ride out a
  network drop of up to 30 seconds. A machine that stays away is tried about
  twice a minute instead of every 12 seconds. Agent alerts and CI runs are followed
  only from machines that are online, and a machine that keeps refusing is
  tried at most once a minute instead of every 2 seconds.
- Desktop: an idle or hidden window wakes far less often. Agent sessions
  followed in the background send nothing while the window is hidden and
  catch up once when it shows. The command palette, the bell and machine
  follows react to mesh changes instead of checking every few seconds, and
  closed terminal views stop at once.
- Desktop: a session followed in a hidden window keeps only the entries it
  shows instead of its whole run, and saving a followed session's page takes
  less work on each update.

## [0.7.0] - 2026-11-09

### Added

- A setting to pause project sync across all machines.
- Coding agents can discover projects and select a project when starting an agent.

### Fixed

- Model choices made before resuming a session and configured default models are
  reflected correctly in the session controls.
- Live updates no longer interrupt touch scrolling in conversations.
- Editor launch failures are shown instead of leaving the action unexplained.
- Missing Codex subagent conversations are recovered from their saved sessions.
- Windows background desktop commands no longer open console windows.

### Performance

- Project sync scans changed paths instead of rescanning whole projects for
  every filesystem change.

## [0.6.10] - 2026-11-09

### Fixed

- Project and machine icons stay visible when the sidebar is collapsed.
- Diff files appear in the same order as the changed-files tree.

## [0.6.9] - 2026-11-09

### Added

- Move coding agent sessions between projects.
- Copy quoted replies with a dedicated button.
- Collapse the navigation sidebar while keeping its icons available.

### Changed

- Single-folder chains take less space in the changed-files tree.
- Chat searches can match terms across different messages in the same conversation.

### Fixed

- Pasted text is preserved in the project composer.
- Session controls show the model reported by the session.
- Bundled diagrams can load in conversation panes.
- Missing image files have an explanation in the conversation.
- Windows background availability checks no longer open console windows.

## [0.6.8] - 2026-11-09

### Changed

- Project setup controls and discovered-project lists use a more compact layout.

### Fixed

- Conversations stay at the bottom when the composer changes height.
- Diff gutters keep their background colors when scrolling.
- Focusing a conversation no longer changes its header border color.

## [0.6.7] - 2026-11-09

### Changed

- Wide reply tables scroll horizontally instead of breaking words.

### Fixed

- Session panes restore correctly and terminals keep running when changing panes.
- Model selections resolve display names to the model identifiers agents accept,
  and retain the selected model for the session.
- Bundled diagrams can run inside sandboxed conversation previews.

## [0.6.6] - 2026-11-09

### Changed

- Project machines, sync settings, and terminals are grouped together.
- Coding agent settings distinguish shared preferences from settings specific
  to a machine.

### Fixed

- Session streams and model choices are restored when reopening a session.
- Saved instructions are supplied to coding agent sessions.
- HTML previews can load scripts, fonts, and relative assets.
- Git views and file context menus stay open during background refreshes.
- Removal dialogs can be dismissed while work is pending.
- Actions keep existing runs visible when a machine cannot be reached.
- Resumed session state is applied before sending attached images.

## [0.6.5] - 2026-11-09

### Added

- Temporary warnings explain session moves that have not finished yet.
- Expand the surrounding context in a diff.

### Fixed

- Session and worktree lists stay stable during background refreshes.
- The changed-files tree keeps the current diff file in view.
- Moved sessions no longer leave duplicate rows in project session lists.
- Diagrams render again after reopening a conversation pane.
- Reopened session panes restore their previous views.

## [0.6.4] - 2026-11-09

### Added

- Open HTML previews from file menus.

### Fixed

- Default model suggestions show the model names.
- Long messages and nested Markdown lists wrap within their columns.

## [0.6.3] - 2026-11-09

### Added

- Notification read state is shared between apps through the mesh.

### Fixed

- Git panels stay visible during project refreshes.
- The Running pane refreshes a session's child processes.
- Steering messages sent from another app appear when reading the session.
- Chat search floats above the conversation instead of moving its content.
- The hide-keyboard control stays hidden outside the phone layout.

## [0.6.2] - 2026-11-08

### Added

- Windows and Linux desktop installers.
- Choose a default model for each coding agent harness.
- Preview HTML files in the desktop file pane.
- Copy selected coding agent output as Markdown.
- Interrupted coding agent turns can continue after a restart.

### Fixed

- Steering messages remain visible above the composer.
- Continuation summaries no longer replace restored session titles.
- Diff line numbers are excluded from copied text.
- Notifications return to the project they were opened from.
- The command palette keeps its selection when scrolling under a stationary
  pointer.

## [0.6.1] - 2026-11-08

### Added

- Search conversations with a compact search box and regular expressions.
- Navigate notifications with the keyboard.
- See the latest command while a coding agent turn is running.
- Open remote file links in their default local app.

### Changed

- Conversation compaction is shown more clearly in session logs.

### Fixed

- Steering messages appear immediately after sending.
- Project refreshes preserve session clicks.
- Long session lists continue loading older entries.
- Finished notifications clear when their session is read through a live stream.

### Performance

- Diff scrolling and progress animations avoid unnecessary layout work.

## [0.6.0] - 2026-11-08

### Added

- Windows desktop support and direct linking between desktop apps.
- Hermes coding agent support.
- Rename coding agent sessions by double-clicking their titles.
- Resize the diff file list and browse collapsible Git history and worktrees.
- Attach files across coding agent inputs and keep messages in a persistent
  project stash.
- Open subagents in the normal conversation view and see running reviewers
  under the sessions they review.
- Render Mermaid diagrams with image export and clipboard actions.
- Sync selected Git-ignored project folders and recover local edits during
  Git sync when recovery is enabled.
- Open local app actions from file references in agent replies.
- Open notifications with a keyboard shortcut.

### Changed

- Git branches sync independently of the branch checked out on each machine.
- Command rows expand to show the actual command and its output.

### Fixed

- Hidden conversation views restore their scroll positions when shown again.
- Delivered steering messages no longer remain in the composer.
- Opened build notifications are dismissed.
- Reviewers receive the project's reviewer instructions and can continue the
  same review session on subsequent reviews.

### Security

- External sites cannot navigate over desktop app windows.

### Performance

- Live mesh subscriptions refresh sessions and project views without repeated
  full reads.
- Hidden terminal views release their renderers until shown again.
