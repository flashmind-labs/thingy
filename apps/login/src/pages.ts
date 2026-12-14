// The website's pages: plain HTML with inline styles, no scripts and nothing
// loaded from elsewhere, so a token on the page has nowhere to leak to.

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
.btn { display: block; width: 100%; padding: 12px 16px; border: 0; border-radius: 999px; background: #3B9B7A; color: #0A0E0C; font: inherit; font-weight: 600; text-decoration: none; cursor: pointer }
.btn:hover { filter: brightness(1.08) } .btn:active { transform: scale(.98) }
.btn:focus-visible, textarea:focus-visible { outline: 2px solid #3B9B7A; outline-offset: 2px }
details { margin-top: 24px; text-align: left; color: #92A59A; font-size: 14px; line-height: 20px }
summary { cursor: pointer }
textarea { width: 100%; height: 96px; margin-top: 12px; padding: 12px; border: 1px solid #243028; border-radius: 12px; background: #0A0E0C; color: #E4EEE8; font: 12px/16px ui-monospace, Menlo, monospace; resize: none }
`;

function page(title: string, body: string, refresh: string | null = null): string {
  const meta = refresh ? `<meta http-equiv="refresh" content="0;url=${esc(refresh)}">` : "";

  return `<!doctype html><html lang="en"><head><meta charset="utf-8"><meta name="viewport" content="width=device-width, initial-scale=1">${meta}<title>${esc(title)}</title><style>${STYLE}</style></head><body><main><div class="mark" aria-hidden="true">T</div>${body}</main></body></html>`;
}

export function home(): string {
  return page("Thingy", `<h1>Sign in from the app</h1><p>Open Thingy on your computer and choose Sign in. It brings you back here.</p>`);
}

export function confirm(email: string, device: string, code: string): string {
  return page("Sign in to Thingy", `<h1>Sign in to Thingy?</h1><p>You are <b>${esc(email)}</b>. This signs in the app on <b>${esc(device)}</b>. Only continue if you just asked for this on that computer.</p><form method="post" action="/login"><input type="hidden" name="code" value="${esc(code)}"><input type="hidden" name="device" value="${esc(device)}"><button class="btn" type="submit">Sign in</button></form>`);
}

export function done(link: string, token: string): string {
  return page("Back to Thingy", `<h1>You are signed in</h1><p>Thingy should open now. If it does not, use the button.</p><a class="btn" href="${esc(link)}">Open Thingy</a><details><summary>The app did not open</summary>Copy this and paste it into Thingy where it asks for a sign-in code.<textarea readonly aria-label="Sign-in code">${esc(token)}</textarea></details>`, link);
}

export function refused(title: string, why: string): string {
  return page(title, `<h1>${esc(title)}</h1><p>${esc(why)}</p>`);
}
