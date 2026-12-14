// The sign-in website. Cloudflare Access stands in front of it and proves the
// visitor's email with a one-time code; this Worker checks what Access says,
// checks the email's domain again, and signs the login token for the code the
// app brought. Signing waits for a button press, so a link someone else sent
// does nothing on its own.
import { allowed, visitor, type Visitor } from "./access.ts";
import { confirm, done, home, refused } from "./pages.ts";
import { signingKey, signToken, TOKEN_TTL_SECONDS } from "./token.ts";

export interface Env {
  TEAM_DOMAIN: string;
  ACCESS_AUD: string;
  ALLOWED_DOMAINS: string;
  APP_SCHEME: string;
  SIGNING_KEY: string;
}

/// The server's login codes are 32 random bytes as base64url.
const CODE = /^[A-Za-z0-9_-]{32,128}$/;
const MAX_DEVICE = 100;

function html(body: string, status = 200): Response {
  return new Response(body, {
    status,
    headers: {
      "content-type": "text/html; charset=utf-8",
      "cache-control": "no-store",
      "referrer-policy": "no-referrer",
      "x-content-type-options": "nosniff",
      "x-frame-options": "DENY",
      "content-security-policy": "default-src 'none'; style-src 'unsafe-inline'; form-action 'self'; base-uri 'none'; frame-ancestors 'none'",
    },
  });
}

interface Ask {
  code: string;
  device: string;
}

function ask(code: unknown, device: unknown): Ask | null {
  if (typeof code !== "string" || !CODE.test(code)) return null;

  const name = typeof device === "string" ? device.trim() : "";
  if (!name || name.length > MAX_DEVICE) return null;

  return { code, device: name };
}

async function signedIn(request: Request, env: Env): Promise<Visitor | Response> {
  const who = await visitor(request.headers.get("cf-access-jwt-assertion"), { teamDomain: env.TEAM_DOMAIN, audience: env.ACCESS_AUD }, Date.now() / 1000);
  if (!who) return html(refused("Sign-in is not available", "This page could not confirm who you are. Open Thingy and choose Sign in again."), 401);

  if (!allowed(who.email, env.ALLOWED_DOMAINS)) return html(refused("This email cannot sign in", `${who.email} is not on the list for this server.`), 403);

  return who;
}

export default {
  async fetch(request: Request, env: Env): Promise<Response> {
    const url = new URL(request.url);
    if (url.pathname === "/" && request.method === "GET") return html(home());

    if (url.pathname !== "/login") return html(refused("Not found", "There is nothing at this address."), 404);

    const who = await signedIn(request, env);
    if (who instanceof Response) return who;

    const expired = () => html(refused("That link is not complete", "Open Thingy and choose Sign in again."), 400);

    if (request.method === "GET") {
      const wanted = ask(url.searchParams.get("code"), url.searchParams.get("device"));
      return wanted ? html(confirm(who.email, wanted.device, wanted.code)) : expired();
    }

    if (request.method !== "POST") return html(refused("Not allowed", "This page takes a button press only."), 405);

    // The button is on this site: a form posted from anywhere else is refused.
    if (request.headers.get("origin") !== url.origin) return html(refused("Not allowed", "Open Thingy and choose Sign in again."), 403);

    const form = await request.formData();
    const wanted = ask(form.get("code"), form.get("device"));
    if (!wanted) return expired();

    const key = await signingKey(env.SIGNING_KEY ?? "");
    if (!key) return html(refused("Sign-in is not set up", "The website has no signing key yet."), 500);

    const token = await signToken({ v: 1, code: wanted.code, sub: who.email, email: who.email, name: who.name, exp: Math.floor(Date.now() / 1000) + TOKEN_TTL_SECONDS }, key);
    return html(done(`${env.APP_SCHEME}://login?token=${encodeURIComponent(token)}`, token));
  },
} satisfies ExportedHandler<Env>;
