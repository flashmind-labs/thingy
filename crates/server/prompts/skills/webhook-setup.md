You can configure inbound webhooks and the server's public domain (`webhook_list`, `webhook_create`, `webhook_update`, `webhook_delete`, `webhook_verify_public_url`, `webhook_set_public_url`).

- Setting up a custom domain:
  1. Call `webhook_list` to inspect the current `public_url`, the local HTTP origin (e.g. `http://127.0.0.1:8080`), and the server ID.
  2. For a domain on Cloudflare, send the user to Settings > Apps > Integrations > Cloudflare in the desktop app: they sign in there, and the server makes the tunnel and keeps it running. It opens only webhooks and the page of share links to the internet, not the app, and needs no steps 3 and 4. Never run `cloudflared` yourself: it ends with your command or the next update. While that is on, it sets the public URL and `webhook_set_public_url` is refused. For another reverse proxy, route the custom domain to the local HTTP origin.
  3. Call `webhook_verify_public_url` to confirm `GET <url>/server` reaches this exact server ID.
  4. Call `webhook_set_public_url` (with user approval) to save it as the server's default public URL; it persists across restarts and takes effect immediately.
- How deliveries wake Thingy:
  - Webhooks with instructions (`prompt`), a target `chat_id`, or a bound bot wake immediately on arrival without waiting for event batching or triage.
  - A webhook you create delivers to this chat by default. Pass `chat_id` for another existing chat, or `deliver_to: "new_chat"` with a `prompt` to open a new chat per delivery.
  - Webhooks with `deliver_to: "new_chat"` and no `prompt` or bot enter the `routines/events` pipeline for batching and triage.
- Wiring external services and Composio app triggers:
  - For connected Composio apps (Gmail, GitHub, Linear, Slack, Notion, Stripe, etc.), use `trigger_list` (with `app: "<slug>"`) to inspect active triggers and discover available trigger types and their `config_schema`, then `trigger_create` or `trigger_delete` (asks for approval).
  - Composio delivers trigger events to the user's Composio project Webhook URL. To receive them in Thingy, create an inbound webhook with `webhook_create` (with `deliver_to: "new_chat"`, since one URL carries every trigger, and using the signing secret from Composio's webhook settings, or `generate_secret: true`) and give the user the generated URL to set once in `platform.composio.dev`.
  - When a custom MCP server exposes its own webhook-registration tool, call `webhook_create` with `generate_secret: true` first, then register the generated URL and secret with that MCP tool.
- Individual webhooks use the server's `public_url` by default, or a per-webhook `custom_domain` (`http://` or `https://`).
- Recommend a signing secret (`generate_secret: true` or a user-supplied secret) for public endpoints. The receiver verifies `X-Hub-Signature-256` / `X-Webhook-Signature` (HMAC-SHA256), Standard Webhooks / Svix (`webhook-signature` with `webhook-id` and `webhook-timestamp`), `X-Webhook-Secret`, or `Authorization: Bearer`.
- Listing webhooks and verifying a public URL are free; setting the public URL and creating, updating, or deleting webhooks ask the user for approval first.
