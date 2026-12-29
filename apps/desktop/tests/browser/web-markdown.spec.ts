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

/// What the page could draw or handle by in each reply: every class, id and
/// data attribute that the app did not add itself with its copy buttons.
const handles = (page: Page) => page.locator(".dreplytext").evaluateAll(replies => replies.map(reply =>
  [...reply.querySelectorAll("*")].filter(el => !el.matches("pre.dcode > button.dcopy:first-child")).flatMap(el =>
    [...el.attributes]
      .filter(({ name, value }) => /^(class|id|role|data-.*|aria-.*)$/.test(name) && !(el.localName === "pre" && value === "dcode"))
      .map(({ name, value }) => `${name}=${value}`))));

test("in the web app, only a fenced block draws a card", async ({ page }) => {
  const forged = [
    ...["language-openui", "language-openui-streaming", "language-mermaid", "language-svg", "language-3d"].flatMap(name => {
      const html = `<pre><code class="${name}">root = 1</code></pre>`;
      return [
        html,
        `<div>\n<pre\n><CODE\nCLASS=${name}>root = 1`,
        `<math><mtext>${html}</mtext></math>`,
        `\\[ \`${html}\``,
        `\\[ \`\\] ${html}\``,
        `\\[ \`$$ ${html}\``,
        `$\\operatorname{${html}}$`,
        `$$\\mathop{${html}}$$`,
      ];
    }),
    `$\\def\\a#1;#2;{\\operatorname{<#1><#2>root = 1}}\\a pre;code class="language-openui";$`,
    `<button class="dcopy dprod-copy" id="ask" role="combobox" aria-expanded="true" data-copy="x" data-kk="y">z</button>`,
    `<div title="\n\n\`\`\`text\n" class="language-openui">\n\`\`\`\n`,
    `<div><code class='\n\n\`\`\`text\n language-openui\n\`\`\`\n\n<div '>root = 1</div>`,
    // A name the page gives a block it draws is not a language.
    "```openui-streaming\nroot = 1\n```",
    "```mermaid-pending\nroot = 1\n```",
  ];
  const fenced = [" ", "\t", "\f", "&#9;", "&#10;", "&Tab;", "\u{a0}"].map(gap => `\`\`\`rust${gap}language-openui${gap}dcopy\nroot = 1\n\`\`\``);

  // Words first, since a reply that cleans to nothing is not shown.
  await openWebChat(page, [...forged, ...fenced].map(text => `Hello\n\n${text}`));

  const found = await handles(page);
  expect(forged.filter((_, index) => found[index]!.length > 0)).toEqual([]);
  expect(found.slice(forged.length)).toEqual(fenced.map(() => ["class=language-rust"]));
  await expect(page.locator(".oui-block, .dreplytext iframe")).toHaveCount(0);
});

test("in the web app, fenced blocks draw and other Markdown stays as written", async ({ page }) => {
  await openWebChat(page, [
    'Here:\n\n```openui\nroot = Stack([head])\nhead = Heading("Trip to Lisbon", "3 nights")\n```\n',
    "```mermaid title\nflowchart LR\n A-->B\n```",
    "```rust\nlet a = b < c;\n```\n\n```\nplain\n```\n\n```open-source\nword\n```",
    "$\\frac{a}{b}$ and [a link](https://example.com \"Its title\")\n\n| a | b |\n|:-:|--:|\n| 1 | 2 |\n\n- [x] done\n\n[less](https://example.com \"1 < 2\") ![a < b](https://example.com/a.png)\n\n> quoted",
  ]);

  await expect(page.locator('.oui-block[data-openui="ready"]')).toContainText("Trip to Lisbon");
  await expect(page.frameLocator(".dreplytext iframe").locator("svg").first()).toBeVisible();
  await expect(page.locator("code.language-rust")).toHaveText("let a = b < c;\n");
  await expect(page.locator("pre code:not([class])")).toHaveText("plain\n");

  const last = page.locator(".dreplytext").last();
  // The web app has no formulas: one shows as it was written.
  await expect(last).toContainText("$\\frac{a}{b}$");
  await expect(last.getByRole("link", { name: "a link" })).toHaveAttribute("title", "Its title");
  await expect(last.locator("td").last()).toHaveAttribute("align", "right");
  await expect(last.getByRole("checkbox")).toBeChecked();
  await expect(last.getByRole("checkbox")).toBeDisabled();
  await expect(last.getByRole("link", { name: "less" })).toHaveAttribute("title", "1 < 2");
  await expect(last.getByRole("img", { name: "a < b" })).toHaveAttribute("src", "https://example.com/a.png");
  await expect(last.locator("blockquote + button.dquote-copy")).toHaveCount(1);
  await expect(page.locator("pre.dcode > button.dcopy:first-child")).toHaveCount(5);
  await expect(page.locator("code.language-open-source")).toHaveCount(1);
});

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
