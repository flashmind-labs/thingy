### Changed

- Server: it stays signed in to Cloudflare until you sign out or Cloudflare
  ends it after 30 days, and starts a stopped address again without a sign-in.

### Security

- Server: publishing on your Cloudflare domain opens only webhooks to the
  internet, not the app. An address published before this stops until you
  publish it again.
