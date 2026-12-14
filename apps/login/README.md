# Sign-in website

A Cloudflare Worker that lets people with an allowlisted email domain sign in
to a shared Thingy server.

Cloudflare Access stands in front of the Worker and proves the visitor's email
with a one-time code. The Worker checks Access's signed token, checks the
email's domain again, and after a button press signs the login token the
server reads (`crates/server/src/account/login.rs`). The app takes the token
through its `thingy://login` link, or pasted.

## Set up

1. Make the website's Ed25519 key. The secret goes to the Worker and the
   public key to the server, both as 64 hex characters:

   ```sh
   openssl genpkey -algorithm ed25519 -out website.pem
   openssl pkey -in website.pem -outform DER | tail -c 32 | xxd -p -c 64          # secret
   openssl pkey -in website.pem -pubout -outform DER | tail -c 32 | xxd -p -c 64  # public
   ```
2. In `wrangler.jsonc` set the route to your hostname, `TEAM_DOMAIN` to your
   Zero Trust team and `ALLOWED_DOMAINS` to the email domains.
3. In Zero Trust, add a self-hosted Access application for the hostname with
   one policy: allow emails ending in your domain, signed in by one-time PIN.
   Put its audience tag in `ACCESS_AUD`.
4. `npx wrangler secret put SIGNING_KEY`, then `npm run deploy`.
5. In the server's config:

   ```toml
   [login]
   website = "https://login.example.com"
   website_key = "<the public key as hex>"
   ```

With `[login]` set, the server gives no account to a key that did not sign in
through the website.

## Develop

`npm run check` type checks and runs the tests. They sign with a made-up key
and check Access tokens against a key pair made in the test.
