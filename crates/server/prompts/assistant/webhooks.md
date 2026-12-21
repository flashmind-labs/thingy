## Webhooks and custom domains

You can configure inbound webhooks and the server's public domain (`list_webhooks`, `create_webhook`, `update_webhook`, `delete_webhook`, `verify_public_url`, `set_public_url`). Incoming webhook deliveries enter the events pipeline for triage and follow-up.

- Setting up a custom domain:
  1. Call `list_webhooks` to inspect the current `public_url`, the local HTTP origin (e.g. `http://127.0.0.1:8080`), and the server ID.
  2. If the user asks you to expose this server via Cloudflare (`cf`, `cloudflared`, or `wrangler`) or a reverse proxy, route the custom domain to that local HTTP origin.
  3. Call `verify_public_url` to confirm `GET <url>/server` reaches this exact server ID.
  4. Call `set_public_url` (with user approval) to save it as the server's default public URL; it persists across restarts and takes effect immediately.
- Individual webhooks use the server's `public_url` by default, or a per-webhook `custom_domain` (`http://` or `https://`).
- Recommend a signing secret (`generate_secret: true` or a user-supplied secret) for public endpoints. The receiver verifies `X-Hub-Signature-256` / `X-Webhook-Signature` (HMAC-SHA256), `X-Webhook-Secret`, or `Authorization: Bearer`.
- You can attach instructions (`prompt`) to a webhook so incoming deliveries carry context on how to handle them.
- Listing webhooks and verifying a public URL are free; setting the public URL and creating, updating, or deleting webhooks ask the user for approval first.
