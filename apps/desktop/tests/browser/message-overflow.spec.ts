import { expect, test } from "@playwright/test";
import { readFile } from "node:fs/promises";

for (const width of [1280, 390]) {
  test(`nested message lists fit at ${width}px`, async ({ page }) => {
    await page.setViewportSize({ width, height: 900 });
    await page.route("https://app.test/skins.css", async route => {
      await route.fulfill({ contentType: "text/css", body: await readFile(new URL("../../dist/skins.css", import.meta.url), "utf8") });
    });
    await page.setContent('<base href="https://app.test/"><div class="dbody"><div class="dcoderlog"><div class="dcoderen user md"><b>You</b><div class="said"></div></div></div></div>');
    await page.addStyleTag({ content: await readFile(new URL("../../dist/style.css", import.meta.url), "utf8") });
    await page.locator('.said').evaluate(node => {
      const list = document.createElement('ol');
      const item = document.createElement('li');
      item.textContent = 'Conversation summary';
      const nested = document.createElement('ul');

      for (let i = 0; i < 4; i++) {
        const row = document.createElement('li');
        row.textContent = 'A longer description of the requested changes and the remaining work. '.repeat(12);
        nested.append(row);
      }

      item.append(nested);
      list.append(item);
      node.append(list);
    });
    expect(await page.locator('.dbody').evaluate(node => node.scrollWidth - node.clientWidth)).toBeLessThanOrEqual(1);

    for (const item of await page.locator('li').all()) {
      expect(await item.evaluate(node => node.scrollWidth - node.clientWidth)).toBeLessThanOrEqual(1);
    }
  });
}

test("a fenced block in a prompt is monospace, fills the bubble and scrolls sideways", async ({ page }) => {
  await page.setViewportSize({ width: 600, height: 900 });
  const code = `const line = "${"a long line of code ".repeat(20)}";`;
  await page.setContent(`<div class="dbody"><div class="dcoderlog"><div class="dcoderen user md"><b>You</b><div class="said"><p>Why?<br>Look:</p><pre><code class="language-js">${code}</code></pre><p>Uses <code>line</code></p></div></div></div></div>`);
  for (const sheet of ["skins.css", "style.css"]) await page.addStyleTag({ content: await readFile(new URL(`../../dist/${sheet}`, import.meta.url), "utf8") });
  const shape = await page.locator(".said pre").evaluate(pre => {
    const said = pre.parentElement!, bubble = said.parentElement!, style = getComputedStyle(pre.querySelector("code")!);
    return { font: style.fontFamily, scrolls: pre.scrollWidth > pre.clientWidth, fills: Math.abs(pre.getBoundingClientRect().width - said.getBoundingClientRect().width) <= 1, fits: bubble.scrollWidth <= bubble.clientWidth + 1, shaded: getComputedStyle(pre).backgroundColor !== getComputedStyle(bubble).backgroundColor };
  });
  expect(shape).toEqual({ font: expect.stringMatching(/mono/i), scrolls: true, fills: true, fits: true, shaded: true });
  expect(await page.locator(".said p").first().evaluate(p => p.querySelectorAll("br").length)).toBe(1);
});
