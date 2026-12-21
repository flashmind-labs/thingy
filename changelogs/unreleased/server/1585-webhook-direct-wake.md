### Changed

- Server: inbound webhooks with instructions (`prompt`), a target `chat_id`, or
  a bound bot now wake immediately on arrival instead of waiting for 90s event
  batching and triage.
- Server: added Standard Webhooks / Svix (`webhook-signature`) verification on
  `POST /webhooks/{token}` and prompt guidance for pairing `create_webhook`
  with connected MCP servers' webhook-registration tools.
