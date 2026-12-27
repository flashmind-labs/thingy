// The user's Rayfish networks, in the words Settings shows.
import { plural } from "../ui/format.ts";

export type RayfishNetworkState = "connected" | "connecting" | "waiting_for_approval" | "unknown";

export type RayfishMachineState = "connected" | "idle" | "offline" | "unknown";

/// Another machine on a network.
export interface RayfishMachine {
  /// Its name, or the start of its key when it has none.
  name: string;
  address: string;
  state: RayfishMachineState;
}

/// One private network Thingy is on, or asked to join.
export interface RayfishNetwork {
  /// Its name, or its key while it waits for approval.
  name: string;
  state: RayfishNetworkState;
  /// The other machines on it.
  machines: number;
  /// Whether Thingy can make invite codes for it.
  can_invite: boolean;
  /// Thingy's own name on it.
  address: string | null;
  /// Those machines by name; empty from a server too old to list them.
  peers: RayfishMachine[];
}

export interface RayfishState {
  /// Why this server cannot use Rayfish; null when it can.
  unavailable: string | null;
  networks: RayfishNetwork[];
}

/// A code that lets one machine join.
export interface RayfishInvite { code: string; expires_secs: number }

/// The page's form: none open, a name for a new network, or a code to join with.
export type RayfishForm = { kind: "closed" } | { kind: "create"; name: string } | { kind: "join"; code: string };

/// How much of a key names a network that has no name yet.
const KEY_START = 8;

export function rayfishSubtitle(state: RayfishState): string {
  if (state.unavailable) return state.unavailable;
  return state.networks.length ? plural(state.networks.length, "network", "networks") : "Reach MCP servers on your private networks";
}

export function networkName(network: RayfishNetwork): string {
  return network.state === "waiting_for_approval" ? network.name.slice(0, KEY_START) : network.name;
}

export function networkLabel(network: RayfishNetwork): string {
  switch (network.state) {
    case "connected": return `Connected, ${network.machines ? plural(network.machines, "other machine", "other machines") : "no other machines yet"}`;
    case "connecting": return "Connecting";
    case "waiting_for_approval": return "Waiting for approval";
    case "unknown": return "Unknown";
  }
}

export function machineLabel(state: RayfishMachineState): string {
  switch (state) {
    case "connected": return "Connected";
    case "idle": return "Idle";
    case "offline": return "Offline";
    case "unknown": return "Unknown";
  }
}

/// Whether MCP servers can go through Rayfish on this server; null is one too old to say.
export function rayfishOffered(state: RayfishState | null): state is RayfishState {
  return state !== null && state.unavailable === null;
}
