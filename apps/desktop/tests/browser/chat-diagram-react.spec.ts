import { expect, test } from "@playwright/test";
import { openDesktop, pageErrors } from "./harness.ts";
// @ts-expect-error a plain JavaScript helper shared with the renderer's own tests
import { box, glb } from "../../../diagrams/tests/glb.mjs";

test("inline SVG drawings and 3D scenes mount sandboxed frames and expand", async ({ page }) => {
  const svg = '<svg viewBox="0 0 120 60"><rect width="120" height="60" fill="#5e6ad2"/></svg>';
  const scene = JSON.stringify({ title: "Cube", objects: [{ type: "box", color: "#5e6ad2" }] });
  const history = [
    { role: "user", text: "Draw", at: 1, images: [], model: "", thinking: "" },
    {
      role: "assistant",
      steps: [{
        kind: "text",
        html: `<pre><code class="language-svg">${svg.replace(/</g, "&lt;")}</code></pre><pre><code class="language-3d">${scene}</code></pre>`,
      }],
      replies: [],
      model: "",
    },
  ];
  await openDesktop(page, { status: { link: "linked", signed_out: false, server: true, live: false, session: null }, open_session: history, session_agents: [], session_files: [], session_sources: [] });
  await page.evaluate(() => window.__navigation.open({ chat: { session: "chat-example" } }));

  const svgFrame = page.locator('iframe[title="SVG drawing"]');
  const sceneFrame = page.locator('iframe[title="3D scene"]');
  await expect(svgFrame).toHaveCount(1);
  await expect(sceneFrame).toHaveCount(1);
  await expect(svgFrame).toHaveAttribute("sandbox", "allow-scripts");
  await expect(sceneFrame).toHaveAttribute("sandbox", "allow-scripts");
  await expect(sceneFrame).toHaveAttribute("src", "diagrams/scene3d.html");

  await sceneFrame.evaluate(frame => window.dispatchEvent(new MessageEvent("message", { source: (frame as HTMLIFrameElement).contentWindow, data: { kind: "thingy-diagram", action: "expand" } })));
  const dialog = page.getByRole("dialog", { name: "3D scene" });
  await expect(dialog).toBeVisible();
  await expect(dialog.locator("iframe")).toHaveAttribute("src", "diagrams/scene3d.html");
  await expect(dialog.locator("iframe")).toHaveAttribute("sandbox", "allow-scripts");
});

test("a 3D scene gets the model it names, and its larger view reads nothing again", async ({ page }) => {
  const errors = pageErrors(page);
  const cube = glb({ nodes: [{ name: "cube", positions: box([0, 0, 0], [1, 1, 1]) }] }).toString("base64");
  const chat = (file: string) => [
    { role: "user", text: "Draw", at: 1, images: [], model: "", thinking: "" },
    { role: "assistant", steps: [{ kind: "text", html: `<pre><code class="language-3d">${JSON.stringify({ objects: [{ type: "model", file }] })}</code></pre>` }], replies: [], model: "" },
  ];
  await openDesktop(page, { status: { link: "linked", signed_out: false, server: true, live: false, session: null }, open_session: chat("m1"), file_data: cube, session_agents: [], session_files: [], session_sources: [] });
  await page.evaluate(() => window.__navigation.open({ chat: { session: "chat-example" } }));
  const inline = page.locator('.dreplytext iframe[title="3D scene"]').contentFrame();
  await expect(inline.locator("#meta")).toHaveText("1 object · 12 triangles");
  await expect(inline.locator("#status")).toHaveText("");

  await inline.getByRole("button", { name: "Expand" }).click();
  await expect(page.getByRole("dialog", { name: "3D scene" }).locator("iframe").contentFrame().locator("#meta")).toHaveText("1 object · 12 triangles");
  const reads = await page.evaluate(() => window.__navigation.calls().filter(call => call.command === "file_data").map(call => call.args));
  expect(reads).toEqual([{ id: "m1", name: "m1.glb", mime: "model/gltf-binary" }]);
  await page.keyboard.press("Escape");

  // A model the server lost says so in the scene.
  await page.evaluate(({ history }) => { window.__navigation.rejectWith("file_data", "No longer available"); window.__navigation.respond("open_session", history); }, { history: chat("m2") });
  await page.evaluate(() => window.__navigation.open({ chat: { session: "chat-lost" } }));
  await expect(inline.locator("#status")).toHaveText("This model is no longer available.");

  // Leaving while one is on its way is quiet.
  await page.evaluate(({ history }) => { window.__navigation.hold("file_data"); window.__navigation.respond("open_session", history); }, { history: chat("m3") });
  await page.evaluate(() => window.__navigation.open({ chat: { session: "chat-slow" } }));
  await expect(inline.locator("#status")).toHaveText("Loading model...");
  await page.evaluate(() => window.__navigation.respond("open_session", []));
  await page.evaluate(() => window.__navigation.open({ chat: { session: "chat-other" } }));
  await expect(inline.locator("#status")).toHaveCount(0);
  await page.evaluate(() => window.__navigation.release("file_data"));
  await page.waitForTimeout(300);
  // The harness reaches into the sandboxed frame, which refuses it.
  expect(errors.filter(error => !/sandboxed and lacks|unload is not allowed/.test(error))).toEqual([]);
});

test("a drawing still being written shows Generating, not its source", async ({ page }) => {
  await openDesktop(page, { status: { link: "linked", signed_out: false, server: true, live: false, session: null }, open_session: [], session_agents: [], session_files: [], session_sources: [] });
  await page.evaluate(() => {
    const reply = document.createElement("div");
    reply.id = "half";
    reply.className = "dcoderen agent md running";
    reply.innerHTML = '<div class="dreplytext"><pre><code class="language-svg-pending">&lt;svg viewBox="0 0 1 1"&gt;</code></pre></div>';
    document.body.prepend(reply);
  });

  await expect(page.locator("#half code")).toBeHidden();
  expect(await page.locator("#half pre").evaluate(pre => getComputedStyle(pre, "::before").content)).toBe('"Generating..."');
});

test.describe("on a phone", () => {
  test.use({ userAgent: "Mozilla/5.0 (Linux; Android 17; Phone) AppleWebKit/537.36 Chrome/145.0.0.0 Mobile Safari/537.36", viewport: { width: 390, height: 780 } });

  test("Back closes a full screen drawing and stays in the chat", async ({ page }) => {
    const history = [
      { role: "user", text: "Draw", at: 1, images: [], model: "", thinking: "" },
      { role: "assistant", steps: [{ kind: "text", html: '<pre><code class="language-svg">&lt;svg viewBox="0 0 120 60"&gt;&lt;rect width="120" height="60" fill="#5e6ad2"/&gt;&lt;/svg&gt;</code></pre>' }], replies: [], model: "" },
    ];
    await openDesktop(page, { status: { link: "linked", signed_out: false, server: true, live: false, session: null }, open_session: history, session_agents: [], session_files: [], session_sources: [] });
    await page.evaluate(() => window.__navigation.open({ chat: { session: "chat-example" } }));
    const inline = page.locator('.dreplytext iframe[title="SVG drawing"]'), dialog = page.getByRole("dialog", { name: "Drawing" });
    const expand = inline.contentFrame().getByRole("button", { name: "Expand" });

    for (let time = 0; time < 2; time++) {
      await expand.click();
      await expect(dialog).toBeVisible();
      await page.goBack();
      await expect(dialog).toHaveCount(0);
      await expect(inline).toBeVisible();
    }

    await expand.click();
    await dialog.locator("iframe").contentFrame().getByRole("button", { name: "Close" }).click();
    await expect(dialog).toHaveCount(0);
    await expect(inline).toBeVisible();

    await page.goBack();
    await expect(inline).toHaveCount(0);
  });
});
