import assert from "node:assert/strict";
import { test } from "node:test";
import { machineLabel, networkLabel, networkName, rayfishSubtitle, type RayfishNetwork, type RayfishNetworkState } from "../src/settings/rayfish-state.ts";

const network = (state: RayfishNetworkState, name = "home", machines = 2): RayfishNetwork => ({ name, state, machines, can_invite: false, address: null, peers: [] });

test("the row counts the networks, or says why there are none to have", () => {
  const rows = [network("connected"), network("waiting_for_approval")];
  assert.equal(rayfishSubtitle({ unavailable: null, networks: [] }), "Reach MCP servers on your private networks");
  assert.equal(rayfishSubtitle({ unavailable: null, networks: rows.slice(0, 1) }), "1 network");
  assert.equal(rayfishSubtitle({ unavailable: null, networks: rows }), "2 networks");
  assert.equal(rayfishSubtitle({ unavailable: "Not on this server.", networks: [] }), "Not on this server.");
});

test("each network says how far along it is", () => {
  assert.equal(networkLabel(network("connected")), "Connected, 2 other machines");
  assert.equal(networkLabel(network("connected", "home", 1)), "Connected, 1 other machine");
  assert.equal(networkLabel(network("connected", "home", 0)), "Connected, no other machines yet");
  assert.equal(networkLabel(network("connecting")), "Connecting");
  assert.equal(networkLabel(network("waiting_for_approval")), "Waiting for approval");
  assert.equal(networkLabel(network("unknown")), "Unknown");
});

test("each machine says whether it answers", () => {
  assert.deepEqual((["connected", "idle", "offline", "unknown"] as const).map(machineLabel), ["Connected", "Idle", "Offline", "Unknown"]);
});

test("a network that waits is named by the start of its key", () => {
  assert.equal(networkName(network("waiting_for_approval", "ef35da6a64792e15")), "ef35da6a");
  assert.equal(networkName(network("connected", "a-long-network-name")), "a-long-network-name");
});
