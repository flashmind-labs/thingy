import test from "node:test";
import assert from "node:assert/strict";
import { createElement } from "react";
import { renderToStaticMarkup } from "react-dom/server";
import { AppsOverview } from "../src/settings/overview-view.tsx";

const noop = () => {};
test("the bar's Apps overview keeps its loading and empty states and counts MCP apps", () => {
  assert.match(renderToStaticMarkup(createElement(AppsOverview, { apps: null, open: noop })), /dskel/);
  assert.match(renderToStaticMarkup(createElement(AppsOverview, { apps: [], open: noop })), /Fastmail, Composio and custom apps/);
  assert.match(
    renderToStaticMarkup(createElement(AppsOverview, {
      apps: [{ slug: "fastmail", name: "Fastmail", description: "Email", logo_url: null, connected: true, configured: true, kind: "fastmail" }],
      servers: [{ id: "composio", name: "Composio", url: "https://connect.composio.dev/mcp", connected: true, sign_in: true, tools: [], icon_url: null, transport: null, process: null }],
      open: noop,
    })),
    /2 connected: Fastmail, Composio/,
  );
});
