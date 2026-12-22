// The script an HTML dashboard loads as `thingy.js`. It runs inside the page, apart from the
// app, and gives the page `window.thingy`.
import type { PageAnswer, PageRequest, PageTheme } from "./dashboard-page-state.ts";

interface Waiting { resolve(value: unknown): void; reject(error: Error): void }

const waiting = new Map<number, Waiting>();
let calls = 0;

// The page's origin is opaque, so it cannot name the app's.
const send = (request: PageRequest) => { window.parent.postMessage(request, "*"); };

function ask(request: (call: number) => PageRequest): Promise<unknown> {
  const call = ++calls;
  return new Promise((resolve, reject) => {
    waiting.set(call, { resolve, reject });
    send(request(call));
  });
}

const api = {
  /// The skin the app draws in; a `thingy-theme` event on `window` tells of a change.
  theme: null as PageTheme | null,
  /// The result of the query declared as `name` when the dashboard was saved.
  data: (name: string) => ask(call => ({ kind: "thingy-data", call, name: String(name) })),
  /// Public JSON from `url`, read by Thingy's server: for an API that refuses browsers.
  fetchJson: (url: string) => ask(call => ({ kind: "thingy-json", call, url: String(url) })),
  /// Opens a web link in the user's browser, from a click.
  open: (url: string) => { send({ kind: "thingy-open", url: String(url) }); },
};

function draw(theme: PageTheme) {
  const root = document.documentElement;
  root.style.colorScheme = theme.dark ? "dark" : "light";
  root.dataset.theme = theme.dark ? "dark" : "light";
  for (const [name, value] of Object.entries(theme.tokens)) root.style.setProperty(`--thingy-${name}`, value);
  api.theme = theme;
  window.dispatchEvent(new CustomEvent("thingy-theme", { detail: theme }));
}

window.addEventListener("message", (event: MessageEvent<PageAnswer>) => {
  if (event.source !== window.parent) return;
  const answer = event.data;

  if (answer.kind === "thingy-theme") return draw(answer.theme);
  if (answer.kind !== "thingy-answer") return;
  const asked = waiting.get(answer.call);
  waiting.delete(answer.call);

  if (answer.ok) asked?.resolve(JSON.parse(answer.json));
  else asked?.reject(new Error(answer.error));
});

// The frame shows this page only, so a link goes to the browser or scrolls the page.
document.addEventListener("click", event => {
  const link = event.target instanceof Element ? event.target.closest("a[href]") : null;
  const href = link?.getAttribute("href") ?? "";
  if (event.defaultPrevented) return;

  if (/^https?:\/\//i.test(href)) {
    event.preventDefault();
    api.open(href);
  } else if (href.startsWith("#")) {
    event.preventDefault();
    if (href.length > 1) document.getElementById(decodeURIComponent(href.slice(1)))?.scrollIntoView({ behavior: "smooth" });
  }
});

Object.defineProperty(window, "thingy", { value: api });
send({ kind: "thingy-ready" });
