### Added

- Server: configurable `public_url` (via `config.toml` or saved in
  `server_settings`) and per-webhook custom domains for inbound webhooks
  (`POST /webhooks/{token}`), feeding deliveries into the events pipeline with
  optional HMAC-SHA256 or bearer secret verification.
- Server: agent tools (`list_webhooks`, `create_webhook`, `update_webhook`,
  `delete_webhook`, `verify_public_url`, `set_public_url`) and prompt awareness
  so the assistant can configure custom domains and webhooks with user approval.
