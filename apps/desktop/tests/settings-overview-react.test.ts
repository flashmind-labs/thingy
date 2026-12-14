import test from "node:test";
import assert from "node:assert/strict";
import { createElement } from "react";
import { renderToStaticMarkup } from "react-dom/server";
import { AppsOverview } from "../src/settings/overview-view.tsx";

const noop = () => {};
test("the bar's Apps overview keeps its loading and empty states", () => {
  assert.match(renderToStaticMarkup(createElement(AppsOverview, { apps: null, open: noop })), /dskel/);
  assert.match(renderToStaticMarkup(createElement(AppsOverview, { apps: [], open: noop })), /Gmail, Calendar, Notion and more/);
});
