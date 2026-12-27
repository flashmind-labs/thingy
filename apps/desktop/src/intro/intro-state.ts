// The introduction a new user walks through after connecting this app: which steps it has, where
// it stopped, and what its examples say. intro.tsx draws it.
import { createStore } from "zustand";
import type { Permission } from "../center/mac-access-state.ts";
import type { MacAccess, MacGroup } from "../settings/mac-settings-state.ts";

export type IntroStep = "model" | "apps" | "mac" | "shortcut";
const ORDER: readonly IntroStep[] = ["model", "apps", "mac", "shortcut"];

/// Where the introduction is: not wanted, waiting for the app to connect, or at a step.
export type Progress = { kind: "none" } | { kind: "waiting" } | { kind: "at"; step: IntroStep };

const STORE_KEY = "thingy.intro";

/// Kept on this computer, since connecting reloads the window and macOS may reopen the app to
/// apply a permission.
export function readProgress(): Progress {
  let kept: string | null = null;
  try { kept = localStorage.getItem(STORE_KEY); } catch { return { kind: "none" }; }
  if (kept === "waiting") return { kind: "waiting" };

  const step = ORDER.find(known => known === kept);
  return step ? { kind: "at", step } : { kind: "none" };
}

export function keepProgress(progress: Progress) {
  try {
    if (progress.kind === "none") localStorage.removeItem(STORE_KEY);
    else localStorage.setItem(STORE_KEY, progress.kind === "at" ? progress.step : "waiting");
  } catch { /* Without storage the introduction starts over with the window. */ }
}

/// What decides which steps this app and its server need.
export interface Needs { model: boolean; apps: boolean; mac: boolean; shortcut: boolean }

export function stepsFor(needs: Needs): IntroStep[] {
  return ORDER.filter(step => needs[step]);
}

/// The step to show first: the one it stopped at, or the next one still needed.
export function firstStep(steps: readonly IntroStep[], progress: Progress): IntroStep | null {
  if (progress.kind !== "at") return steps[0] ?? null;
  const from = ORDER.indexOf(progress.step);
  return steps.find(step => ORDER.indexOf(step) >= from) ?? null;
}

/// What the first chat after the introduction offers; null in every other chat.
export interface FirstChat { apps: string[]; prompts: string[] }
export const firstChat = createStore<{ offer: FirstChat | null }>(() => ({ offer: null }));

export function firstChatFor(apps: readonly ExampleApp[], commands: boolean): FirstChat {
  return {
    apps: apps.map(app => app.name),
    prompts: [
      ...apps.slice(0, 2).map(app => app.first),
      "Brief me every weekday at 8:00",
      ...(commands ? ["Tidy my Downloads folder"] : []),
      ...(apps.length ? [] : ["What can you help me with?"]),
    ],
  };
}

/// The permissions macOS asks for before Thingy can do what a switch allows.
const GROUP_PERMISSIONS: Record<MacGroup, readonly Permission[]> = { commands: ["FullDiskAccess"], screen: ["Accessibility", "ScreenRecording"] };

export function permissionsFor(access: MacAccess, group: MacGroup): readonly Permission[] {
  return access[group] ? GROUP_PERMISSIONS[group] : [];
}

/// An app the introduction offers, with an example of Thingy asking before it acts.
export interface ExampleApp {
  slug: string; name: string; what: string;
  ask: string; found: string; title: string; fields: [string, string][]; done: string;
  /// A prompt for the first chat that uses it.
  first: string;
}

export const EXAMPLES: readonly ExampleApp[] = [
  {
    slug: "gmail", name: "Gmail", what: "Finds, summarizes and drafts mail",
    ask: "Tell Marta I will be ten minutes late", found: "Marta wrote this morning about lunch at 13:30. Here is a reply.",
    title: "Send this email?", fields: [["To", "Marta"], ["Text", "Running ten minutes late, see you at 13:40."]], done: "Sent to Marta.",
    first: "What in my inbox needs a reply?",
  },
  {
    slug: "googlecalendar", name: "Google Calendar", what: "Knows your day and finds free time",
    ask: "Move the dentist to Friday", found: "Friday at 10:15 is free.",
    title: "Change this event?", fields: [["Event", "Dentist"], ["New time", "Friday, 10:15 to 11:00"]], done: "Moved to Friday at 10:15.",
    first: "What does my week look like?",
  },
  {
    slug: "fastmail", name: "Fastmail", what: "Mail, contacts and calendar",
    ask: "Archive the newsletters from this week", found: "I found 17 newsletters since Monday.",
    title: "Archive 17 emails?", fields: [["From", "Newsletters"], ["Since", "Monday"]], done: "Archived 17 emails.",
    first: "Which newsletters came this week?",
  },
  {
    slug: "telegram", name: "Telegram", what: "Catches you up on long chats",
    ask: "Tell the climbing group I am in for Sunday", found: "They meet at 09:30 by the station.",
    title: "Send this message?", fields: [["To", "Climbing group"], ["Text", "I am in for Sunday."]], done: "Sent to the group.",
    first: "What did I miss on Telegram today?",
  },
];
