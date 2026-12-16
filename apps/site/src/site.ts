// The website's requests. Who is asking comes from `identify`, which the
// Worker answers from Cloudflare Access: a person by their email, or the
// host's runner by its service token.
import { allowed, type Caller } from "./access.ts";
import { closed, confirmDelete, failed, ready, refused, removing, start, starting } from "./pages.ts";
import { create, find, record, remove, report, retry, work, type Db } from "./store.ts";

export interface Settings {
  /// Email domains that may have an assistant, separated by commas.
  allowedDomains: string;
  /// Exact email addresses that may have an assistant, separated by commas.
  allowedEmails: string;
  /// `closed`, the default: nobody can create a new assistant; those already
  /// made keep working.
  registration: Registration;
  /// The Access service token the host's runner signs in with, by its client id.
  runnerClient: string;
  /// How many assistants the host carries.
  limit: number;
  /// The app's link scheme.
  appScheme: string;
}

export type Registration = "open" | "closed";

/// Sign-ups are closed unless the setting says exactly `open`.
export function registration(setting: string | undefined): Registration {
  return setting?.trim().toLowerCase() === "open" ? "open" : "closed";
}

export type Identify = (request: Request) => Promise<Caller | null>;

function html(body: string, status = 200): Response {
  return new Response(body, {
    status,
    headers: {
      "content-type": "text/html; charset=utf-8",
      "cache-control": "no-store",
      "referrer-policy": "same-origin",
      "x-content-type-options": "nosniff",
      "x-frame-options": "DENY",
      "content-security-policy": "default-src 'none'; style-src 'unsafe-inline'; form-action 'self'; base-uri 'none'; frame-ancestors 'none'",
    },
  });
}

function json(body: unknown, status = 200): Response {
  return new Response(JSON.stringify(body), { status, headers: { "content-type": "application/json", "cache-control": "no-store" } });
}

function home(): Response {
  return new Response(null, { status: 303, headers: { location: "/", "cache-control": "no-store" } });
}

/// Whether a form came from this site's own pages. Browsers say so in
/// Sec-Fetch-Site; older ones only send Origin.
function sameSite(request: Request, url: URL): boolean {
  const site = request.headers.get("sec-fetch-site");
  if (site !== null) return site === "same-origin";

  return request.headers.get("origin") === url.origin;
}

export async function answer(request: Request, db: Db, settings: Settings, identify: Identify): Promise<Response> {
  const url = new URL(request.url);
  const who = await identify(request);
  if (!who) return html(refused("Sign-in is not available", "This page could not confirm who you are."), 401);

  if (url.pathname.startsWith("/runner/")) {
    const known = who.kind === "runner" && settings.runnerClient !== "" && who.client === settings.runnerClient;
    return known ? runner(request, url, db) : json({ error: "not the runner" }, 403);
  }

  if (who.kind !== "person") return json({ error: "not a person" }, 403);

  if (!allowed(who.email, settings.allowedDomains, settings.allowedEmails)) return html(refused("This email cannot have an assistant", `${who.email} is not on the list.`), 403);

  return person(request, url, db, settings, who.email);
}

async function person(request: Request, url: URL, db: Db, settings: Settings, email: string): Promise<Response> {
  const mine = await find(db, email);

  if (request.method === "GET" && url.pathname === "/") {
    if (!mine) return html(settings.registration === "closed" ? closed(email) : start(email));

    if (mine.state === "ready") return html(ready(mine.address, `${settings.appScheme}://assistant?address=${encodeURIComponent(mine.address)}`));

    if (mine.state === "failed") return html(failed(mine.error));

    return html(mine.state === "pending" ? starting() : removing());
  }

  if (request.method === "GET" && url.pathname === "/delete") return mine ? html(confirmDelete(settings.registration === "closed")) : home();

  if (request.method !== "POST") return html(refused("Not found", "There is nothing at this address."), 404);

  // The buttons are on this site: a form posted from anywhere else is refused.
  if (!sameSite(request, url)) return html(refused("Not allowed", "Open this page again and use its buttons."), 403);

  const now = Math.floor(Date.now() / 1000);

  if (url.pathname === "/create") {
    if (!mine && settings.registration === "closed") return html(refused("Sign-ups are closed", "New assistants cannot be created right now."), 403);

    if (!mine && !(await create(db, email, settings.limit, now)) && !(await find(db, email))) {
      return html(refused("No room right now", "The server is carrying as many assistants as it can. Ask whoever runs it."), 503);
    }

    return home();
  }

  if (url.pathname === "/retry") {
    await retry(db, email, now);
    return home();
  }

  if (url.pathname === "/delete") {
    await remove(db, email, now);
    return home();
  }

  return html(refused("Not found", "There is nothing at this address."), 404);
}

async function runner(request: Request, url: URL, db: Db): Promise<Response> {
  if (request.method === "GET" && url.pathname === "/runner/work") return json(await work(db));

  if (request.method === "POST" && url.pathname === "/runner/report") {
    const body: unknown = await request.json().catch(() => null);
    const said = report(body);
    if (!said) return json({ error: "not a report" }, 400);

    await record(db, said, Math.floor(Date.now() / 1000));
    return json({});
  }

  return json({ error: "not found" }, 404);
}
