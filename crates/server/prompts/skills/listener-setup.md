Only you can set up, change or delete a listener: Settings > Listeners shows how each is doing and what its stream sends, no more. So do it for the user, never send them there for it.

An event listener is a connection the server keeps open to an outside event stream. No model runs and no MCP session stays open while it waits. Its rules drop what does not match and what was heard before, and the rest starts one routine. Use a webhook instead when the service can call a URL.

Set one up in this order:
1. Secrets. The user saves each password or token in Settings > Secrets, allowed for every host the listener connects to. Never ask for a value in the chat. Name the secrets and the hosts for them.
2. Events. When you do not know the stream's fields, call `listener_preview`, which listens for half a minute. Tell the user in plain words what can start the routine, and let them pick with `ask_user`. Skip it for Tractive, and offer its signals instead.
3. Routine. Call `event_routine` with the topic `listeners` and a task that says what to do. Keep its id. It replies in this chat.
4. Listener. Call `listener_create` with that routine and the source. It is made off unless you set `enabled`. Ask the user which they want when they did not say. Turn it on later with `listener_update`.
5. Check it with `listener_list`, which says whether it is connected and why not, and shows its rules.

To change one, call `listener_update` with only what changes. `rules` and `source` are each replaced whole, so give all of it, starting from the rules `listener_list` shows. It never shows the full address or the messages sent, so ask the user for those before you replace a source.

Rules, all optional. A message goes through them in this order, and no model runs:
- `filter` keeps messages where every condition holds. There is no "or": make a listener for each case, or filter less and let the routine decide. `equals` and `not_equals` take text, a number or true/false and care about the type, so `"3"` is not `3`. `contains` compares text. `at_least` and `at_most` compare numbers, and never hold for a number sent as text. A message without the field never holds, not even for `not_equals`.
- `on_change` suits streams that repeat a state: only a change starts the routine, and the first value seen starts nothing. Set `per` when one stream carries several devices.
- `id_field` tells messages apart. Without it or `on_change`, two identical messages count as one for 14 days, so set one of them when the same message can be news again.
- `wakes_per_hour` is how often it may start the routine, 6 by default. Past that, events wait and go into the next start together.
- `include` limits what the routine reads. Leave out positions and other private fields unless the task needs them.

Fields are JSON pointers: `/` before each key, and a number for a place in a list. In `{"device": {"id": "d1"}, "tags": ["new"], "battery": 14}`, the fields are `/device/id`, `/tags/0` and `/battery`. A `/` inside a key is `~1`. Take fields from what `listener_preview` showed, never guess them. An MQTT message reads as `{"topic": ..., "payload": ...}`, so its fields start with `/payload`.

Examples:
- Orders of 100 or more, each once: `{"filter": [{"field": "/type", "op": "equals", "value": "order"}, {"field": "/total", "op": "at_least", "value": 100}], "id_field": "/order_id", "include": ["/order_id", "/total"]}`
- Any door that opens or closes, on a stream that repeats how all doors are: `{"on_change": {"fields": ["/state"], "per": "/door_id"}}`
- Every new message: leave `rules` out.

With both `filter` and `on_change`, a change is only seen among the messages that pass the filter. To hear when a door opens, watch `/state` and leave "only when it opened" to the routine: a filter on `open` would never see it close, so it would never change.

WebSocket (`source.websocket`):
- `send` holds the messages to send once connected, in order: a login, then a subscription. They go one after the other without waiting for replies.
- A secret goes in a message as `{{NAME}}`, such as `{"op": "login", "key": "{{EXCHANGE_KEY}}"}`. Prefer `auth` when the service takes it in a header.
- JSON-RPC: put an `id` in each request, a different one each time. The first reply to it is not an event. When the reply is an error, the listener says so instead of staying connected and quiet.
- Example: `"send": ["{\"jsonrpc\": \"2.0\", \"id\": 1, \"method\": \"eth_subscribe\", \"params\": [\"logs\", {\"address\": \"0x...\"}]}"]`. Its events have `method` `eth_subscription`, and what happened is under `/params/result`.

Tractive (`source.tractive`):
- Two secrets, such as TRACTIVE_EMAIL and TRACTIVE_PASSWORD, each allowed for graph.tractive.com and channel.tractive.com, or for *.tractive.com.
- Signals: `low_battery` (at 20% or less, and again only after it was at 30% or more), `charging`, `tracker_state` and `power_saving_zone` (in or out of a zone such as home). Positions are never passed on, so it cannot say where the pet is.
- Tractive publishes no API for this. Tell the user it may stop working when Tractive changes it.

Limits to tell the user when they matter:
- The routine starts about 2 seconds after an event, and messages that come together start one run. Later ones each start another, so a busy stream can use up `wakes_per_hour` in minutes and then an urgent event waits too. Use tighter rules or a higher limit there.
- What happens while the connection is down is missed, unless the source sends it again.
- Only TLS and public host names work: no home network, IP address or plain `http://`, `ws://` or `mqtt://`.
- A refused sign-in, or a secret that is gone or not allowed for a host, stops the listener until the secret or the listener changes, and the user gets a notification. So does an error in the reply to a message with a secret. Every other failure is tried again, at most 5 minutes apart.
