# The website

An optional website where one owner gets a hosted `thingy-server` that
answers only to their app. Thingy has one user per server; most people run
their own instead (see "Run your own server" in the root README).

1. Cloudflare Access proves the visitor's email with a one-time code. The
   Worker checks Access's signed token and the email again.
2. The owner presses Create. The Worker writes the request to its D1
   database.
3. The runner on the host (`host/runner.ts`) asks the website for work every
   few seconds, starts a server and a Postgres for the assistant with Docker,
   and reports the server's address.
4. The page shows the address, `iroh:<endpoint id>`. The owner pastes it
   into Thingy, or opens Thingy with its `thingy://assistant` link.

The runner only calls out and the apps reach their server over iroh, so the
host needs no open port. Each server runs for one owner (`[instance]`): the
first app that connects with the address owns it and every other key is
refused, so the address is shown only to the person who made it.

## Try it on one machine

```sh
npm install
npm run dev                       # the pages at http://localhost:8788, no Cloudflare

mkdir -p /srv/thingy && cp ../../config.example.toml /srv/thingy/server.toml
# In server.toml set the model and its key, and remove secret_key and database_url.
THINGY_SITE=http://localhost:8788 THINGY_RUNNER_HOME=/srv/thingy \
THINGY_SERVER_IMAGE=thingy-server:local node host/runner.ts
```

`npm run dev` signs every visitor in as `DEV_EMAIL` and is never deployed.

## Set up

1. `npx wrangler d1 create thingy-site`, put its id in `wrangler.jsonc`, then
   `npx wrangler d1 migrations apply thingy-site --remote` (again after each
   new migration).
2. In `wrangler.jsonc` set the route to your hostname, `TEAM_DOMAIN` to your
   Zero Trust team and `ALLOWED_EMAILS` to the owner's email.
3. In Zero Trust, add a self-hosted Access application for the hostname with
   two policies: allow the owner's email, signed in by one-time PIN, and a Service Auth policy for a new service token. Put the
   application's audience tag in `ACCESS_AUD` and the token's client id in
   `RUNNER_CLIENT`.
4. `npm run deploy`.
5. On the host, build the server image and run the runner with the service
   token, under whatever keeps it running:

   ```sh
   THINGY_SITE=https://thingy.example.com THINGY_RUNNER_HOME=/srv/thingy \
   THINGY_SERVER_IMAGE=thingy-server:local \
   CF_ACCESS_CLIENT_ID=... CF_ACCESS_CLIENT_SECRET=... node host/runner.ts
   ```

Sign-ups are closed by default: nobody can create an assistant, and one
already made keeps working. To make the owner's, deploy once with
`REGISTRATION` set to `"open"`, press Create, then set it back to `"closed"`
and deploy again.

`THINGY_RUNNER_HOME` holds `server.toml`, the only file with keys, and a
folder per assistant. Every assistant reads that one file, mounted read-only;
the runner keeps the folder readable by its user only. After editing it,
restart every assistant with `node host/runner.ts restart`, under the same
environment as the runner. Deleting an assistant on the website erases its
containers, volumes and folder.

## Hindsight memory

Optional. Each assistant gets its own Hindsight container, about 1 GB of memory
each. In `server.toml`, set `[memory.hindsight]` with
`url = "http://hindsight:8888"` and a long random `api_key`. Run the runner with
`COMPOSE_PROFILES=hindsight`, `HINDSIGHT_API_KEY` (the same key) and
`HINDSIGHT_LLM_API_KEY` (an OpenRouter key). For assistants that already run,
`node host/runner.ts restart` adds it.

## Check

```sh
npm run check
```
