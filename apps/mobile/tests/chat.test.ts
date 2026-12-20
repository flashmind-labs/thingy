import { toBuffer } from "qrcode";
import { test } from "node:test";
import { chromium, webkit } from "playwright";
for (const browser of [chromium, webkit]) {
  test(
    browser.name() +
      " connects, opens history, streams a reply and starts another chat",
    async (t) => {
      const instance = await browser.launch();
      t.after(() => instance.close());
      const page = await instance.newPage({
        viewport: { width: 375, height: 720 },
      });
      page.setDefaultTimeout(5000);
      await page.route("https://mobile.test/**", (route) =>
        route.fulfill({
          path:
            "dist/" +
            (new URL(route.request().url()).pathname.slice(1) || "index.html"),
        }),
      );
      await page.addInitScript(() => {
        let linked = false;
        const browserMode = () => location.search === "?image";
        Object.assign(window, {
          __TAURI_INTERNALS__: {
            transformCallback: () => 1,
            invoke: async (
              cmd: string,
              args: {
                address: string;
                code: string;
                value: string;
                delta: { onmessage: (text: string) => void };
              },
            ) => {
              if (cmd === "plugin:barcode-scanner|request_permissions")
                return { camera: "granted" };
              if (cmd === "plugin:barcode-scanner|scan")
                return { content: "example" };
              if (cmd === "scan_assistant")
                return {
                  address: "iroh:example",
                  code:
                    args.value === "thingy-join:ABCDE54321"
                      ? "ABCDE54321"
                      : "ABCDE12345",
                };
              if (cmd === "chats")
                return linked ? [{ title: "Welcome", id: "1" }] : null;
              if (cmd === "connect")
                linked =
                  args.address === "iroh:example" &&
                  args.code === (browserMode() ? "ABCDE54321" : "ABCDE12345");
              if (cmd === "history") return [[false, "Hello"]];
              if (cmd === "send") {
                args.delta.onmessage("It ");
                args.delta.onmessage("works");
              }
              if (cmd === "new_id") return "2";
            },
          },
        });
      });
      await page.goto("https://mobile.test/");
      await page.getByRole("button", { name: "Scan QR code" }).click();
      await page.getByText("Welcome").waitFor();
      await page.goto("https://mobile.test/?image");
      await page.locator('input[type="file"]').setInputFiles({
        name: "invite.png",
        mimeType: "image/png",
        buffer: await toBuffer("thingy-join:ABCDE54321"),
      });

      await page.getByText("Welcome").click();
      await page.getByText("Hello").waitFor();
      await page.locator("textarea").fill("Test");
      await page.getByRole("button", { name: "Send" }).click();
      await page.getByText("It works").waitFor();
      await page.getByText("Chats").click();
      await page.getByRole("button", { name: "New chat" }).click();
      await page.locator("textarea").waitFor();
    },
  );
}
