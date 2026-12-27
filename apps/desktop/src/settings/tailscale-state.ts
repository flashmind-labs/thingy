// The user's Tailscale, in the words Settings shows.
import { plural } from "../ui/format.ts";

export type TailscaleStatus = "signed_out" | "signing_in" | "waiting_for_approval" | "connecting" | "connected" | "expired" | "unknown";

/// Another machine on the tailnet.
export interface TailscaleMachine { name: string; address: string; online: boolean }

export interface TailscaleState {
  /// Why this server cannot use Tailscale; null when it can.
  unavailable: string | null;
  status: TailscaleStatus;
  /// The page to sign in on, while the user is doing so.
  sign_in_url: string | null;
  tailnet: string | null;
  /// Thingy's own name on it.
  address: string | null;
  machines: TailscaleMachine[];
}

export function tailscaleSubtitle(state: TailscaleState): string {
  if (state.unavailable) return state.unavailable;

  switch (state.status) {
    case "signed_out": return "Reach MCP servers on your tailnet";
    case "signing_in": return "Finish signing in in your browser";
    case "waiting_for_approval": return "Waiting for an admin of your tailnet to approve Thingy";
    case "connecting": return "Connecting";
    case "connected": return `Connected, ${state.machines.length ? plural(state.machines.length, "other machine", "other machines") : "no other machines yet"}`;
    case "expired": return "The sign-in ran out";
    case "unknown": return "Unknown";
  }
}

/// Whether MCP servers can go through Tailscale on this server; null is one too old to say.
export function tailscaleOffered(state: TailscaleState | null): state is TailscaleState {
  return state !== null && state.unavailable === null;
}
