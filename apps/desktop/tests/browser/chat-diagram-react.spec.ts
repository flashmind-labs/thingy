import { expect, test } from "@playwright/test";
import { openDesktop } from "./harness.ts";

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
