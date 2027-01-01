import { decode, encode } from "@msgpack/msgpack";
import { expect, test, type Page } from "@playwright/test";
import { zstdCompressSync } from "node:zlib";
import { servePages } from "./harness.ts";

type Request = { type: "auth"; zstd: boolean } | { type: "ping" | "cancel" | "chunk" } | { type: "request"; id: number; op: string };

/// Opens the web app, with no Tauri, on a server whose one chat holds `replies`.
async function openWebChat(page: Page, replies: readonly string[]): Promise<void> {
  const answer = (value: unknown) => ({ body: Buffer.from(encode(value)), contentType: "application/msgpack" });
  // HistoryEntry: a prompt, then the replies.
  const entries = [[0, "Hello", 1, null], ...replies.map((text, index) => [1, text, index + 2, [], null, "", ""])];
  const answers: Record<string, unknown> = {
    ListSessions: [{ id: "11111111-2222-4333-8444-555555555555", title: "Example chat", pinned: false, updated_at: Date.now() }],
    GetSession: entries,
    // The user's own chat, with nothing of another person.
    SyncSession: { more: false, turns: [{ revision: { id: 1 }, copied: false, read_shared: false, entries }] },
  };
  await servePages(page);
  await page.route("https://app.test/v1/server", route => route.fulfill(answer({ id: "0".repeat(64), login: false })));
  await page.route("https://app.test/v1/session", route => route.fulfill(answer({ token: "example", expires_in: 3600 })));
  await page.routeWebSocket("wss://app.test/v1/ws", socket => {
    const send = (frame: unknown) => socket.send(Buffer.from(encode(frame)));
    socket.onMessage(data => {
      if (typeof data === "string") return;
      const frame = decode(data) as Request;
      if (frame.type === "auth" && frame.zstd) send({ type: "authed", server: "example", key: "example", guest: false });
      if (frame.type !== "request") return;
      const { id, op } = frame;
      // Compressed, as a server sends a long one.
      if (op in answers) send({ type: "zstd", body: zstdCompressSync(encode({ type: "reply", id, body: encode(answers[op]) })) });
      else send({ type: "error", id, status: 404, refused: null, error: [2] });
    });
  });
  await page.goto("https://app.test/web.html");
  await page.getByRole("button", { name: "Example chat" }).first().click();
  await expect(page.locator(".dreplytext")).toHaveCount(replies.length);
}

test("in the web app, HTML in a message changes nothing outside it", async ({ page }) => {
  const sent: string[] = [];
  await page.route("https://other.test/**", route => { sent.push(new URL(route.request().url()).pathname); return route.fulfill({ body: "" }); });
  await openWebChat(page, [
    "Look\n\n<style>#ask { outline: 7px solid rgb(1, 2, 3) } #sendAsk::after { content: 'Other' } body { background-image: url(https://other.test/style) }</style>",
    'Words\n\n<label for="sendAsk">Press here</label>',
    'Form\n\n<form action="https://other.test/form" method="post"><input name="a" value="b"><select name="c"><option>d</option></select><textarea name="e">f</textarea><button>Go on</button></form>',
    '<div style="position: fixed; inset: 0; z-index: 2147483647; background: url(https://other.test/cover)">Cover</div>',
    '<button popovertarget="ask" popovertargetaction="show">Open</button> <div popover name="body">Popover</div>',
    '<input type="checkbox"> <input type="password"> <video src="https://other.test/video" autoplay></video> <img src="data:image/gif;base64,R0lGODlhAQABAAAAACw=" alt="inline">',
    "[script](javascript:alert(1)) <a href='data:text/html,a'>data</a> <a href='vbscript:a'>vb</a> <a href='https://example.com' target='_top' ping='https://other.test/ping'>safe</a>",
  ]);

  // The controls outside the message keep their look.
  const ask = page.locator("#ask"), send = page.locator("#sendAsk");
  expect.soft(await ask.evaluate(el => getComputedStyle(el).outlineColor)).not.toBe("rgb(1, 2, 3)");
  expect.soft(await send.evaluate(el => getComputedStyle(el, "::after").content)).toBe("none");
  expect.soft(await ask.evaluate(el => {
    const box = el.getBoundingClientRect(), top = document.elementFromPoint(box.x + box.width / 2, box.y + box.height / 2);
    return top !== null && (el.contains(top) || top.contains(el));
  })).toBe(true);

  // No click in a message presses them, or leaves the page.
  await ask.evaluate(el => { el.textContent = "A draft"; el.dispatchEvent(new InputEvent("input", { bubbles: true })); });
  await send.evaluate(el => { el.removeAttribute("disabled"); el.addEventListener("click", event => { event.stopImmediatePropagation(); el.dataset.pressed = ""; }, true); });
  await page.getByText("Press here").evaluate((el: HTMLElement) => el.click());
  expect.soft(await send.getAttribute("data-pressed")).toBeNull();
  await page.getByText("Go on").evaluate((el: HTMLElement) => el.click());
  await page.waitForLoadState("networkidle");
  expect.soft(sent).toEqual([]);
  expect.soft(page.url()).toContain("https://app.test/");

  const messages = page.locator(".dreplytext");
  const left = await messages.evaluateAll(all => all.flatMap(reply => [
    ...[...reply.querySelectorAll("style, form, label, input, select, textarea, button, video")].map(el => el.localName),
    ...[...reply.querySelectorAll("*")].flatMap(el => el.getAttributeNames()).filter(name => !["href", "alt", "title", "src"].includes(name)),
  ]));
  expect.soft(left).toEqual([]);
  expect.soft(await messages.locator("a[href]").evaluateAll(links => links.map(link => link.getAttribute("href")))).toEqual(["https://example.com"]);
  expect.soft(await messages.locator("img[src]").count()).toBe(0);
});

test("while a reply streams an inline link or image URL, only the link label shows until it closes", async ({ page }) => {
  const sessionId = "11111111-2222-4333-8444-555555555555";
  const answer = (value: unknown) => ({ body: Buffer.from(encode(value)), contentType: "application/msgpack" });
  const answers: Record<string, unknown> = {
    ListSessions: [{ id: sessionId, title: "Example chat", pinned: false, updated_at: Date.now() }],
    GetSession: [],
    SyncSession: { more: false, turns: [] },
    FindSiteIcon: `data:image/svg+xml,${encodeURIComponent('<svg xmlns="http://www.w3.org/2000/svg" width="16" height="16"><circle cx="8" cy="8" r="8"/></svg>')}`,
  };
  let chatStream: { id: number; send: (frame: unknown) => void } | null = null;

  await servePages(page);
  await page.route("https://app.test/v1/server", route => route.fulfill(answer({ id: "0".repeat(64), login: false })));
  await page.route("https://app.test/v1/session", route => route.fulfill(answer({ token: "example", expires_in: 3600 })));
  await page.route("https://cdn.test/**", route => route.fulfill({ body: "<svg xmlns='http://www.w3.org/2000/svg' width='10' height='10'/>", contentType: "image/svg+xml" }));
  await page.routeWebSocket("wss://app.test/v1/ws", socket => {
    const send = (frame: unknown) => socket.send(Buffer.from(encode(frame)));
    socket.onMessage(data => {
      if (typeof data === "string") return;
      const frame = decode(data) as Request;
      if (frame.type === "auth" && frame.zstd) send({ type: "authed", server: "example", key: "example", guest: false });
      if (frame.type !== "request") return;
      const { id, op } = frame;
      if (op === "Chat") {
        chatStream = { id, send };
        send({ type: "frame", id, body: encode([7, "run-1", sessionId]) });
        return;
      }
      if (op in answers) send({ type: "reply", id, body: encode(answers[op]) });
      else send({ type: "error", id, status: 404, refused: null, error: [2] });
    });
  });

  await page.goto("https://app.test/web.html");
  await page.getByRole("button", { name: "Example chat" }).first().click();
  await page.locator("#ask").fill("Connect app");
  await page.locator("#ask").press("Enter");
  await expect.poll(() => chatStream !== null).toBe(true);

  const emitDelta = (delta: string) => {
    chatStream!.send({ type: "frame", id: chatStream!.id, body: encode([0, delta]) });
  };

  const oauthStart = "https://auth.test/oauth/authorize?response_type=code&client_id=00000000-0000-0000-0000-000000000000&scope=";
  const oauthScopes = Array.from({ length: 24 }, (_, i) => `area-${i}%3Aread+area-${i}%3Awrite`).join("+");
  const fullUrl = `${oauthStart}${oauthScopes}&note=(test)`;

  emitDelta(`MCP added. [Sign in to Example](${oauthStart}${oauthScopes}&note=(test)`);

  const reply = page.locator(".dcoderen.agent .dreplytext");
  await expect(reply).toHaveText("MCP added. Sign in to Example");
  await expect(reply.locator("a")).toHaveText("Sign in to Example");
  await expect(reply.locator("a[href]")).toHaveCount(0);

  // Close the link (after the inner balanced paren) and start streaming an image URL.
  emitDelta(") Ready. ![Diagram](https://cdn.test/diagram.svg?token=partial");
  await expect(reply).toHaveText("MCP added. Sign in to Example Ready.");
  await expect(reply.locator("a[href]")).toHaveAttribute("href", fullUrl);
  await expect(reply.locator("img")).toHaveCount(0);

  emitDelta(")");
  await expect(reply.locator("img")).toHaveAttribute("src", "https://cdn.test/diagram.svg?token=partial");

  const bare = "https://github.com/example/project/pull/79";
  emitDelta(` PR: ${bare}`);
  const link = reply.locator(`a[href="${bare}"]`);
  await expect(link).toHaveAttribute("title", bare);
  await expect(link).toHaveText("example/project#79");
  await expect(link).toHaveCSS("box-shadow", "none");
  await expect(link.locator(".dlink-icon.github")).toBeVisible();

  // A link's icon stays as the text after it streams in, and is not drawn again.
  emitDelta("\n\nDocs: https://example.com/docs and");
  const icon = reply.locator(".dlink-icon[data-shown] img");
  await expect(icon).toHaveCount(1);
  const drawn = await icon.elementHandle();
  emitDelta(" more words after it.");
  await expect(reply).toContainText("more words after it.");
  expect(await drawn?.evaluate(image => image.isConnected)).toBe(true);
  await expect(reply.locator(".dlink-icon[data-shown]")).toHaveCount(1);
  await expect(reply.getByText("Sign in to Example")).toBeVisible();

  chatStream!.send({ type: "frame", id: chatStream!.id, body: encode([5, "completed"]) });
  chatStream!.send({ type: "done", id: chatStream!.id });
});
