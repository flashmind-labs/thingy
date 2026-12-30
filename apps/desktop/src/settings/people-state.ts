// Settings > People: who is on the server and what its admin shares with them.
// Pure; people-view.tsx draws it.

export interface Member {
  id: string;
  name: string;
  joined_at: number;
  /// They lost access, and their data is still kept.
  removed: boolean;
  /// What their calls on the server's keys cost in the last 30 days.
  cost_usd: number;
}

export interface PendingMember {
  id: string;
  name: string;
  expires_at: number;
}

export type SharedUse = "web_search" | "decisions" | "chat_models" | "memory_search" | "voice" | "media" | "unknown";

export interface SharedUseState {
  shared_use: SharedUse;
  /// The service that does it, such as `Firecrawl`.
  service: string;
  shared: boolean;
}

/// Who is on the server; a member gets only the uses shared with them.
export interface People {
  admin: boolean;
  members: Member[];
  invites: PendingMember[];
  uses: SharedUseState[];
}

/// A new invitation; the server shows its code once.
export interface Invitation {
  link: string;
  code: string;
  qr_svg: string;
}

const USES: Record<SharedUse, { title: string; about: string }> = {
  web_search: { title: "Web search", about: "Search and read the web" },
  decisions: { title: "Decisions", about: "Quick checks, such as sorting events and saving memories" },
  chat_models: { title: "Chat models", about: "Chats and background work without a ChatGPT of their own" },
  memory_search: { title: "Memory search", about: "Find memories and files by meaning" },
  voice: { title: "Voice", about: "Dictation, live mode and reading aloud" },
  media: { title: "Pictures, video and 3D", about: "Make and edit media" },
  unknown: { title: "Other", about: "Update Thingy to see what this is" },
};

export const useTitle = (use: SharedUse) => USES[use].title;
export const useAbout = (use: SharedUse) => USES[use].about;

const DAY = 24 * 60 * 60 * 1000;

/// How long an invitation still works.
export function inviteLeft(expiresAt: number, now: number): string {
  const days = Math.ceil((expiresAt - now) / DAY);
  if (days <= 0) return "Expired";
  return days === 1 ? "Invited, 1 day left" : `Invited, ${days} days left`;
}

/// The line under a person's name.
export function memberLine(member: Member): string {
  if (member.removed) return "Removed. Their data is still on the server.";
  const joined = `Joined ${new Date(member.joined_at).toLocaleDateString()}`;
  return member.cost_usd >= 0.01 ? `${joined} · $${member.cost_usd.toFixed(2)} on your keys in 30 days` : joined;
}
