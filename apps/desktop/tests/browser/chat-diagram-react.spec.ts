import { expect, test } from "@playwright/test";
import { openDesktop } from "./harness.ts";

test("diagram dialog keeps its sandboxed frame and restores focus", async ({ page }) => {
  const source = "graph TD; A-->B";
  const history = [{ role: "user", text: "Draw", at: 1, images: [], model: "", thinking: "" }, { role: "assistant", steps: [{ kind: "text", html: `<pre><code class="language-mermaid">${source}</code></pre>` }], replies: [], model: "" }];
  await openDesktop(page, { status: { link: "linked", signed_out: false, server: true, live: false, session: null }, open_session: history, session_agents: [], session_files: [], session_sources: [] });
  await page.evaluate(() => window.__navigation.open({ chat: { session: "chat-example" } }));
  const worker = page.locator('iframe[title="Diagram renderer"]');
  await expect(worker).toHaveCount(1);
  await page.evaluate(value => {
    const frame = document.querySelector<HTMLIFrameElement>('iframe[title="Diagram renderer"]');
    window.dispatchEvent(new MessageEvent("message", { source: frame?.contentWindow, data: { kind: "thingy-diagram", action: "rendered", source: value, svg: "<svg></svg>" } }));
  }, source);
  const preview = page.locator('iframe[title="Mermaid diagram"]').first();
  await expect(preview).toHaveCount(1);
  const ask = page.locator("#ask"); await ask.focus();
  await preview.evaluate(frame => window.dispatchEvent(new MessageEvent("message", { source: (frame as HTMLIFrameElement).contentWindow, data: { kind: "thingy-diagram", action: "expand" } })));
  const dialog = page.getByRole("dialog", { name: "Diagram" });
  await expect(dialog).toBeVisible();
  const frame = dialog.locator("iframe");
  await expect(frame).toHaveAttribute("sandbox", "allow-scripts");
  await expect(frame).toHaveAttribute("referrerpolicy", "no-referrer");
  await frame.evaluate(element => window.dispatchEvent(new MessageEvent("message", { source: (element as HTMLIFrameElement).contentWindow, data: { kind: "thingy-diagram", action: "close" } })));
  await expect(dialog).toHaveCount(0);
  await expect(ask).toBeFocused();
});

test("a Mermaid block renders with Reduce motion on", async ({ page }) => {
  await page.emulateMedia({ reducedMotion: "reduce" });
  const source = "graph TD; A-->B";
  const history = [{ role: "user", text: "Draw", at: 1, images: [], model: "", thinking: "" }, { role: "assistant", steps: [{ kind: "text", html: `<pre><code class="language-mermaid">${source}</code></pre>` }], replies: [], model: "" }];
  await openDesktop(page, { status: { link: "linked", signed_out: false, server: true, live: false, session: null }, open_session: history, session_agents: [], session_files: [], session_sources: [] });
  await page.evaluate(() => window.__navigation.open({ chat: { session: "chat-example" } }));
  await expect(page.locator('iframe[title="Diagram renderer"]')).toHaveCount(1);
  await page.evaluate(value => {
    const frame = document.querySelector<HTMLIFrameElement>('iframe[title="Diagram renderer"]');
    window.dispatchEvent(new MessageEvent("message", { source: frame?.contentWindow, data: { kind: "thingy-diagram", action: "rendered", source: value, svg: "<svg></svg>" } }));
  }, source);
  await expect(page.locator('iframe[title="Mermaid diagram"]')).toHaveCount(1);
});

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
