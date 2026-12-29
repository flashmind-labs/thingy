### Added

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

### Fixed

- Server: the card for a change to a webhook shows its new instructions.

### Security

- Server: what an outside event starts, such as an incoming email, no longer saves memories, skills, habits, places,
  documents or dashboards by itself, and uses nothing on your phone. A routine of yours that does so on an event, or
  that ends itself on one, now asks you first. So does a routine at its time in a chat where an event left something.
- Server: when a model gives two calls the same ID, your yes to one of them no longer allows the other.
