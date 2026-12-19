import test from "node:test";
import assert from "node:assert/strict";
import { asOf, balance, dollars, pillLabel, spentLine } from "../src/center/credits-state.ts";

test("the pill shows whole dollars and the popover cents", () => {
  const shown = balance({ remaining: 622.318, used: 377.682, total: 1000 });
  assert.deepEqual(shown, { kind: "shown", short: "$622", remaining: "$622.32", used: "$377.68", total: "$1000.00" });
  if (shown.kind !== "shown") return;
  assert.equal(pillLabel(shown), "OpenRouter credits: $622.32 left");
  assert.equal(spentLine(shown), "$377.68 used · $1000.00 total");
});

test("no balance hides the pill: no answer, an unknown amount or a number that is not one", () => {
  assert.deepEqual(balance(null), { kind: "hidden" });
  assert.deepEqual(balance({ remaining: null, used: 3, total: null }), { kind: "hidden" });
  assert.deepEqual(balance({ remaining: Number.NaN, used: null, total: null }), { kind: "hidden" });
});

test("a key limit without usage shows only what is known", () => {
  const shown = balance({ remaining: 12.34, used: null, total: 50 });
  assert.equal(shown.kind === "shown" && spentLine(shown), "$50.00 total");
  const bare = balance({ remaining: 0, used: null, total: null });
  assert.equal(bare.kind === "shown" && spentLine(bare), "");
  assert.equal(bare.kind === "shown" && bare.short, "$0");
});

test("amounts round half away from zero and never read -$0", () => {
  assert.equal(dollars(12.5, 0), "$13");
  assert.equal(dollars(-0.004, 2), "$0.00");
  assert.equal(dollars(-2.5, 0), "-$3");
  assert.equal(dollars(0.125, 2), "$0.13");
});

test("as of says how old the reading is", () => {
  const now = 10 * 86_400_000;
  assert.equal(asOf(now - 30_000, now), "as of just now");
  assert.equal(asOf(now - 4 * 60_000, now), "as of 4 min ago");
  assert.equal(asOf(now - 3 * 3_600_000, now), "as of 3 h ago");
  assert.equal(asOf(now - 2 * 86_400_000, now), "as of 2 d ago");
});
