An event listener is a connection the server keeps open to an outside event stream. No model runs and no MCP session stays open while it waits. Its rules drop what does not match and what was heard before, and the rest starts one routine. Use a webhook instead when the service can call a URL.

Set one up in this order:
1. Secrets. The user saves each password or token in Settings > Secrets, allowed for every host the listener connects to. Never ask for a value in the chat. Name the secrets and the hosts for them.
2. Routine. Call `event_routine` with the topic `listeners` and a task that says what to do. Keep its id.
3. Listener. Call `listener_create` with that routine and the source. It is made off: set `enabled` only when the user asked to start it now. Turn it on later with `listener_update`.
4. Check it with `listener_list`, which says whether it is connected and why not.

Rules:
- `filter` keeps messages where every condition holds.
- `on_change` suits streams that repeat a state: only a change starts the routine, and the first value seen starts nothing. Set `per` when one stream carries several devices.
- `id_field` tells messages apart. Without it or `on_change`, two identical messages count as one for 14 days, so set one of them when the same message can be news again.
- `include` limits what the routine reads. Leave out positions and other private fields unless the task needs them.

Tractive (`source.tractive`):
- Two secrets, such as TRACTIVE_EMAIL and TRACTIVE_PASSWORD, each allowed for graph.tractive.com and channel.tractive.com, or for *.tractive.com.
- Signals: `low_battery` (at 20% or less, and again only after it was at 30% or more), `charging`, `tracker_state` and `power_saving_zone` (in or out of a zone such as home). Positions are never passed on, so it cannot say where the pet is.
- Tractive publishes no API for this. Tell the user it may stop working when Tractive changes it.

Limits to tell the user when they matter:
- Events wait up to about two minutes, and those that come together start one run.
- What happens while the connection is down is missed, unless the source sends it again.
- Only TLS and public host names work: no home network, IP address or plain `http://`, `ws://` or `mqtt://`.
- A refused sign-in, or a secret that is gone or not allowed for a host, stops the listener until the secret or the listener changes, and the user gets a notification. Every other failure is tried again, at most 5 minutes apart.
- You cannot change the source or the rules. The user can, in Settings > Listeners, or you delete the listener and make another.
