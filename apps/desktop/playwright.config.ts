import { defineConfig } from "@playwright/test";

const executablePath = process.env.CHROMIUM_BIN;

export default defineConfig({
  testDir: "./tests/browser",
  fullyParallel: true,
  forbidOnly: Boolean(process.env.CI),
  retries: 0,
  // Room for a computer busy with other work, where WebKit takes many times longer.
  timeout: 90_000,
  expect: { timeout: 15_000 },
  use: {
    browserName: "chromium",
    viewport: { width: 1280, height: 900 },
    launchOptions: executablePath ? { executablePath } : {},
    trace: "retain-on-failure",
  },
  projects: [
    { name: "macOS", use: { userAgent: "Mozilla/5.0 (Macintosh; Intel Mac OS X 10_15_7) AppleWebKit/537.36 Chrome/145.0.0.0 Safari/537.36" } },
    // The Mac app's web view is WebKit; specs that depend on it run here too.
    { name: "WebKit", testMatch: /(chat-attach|chat-quote|find|chat-files|reply-sections|reader-shadow|chat-click-scroll|chat-smooth|sidebar-wheel|server-connection|settings-mcp-react|settings-local-react|settings-secrets-react|window-look)\.spec\.ts/, use: { browserName: "webkit", userAgent: undefined, launchOptions: {} } },
    // Only the specs whose keys or window differ on Windows run again here.
    { name: "Windows", testMatch: /(bar-open-center|bar-recent|chat-archive|chat-composer-react|find|settings-app-permissions-react|settings-local-react|sidebar-rail-react|window-chat-switch)\.spec\.ts/, use: { userAgent: "Mozilla/5.0 (Windows NT 10.0; Win64; x64) AppleWebKit/537.36 Chrome/145.0.0.0 Safari/537.36" } },
  ],
});
