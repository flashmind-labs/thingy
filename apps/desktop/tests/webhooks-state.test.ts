import assert from "node:assert/strict";
import { describe, it } from "node:test";
import {
  checkCreate,
  checkEdit,
  checkPublicUrl,
  type Webhook,
} from "../src/settings/webhooks-state.ts";

const sample: Webhook = {
  id: "wh-1",
  name: "Deploy",
  url: "https://server.example.com/webhooks/tok1",
  custom_domain: null,
  has_secret: true,
  prompt: "Summarize deploys",
  chat_id: null,
  enabled: true,
  last_triggered_at: null,
  created_at: 1_700_000_000_000,
  updated_at: 1_700_000_000_000,
};

describe("webhooks-state", () => {
  it("validates and normalizes server public_url", () => {
    assert.deepEqual(checkPublicUrl("https://hooks.example.com/", null), {
      kind: "send",
      request: "https://hooks.example.com",
    });
    assert.deepEqual(checkPublicUrl("https://hooks.example.com/", "https://hooks.example.com"), {
      kind: "unchanged",
    });
    assert.equal(checkPublicUrl("not-a-url", null).kind, "invalid");
    assert.equal(checkPublicUrl("ftp://hooks.example.com", null).kind, "invalid");
  });

  it("checks create webhook drafts", () => {
    assert.equal(
      checkCreate({ name: "  ", custom_domain: "", secret: "", generate_secret: true, prompt: "" }).kind,
      "invalid",
    );
    assert.deepEqual(
      checkCreate({
        name: "Stripe",
        custom_domain: "https://hooks.mybrand.com/",
        secret: "",
        generate_secret: true,
        prompt: "Watch failed payments",
      }),
      {
        kind: "send",
        request: {
          name: "Stripe",
          custom_domain: "https://hooks.mybrand.com",
          secret: null,
          generate_secret: true,
          prompt: "Watch failed payments",
          bot_id: null,
        },
      },
    );
  });

  it("checks edit webhook drafts and detects unchanged", () => {
    assert.deepEqual(
      checkEdit(sample, {
        name: "Deploy",
        custom_domain: "",
        secret: "",
        clear_secret: false,
        prompt: "Summarize deploys",
      }),
      { kind: "unchanged" },
    );

    assert.deepEqual(
      checkEdit(sample, {
        name: "Deploy Prod",
        custom_domain: "https://custom.example.com/",
        secret: "",
        clear_secret: true,
        prompt: "",
      }),
      {
        kind: "send",
        request: {
          id: "wh-1",
          name: "Deploy Prod",
          custom_domain: "https://custom.example.com",
          clear_custom_domain: false,
          secret: null,
          clear_secret: true,
          prompt: null,
          clear_prompt: true,
          bot_id: null,
          clear_bot: false,
          enabled: null,
        },
      },
    );
  });

});
