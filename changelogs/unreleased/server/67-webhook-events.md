### Changed

- Server: inbound webhooks are no longer tied to a chat. Every delivery goes
  through the account events pipeline (deduplicated by delivery id, subject to
  hourly wake limits, and shown by `event_recent`), and deliveries that notify
  you arrive as alerts that open a chat only when you reply.
