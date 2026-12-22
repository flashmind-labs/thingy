import test from "node:test";
import assert from "node:assert/strict";
import {
  asOf,
  balance,
  charactersLeft,
  charactersUsed,
  chatGptPlanLabel,
  dollars,
  elevenLabsTitle,
  pillLabel,
  resetName,
  spentLine,
  usagePillState,
} from "../src/center/credits-state.ts";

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

import { cost, tokens, usageSections, type UsageDetails } from "../src/center/credits-state.ts";

test("token counts read short: 950, 12.3k, 123k, 1.2M", () => {
  assert.equal(tokens(0), "0");
  assert.equal(tokens(950), "950");
  assert.equal(tokens(1000), "1k");
  assert.equal(tokens(12_345), "12.3k");
  assert.equal(tokens(123_456), "123k");
  assert.equal(tokens(1_234_567), "1.2M");
});

test("costs show cents from ten cents up and two significant digits below", () => {
  assert.equal(cost(0), "$0");
  assert.equal(cost(0.0421), "$0.042");
  assert.equal(cost(0.000437), "$0.00044");
  assert.equal(cost(0.5), "$0.50");
  assert.equal(cost(12.345), "$12.35");
});

const totals = { calls: 3, input_tokens: 45_210, output_tokens: 1_830, cached_tokens: 38_000, cache_write_tokens: 0, reasoning_tokens: 640, cost: 0.0421 };

test("the popover groups the account, the chat with its background work, and the last reply", () => {
  const details: UsageDetails = {
    account: { today: 0.42, week: 3.1, month: null, total: 75.5 },
    chat: totals,
    background: { ...totals, calls: 1, input_tokens: 4000, output_tokens: 300, reasoning_tokens: null, cost: 0.004 },
    last_reply: { ...totals, calls: 1, reasoning_tokens: null, cached_tokens: 0 },
    served_by: ["Alpha", "Beta"],
    background_served_by: ["Gamma"],
    served_last_day: [],
  };
  const sections = usageSections(details);
  assert.deepEqual(sections.map(s => s.title), ["Account", "This chat", "Last reply"]);
  assert.deepEqual(sections[0]?.rows.map(r => [r.label, r.value]), [["Today", "$0.42"], ["This week", "$3.10"], ["Total spent", "$75.50"]]);
  assert.deepEqual(sections[1]?.rows, [
    { label: "Cost", value: "$0.042", aside: "3 calls" },
    { label: "Input", value: "45.2k", aside: "38k cached" },
    { label: "Output", value: "1.8k", aside: "640 reasoning" },
    { label: "Background", value: "$0.004", aside: "1 call, 4.3k tokens" },
    { label: "Background served by", value: "Gamma", aside: null },
  ]);
  // Unknown reasoning and nothing cached leave the asides out.
  assert.deepEqual(sections[2]?.rows.map(r => r.aside), ["1 call", null, null, null]);
  // The providers that served it close the last reply.
  assert.deepEqual(sections[2]?.rows.at(-1), { label: "Served by", value: "Alpha, Beta", aside: null });
});

test("an old server or a chat with no turns shows only what is known", () => {
  assert.deepEqual(usageSections(null), []);
  const none = { today: null, week: null, month: null, total: null };
  assert.deepEqual(usageSections({ account: none, chat: null, background: null, last_reply: null, served_by: [], background_served_by: [], served_last_day: [] }), []);
});

test("the last 24 hours list each model with its calls, live and background calls included", () => {
  const none = { today: null, week: null, month: null, total: null };
  const model = (id: string, calls: number) => ({ model: id, hosts: [{ provider: "Alpha", calls: calls - 1 }, { provider: "Beta", calls: 1 }], calls, last: "Alpha" });
  const served = [model("ds/flash", 40), model("google/gemini-embedding-2", 9), model("a/1", 5), model("a/2", 4), model("a/3", 3), model("a/4", 2), model("a/5", 2)];
  const sections = usageSections({ account: none, chat: null, background: null, last_reply: null, served_by: [], background_served_by: [], served_last_day: served });
  assert.deepEqual(sections.map(s => s.title), ["Last 24 hours"]);
  assert.deepEqual(sections[0]?.rows[0], { label: "ds/flash", value: "40 calls", aside: null });
  assert.deepEqual(sections[0]?.rows.at(-1), { label: "2 more models", value: "4 calls", aside: null });
});

test("usagePillState combines OpenRouter, ElevenLabs and ChatGPT cleanly", () => {
  const el = { used: 66_300, limit: 100_000, resets_at: 1_800_000_000, tier: "creator" };
  const cg = { connected: true, plan: "pro", email: "user@example.com", tokens_today: 1200, tokens_week: 5400, calls_today: 2, calls_week: 9, usage_url: "https://chatgpt.com/settings/usage" };

  assert.equal(charactersUsed(el), 66);
  assert.equal(charactersLeft(el), "33.7K");
  assert.equal(chatGptPlanLabel("pro"), "ChatGPT Pro");
  assert.equal(chatGptPlanLabel(null), "ChatGPT");
  assert.equal(resetName(1_800_000_000, (1_800_000_000 - 3 * 3600 - 20 * 60) * 1000), "in 3h 20m");
  assert.match(elevenLabsTitle(el, (1_800_000_000 - 2 * 86_400) * 1000), /ElevenLabs: 33,700 of 100,000 characters left · resets in 2d/);

  const orOnly = usagePillState({ remaining: 23.4, used: 10, total: 33.4 });
  assert.equal(orOnly.visible, true);
  assert.equal(orOnly.ariaLabel, "OpenRouter credits: $23.40 left");
  assert.equal(orOnly.dialogLabel, "OpenRouter credits");

  const combined = usagePillState({ remaining: 23.4, used: 10, total: 33.4, elevenlabs: el, chatgpt: cg });
  assert.equal(combined.visible, true);
  assert.equal(combined.ariaLabel, "OpenRouter credits: $23.40 left · ElevenLabs: 33.7K left");
  assert.equal(combined.dialogLabel, "Usage and credits");

  const chatGptOnly = usagePillState({ remaining: null, used: null, total: null, chatgpt: cg });
  assert.equal(chatGptOnly.visible, true);
  assert.equal(chatGptOnly.ariaLabel, "ChatGPT Pro");
});
