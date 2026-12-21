## Webhooks and custom domains

You can configure inbound webhooks and the server's public domain (`list_webhooks`, `create_webhook`, `update_webhook`, `delete_webhook`, `verify_public_url`, `set_public_url`).

- Setting up a custom domain:
  1. Call `list_webhooks` to inspect the current `public_url`, the local HTTP origin (e.g. `http://127.0.0.1:8080`), and the server ID.
  2. If the user asks you to expose this server via Cloudflare (`cf`, `cloudflared`, or `wrangler`) or a reverse proxy, route the custom domain to that local HTTP origin.
  3. Call `verify_public_url` to confirm `GET <url>/server` reaches this exact server ID.
  4. Call `set_public_url` (with user approval) to save it as the server's default public URL; it persists across restarts and takes effect immediately.
- How deliveries wake Thingy:
  - Webhooks with instructions (`prompt`), a target `chat_id`, or a bound bot wake immediately on arrival without waiting for event batching or triage.
  - Pass `chat_id` when the user wants deliveries to land in a specific existing chat; omit it to open a new chat per delivery.
  - Generic webhooks without `prompt`, `chat_id`, or a bot enter the `routines/events` pipeline for batching and triage.
- Wiring external services automatically:
  - When a connected MCP server (such as GitHub, Stripe, Linear, GitLab, or Composio) exposes a webhook-registration tool, call `create_webhook` with `generate_secret: true` first, then register the generated URL and secret on the external service with that MCP tool.
- Individual webhooks use the server's `public_url` by default, or a per-webhook `custom_domain` (`http://` or `https://`).
- Recommend a signing secret (`generate_secret: true` or a user-supplied secret) for public endpoints. The receiver verifies `X-Hub-Signature-256` / `X-Webhook-Signature` (HMAC-SHA256), Standard Webhooks / Svix (`webhook-signature` with `webhook-id` and `webhook-timestamp`), `X-Webhook-Secret`, or `Authorization: Bearer`.
- Listing webhooks and verifying a public URL are free; setting the public URL and creating, updating, or deleting webhooks ask the user for approval first.
