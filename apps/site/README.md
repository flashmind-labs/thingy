# The website

Where people with an allowed email create their assistant: a `thingy-server`
of their own that answers only to their app.

1. Thingy's first screen shows the app's key and opens this website with it.
2. Cloudflare Access proves the visitor's email with a one-time code. The
   Worker checks Access's signed token and the email's domain again.
3. The person presses Create. The Worker writes the request to its D1
   database.
4. The runner on the host (`host/runner.ts`) asks the website for work every
   few seconds, starts a server and a Postgres for the assistant with Docker,
   and reports the server's address.
5. The page shows the address, `iroh:<endpoint id>`, and hands it to the app
   with a `thingy://assistant` link.

The runner only calls out and the apps reach their server over iroh, so the
host needs no open port. Each server runs with `[instance] owner` set to its
owner's app key, so no other key can claim it.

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
   `npx wrangler d1 migrations apply thingy-site --remote`.
2. In `wrangler.jsonc` set the route to your hostname, `TEAM_DOMAIN` to your
   Zero Trust team and `ALLOWED_DOMAINS` to the email domains.
3. In Zero Trust, add a self-hosted Access application for the hostname with
   two policies: allow emails ending in your domain, signed in by one-time
   PIN, and a Service Auth policy for a new service token. Put the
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

`THINGY_RUNNER_HOME` holds `server.toml` and a folder per assistant with its
config, which carries the model key: keep it readable by the runner's user
only. Deleting an assistant on the website erases its containers, volumes and
folder.

## Check

```sh
npm run check
```
