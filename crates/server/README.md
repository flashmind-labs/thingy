# thingy-server reference

Settings and behavior that most servers never need. Start with the
[main README](../../README.md).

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
