// The website's pages: plain HTML with inline styles, no scripts and nothing
// loaded from elsewhere.

const escapes: Record<string, string> = { "&": "&amp;", "<": "&lt;", ">": "&gt;", '"': "&quot;", "'": "&#39;" };

export function esc(text: string): string {
  return text.replace(/[&<>"']/g, char => escapes[char] ?? char);
}

const STYLE = `
:root { color-scheme: dark }
* { box-sizing: border-box }
body { margin: 0; min-height: 100vh; display: grid; place-items: center; padding: 24px; background: #0A0E0C; color: #E4EEE8;
  font: 16px/24px ui-rounded, -apple-system, "Segoe UI", sans-serif }
main { width: 100%; max-width: 440px; padding: 32px; border: 1px solid #243028; border-radius: 24px; background: #121916; text-align: center }
.mark { width: 64px; height: 64px; margin: 0 auto 24px; border-radius: 20px; background: #F07A6A; color: #0A0E0C; display: grid; place-items: center; font-weight: 700; font-size: 30px }
h1 { margin: 0 0 8px; font-size: 24px; line-height: 32px; text-wrap: balance }
p { margin: 0 0 24px; color: #92A59A; text-wrap: pretty }
b { color: #E4EEE8; font-weight: 600 }
label { display: block; margin: 0 0 8px; text-align: left; font-size: 14px; line-height: 20px; color: #92A59A }
.btn { display: block; width: 100%; padding: 12px 16px; border: 0; border-radius: 999px; background: #3B9B7A; color: #0A0E0C; font: inherit; font-weight: 600; text-decoration: none; cursor: pointer }
.btn.danger { background: #F07A6A }
.btn:hover { filter: brightness(1.08) } .btn:active { transform: scale(.98) }
.btn:focus-visible, textarea:focus-visible, a:focus-visible { outline: 2px solid #3B9B7A; outline-offset: 2px }
.quiet { display: inline-block; margin-top: 24px; color: #92A59A; font-size: 14px; line-height: 20px }
details { margin-top: 24px; text-align: left; color: #92A59A; font-size: 14px; line-height: 20px }
summary { cursor: pointer }
textarea { width: 100%; height: 72px; margin: 0 0 16px; padding: 12px; border: 1px solid #243028; border-radius: 12px; background: #0A0E0C; color: #E4EEE8; font: 12px/16px ui-monospace, Menlo, monospace; resize: none }
details textarea { margin: 12px 0 0 }
.spin { width: 32px; height: 32px; margin: 0 auto 24px; border: 3px solid #243028; border-top-color: #3B9B7A; border-radius: 50%; animation: spin 1s linear infinite }
@keyframes spin { to { transform: rotate(360deg) } }
@media (prefers-reduced-motion: reduce) { .spin { animation: none } }
`;

/// Seconds between looks while the host works.
const WAIT_SECONDS = 3;

function page(title: string, body: string, waiting = false): string {
  const meta = waiting ? `<meta http-equiv="refresh" content="${WAIT_SECONDS};url=/">` : "";

  return `<!doctype html><html lang="en"><head><meta charset="utf-8"><meta name="viewport" content="width=device-width, initial-scale=1">${meta}<title>${esc(title)}</title><style>${STYLE}</style></head><body><main><div class="mark" aria-hidden="true">T</div>${body}</main></body></html>`;
}

/// Nobody has an assistant yet.
export function start(email: string): string {
  return page("Create your assistant", `<h1>Create your assistant</h1><p>You are <b>${esc(email)}</b>. Your assistant runs on a server of its own. Once it is ready, you connect Thingy to it with its address.</p><form method="post" action="/create"><button class="btn" type="submit">Create my assistant</button></form>`);
}

/// Nobody has an assistant yet and sign-ups are closed.
export function closed(email: string): string {
  return page("Sign-ups are closed", `<h1>Sign-ups are closed</h1><p>You are <b>${esc(email)}</b>. New assistants cannot be created right now.</p>`);
}

export function starting(): string {
  return page("Starting your assistant", `<div class="spin" aria-hidden="true"></div><h1>Starting your assistant</h1><p>This takes about a minute. The page updates on its own.</p>`, true);
}

export function ready(address: string, link: string): string {
  return page("Your assistant is ready", `<h1>Your assistant is ready</h1><p>Copy its address and paste it into Thingy, or open Thingy with the button. The first app that connects becomes its owner, so keep the address to yourself.</p><label for="address">Your assistant's address</label><textarea id="address" readonly spellcheck="false">${esc(address)}</textarea><a class="btn" href="${esc(link)}">Open Thingy</a><a class="quiet" href="/delete">Delete my assistant</a>`);
}

export function failed(error: string): string {
  const why = error ? ` The server said: ${esc(error)}` : "";

  return page("It did not start", `<h1>It did not start</h1><p>Your assistant could not be started.${why}</p><form method="post" action="/retry"><button class="btn" type="submit">Try again</button></form><a class="quiet" href="/delete">Delete it</a>`);
}

export function removing(): string {
  return page("Deleting your assistant", `<div class="spin" aria-hidden="true"></div><h1>Deleting your assistant</h1><p>The page updates on its own.</p>`, true);
}

export function confirmDelete(closed: boolean): string {
  const again = closed ? " Sign-ups are closed, so you cannot create a new one." : "";

  return page("Delete your assistant?", `<h1>Delete your assistant?</h1><p>Its chats, memories, routines and connected apps are erased. This cannot be undone.${again}</p><form method="post" action="/delete"><button class="btn danger" type="submit">Delete it</button></form><a class="quiet" href="/">Keep it</a>`);
}

export function refused(title: string, why: string): string {
  return page(title, `<h1>${esc(title)}</h1><p>${esc(why)}</p>`);
}
