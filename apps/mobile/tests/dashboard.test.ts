import assert from "node:assert/strict";
import { test } from "node:test";
import { chromium } from "playwright";

test("thingy.js in a top window talks to the app and nothing else", async (t) => {
  const instance = await chromium.launch();
  t.after(() => instance.close());
  const page = await instance.newPage();
  page.setDefaultTimeout(10000);
  await page.addInitScript(() => {
    const sent: unknown[] = [];
    const native = {
      onmessage: null as ((event: { data: string }) => void) | null,
      postMessage(data: string) {
        const request = JSON.parse(data);
        sent.push(request);
        if (request.kind === "thingy-data")
          native.onmessage?.({
            data: JSON.stringify({
              kind: "thingy-answer",
              call: request.call,
              ok: true,
              json: '{"n":7}',
            }),
          });
      },
    };
    Object.assign(window, { thingyNative: native, sent });
  });
  await page.route("https://page.test/**", (r) =>
    r.request().url().endsWith("/thingy.js")
      ? r.fulfill({ path: "dist/dashboard-bridge.js" })
      : r.fulfill({
          contentType: "text/html",
          body: '<script src="thingy.js"></script>',
        }),
  );
  await page.goto("https://page.test/index.html");

  const data = await page.evaluate(() => (window as any).thingy.data("prices"));

  assert.deepEqual(data, { n: 7 });
  assert.deepEqual(await page.evaluate(() => (window as any).sent), [
    { kind: "thingy-ready" },
    { kind: "thingy-data", call: 1, name: "prices" },
  ]);
});
