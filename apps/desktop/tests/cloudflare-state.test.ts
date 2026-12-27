import assert from "node:assert/strict";
import { describe, it } from "node:test";
import {
  addressOf, cloudflareCard, cloudflareUnsettled, replaceQuestion, type CloudflareState,
} from "../src/settings/cloudflare-state.ts";

const state = (over: Partial<CloudflareState>): CloudflareState => ({
  unavailable: null, can_change: true, signed_in: false, zones: [], published: null, leftover: null, ...over,
});
const zone = { id: "z1", name: "example.com" };
const site = { url: "https://thingy.example.com", connected: false, problem: "Starting." };

describe("cloudflare card", () => {
  it("hides on a server too old, and from people who cannot change it", () => {
    assert.equal(cloudflareCard(null, true).kind, "hidden");
    assert.equal(cloudflareCard(state({ can_change: false }), true).kind, "hidden");
  });

  it("goes from sign-in to picking a domain to the address", () => {
    assert.deepEqual(cloudflareCard(state({}), true), { kind: "sign_in", leftover: null });
    assert.deepEqual(cloudflareCard(state({ signed_in: true, zones: [zone] }), true), { kind: "pick", zones: [zone], leftover: null });
    assert.deepEqual(cloudflareCard(state({ published: site }), true), { kind: "published", site });
  });

  it("shows a published address even where publishing is not possible", () => {
    const published = state({ published: site, unavailable: "No cloudflared." });
    assert.equal(cloudflareCard(published, true).kind, "published");
    assert.equal(cloudflareCard(published, false).kind, "published");
    assert.deepEqual(cloudflareCard(state({ unavailable: "No cloudflared." }), true), { kind: "unavailable", why: "No cloudflared." });
    assert.equal(cloudflareCard(state({}), false).kind, "unavailable");
  });

  it("looks again only while the address does not answer", () => {
    assert.equal(cloudflareUnsettled(state({ published: site })), true);
    assert.equal(cloudflareUnsettled(state({ published: { ...site, connected: true, problem: null } })), false);
    assert.equal(cloudflareUnsettled(state({})), false);
  });
});

describe("cloudflare address", () => {
  it("takes one label, or none for the domain itself", () => {
    assert.deepEqual(addressOf(" Thingy ", zone), { host: "thingy.example.com" });
    assert.deepEqual(addressOf("", zone), { host: "example.com" });
    for (const bad of ["a.b", "-a", "a-", "a b", "*"]) assert.ok("error" in addressOf(bad, zone), bad);
  });

  it("names what has the address now", () => {
    assert.equal(
      replaceQuestion("thingy.example.com", [{ kind: "A", content: "192.0.2.1" }]),
      "thingy.example.com already points to A 192.0.2.1. Replace it?",
    );
  });
});
