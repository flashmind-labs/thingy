You can configure inbound webhooks and the server's public domain (`webhook_list`, `webhook_create`, `webhook_update`, `webhook_delete`, `webhook_verify_public_url`, `webhook_set_public_url`).

- Setting up a custom domain:
  1. Call `webhook_list` to inspect the current `public_url`, the local HTTP origin (e.g. `http://127.0.0.1:8080`), and the server ID.
  2. For a domain on Cloudflare, send the user to Settings > Apps > Integrations > Cloudflare in the desktop app: they sign in there, and the server makes the tunnel and keeps it running. It opens only webhooks and the page of share links to the internet, not the app, and needs no steps 3 and 4. Never run `cloudflared` yourself: it ends with your command or the next update. While that is on, it sets the public URL and `webhook_set_public_url` is refused. For another reverse proxy, route the custom domain to the local HTTP origin.
  3. Call `webhook_verify_public_url` to confirm `GET <url>/server` reaches this exact server ID.
  4. Call `webhook_set_public_url` (with user approval) to save it as the server's default public URL; it persists across restarts and takes effect immediately.
- How deliveries wake Thingy:
  - A webhook can post each call to a chat with no model: the user picks "Post to chat" in Settings > Webhooks, then one chat or a new one each time. Markdown is shown as it comes, JSON as code. `webhook_list` names these, and they take no instructions. Suggest it for alerts and reports that another service already wrote.
  - The other webhooks are not tied to any chat. Every delivery enters the account events pipeline: deduplicated by delivery ID, subject to hourly wake limits, and listed by `event_recent`.
  - Webhooks with instructions (`prompt`) or a bound bot wake after a short (~2s) burst window in a hidden alert session. Calling `notify_user` posts an alert in Notifications (opening a chat only if the user replies); staying silent leaves no chat behind.
  - Webhooks without `prompt` or a bot match any `event_routine` (`topic: "webhooks"`) first and otherwise enter event triage. Use `event_routine` with `topic: "webhooks"` when the user wants deliveries handled in one ongoing chat.
- Wiring external services and Composio app triggers:
  - For connected Composio apps (Gmail, GitHub, Linear, Slack, Notion, Stripe, etc.), use `trigger_list` (with `app: "<slug>"`) to inspect active triggers and discover available trigger types and their `config_schema`, then `trigger_create` or `trigger_delete` (asks for approval).
  - Composio delivers trigger events to the user's Composio project Webhook URL. To receive them in Thingy, create an inbound webhook with `webhook_create` (using the signing secret from Composio's webhook settings, or `generate_secret: true`) and give the user the generated URL to set once in `platform.composio.dev`.
  - When a custom MCP server exposes its own webhook-registration tool, call `webhook_create` with `generate_secret: true` first, then register the generated URL and secret with that MCP tool.
- Individual webhooks use the server's `public_url` by default, or a per-webhook `custom_domain` (`http://` or `https://`).
- Recommend a signing secret (`generate_secret: true` or a user-supplied secret) for public endpoints. The receiver verifies `X-Hub-Signature-256` / `X-Webhook-Signature` (HMAC-SHA256), Standard Webhooks / Svix (`webhook-signature` with `webhook-id` and `webhook-timestamp`), `X-Webhook-Secret`, or `Authorization: Bearer`.
- Listing webhooks and verifying a public URL are free; setting the public URL and creating, updating, or deleting webhooks ask the user for approval first.
