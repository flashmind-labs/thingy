// The guided setup for what Thingy needs on this Mac: Accessibility, Screen Recording, Full Disk
// Access for files, then the Microphone for voice, each checked off as macOS grants it, and the
// optional Chrome step that lets the assistant use Chrome's pages. No page behind it.

export type Permission = "Accessibility" | "ScreenRecording" | "FullDiskAccess" | "Microphone";

/// The steps in the order the sheet shows them.
export const STEPS: readonly Permission[] = ["Accessibility", "ScreenRecording", "FullDiskAccess", "Microphone"];

/// The steps that may take effect only once Thingy reopens.
const REOPENS: readonly Permission[] = ["ScreenRecording", "FullDiskAccess"];

const NAMES: Record<Permission, string> = { Accessibility: "Accessibility", ScreenRecording: "Screen Recording", FullDiskAccess: "Full Disk Access", Microphone: "Microphone" };

/// Which permissions macOS has granted Thingy, as `desktop_permissions` answers.
export interface Granted { Accessibility: boolean; ScreenRecording: boolean; FullDiskAccess: boolean; Microphone: boolean }

/// Nothing granted, for a sheet opened before the first check.
export const NONE: Granted = { Accessibility: false, ScreenRecording: false, FullDiskAccess: false, Microphone: false };
const ALL: Granted = { Accessibility: true, ScreenRecording: true, FullDiskAccess: true, Microphone: true };

/// Where Chrome stands, as `desktop_chrome` answers, or unchecked before the sheet's first check:
/// checking sends Chrome an Apple Event, which makes macOS ask, so only the user starts it.
export type ChromeState = "unchecked" | "Ready" | "Automation" | "ChromeJavaScript" | "NotRunning" | "Failed";

/// One step of the sheet: waiting for its Allow, waiting for the switch in System Settings
/// after Allow, or done.
export type StepState = "todo" | "asked" | "done";

/// The setup sheet. It opens on its own once a launch, unless Not now closed it; Settings opens
/// it any time.
export type Setup =
  | { kind: "closed"; dismissed: boolean }
  | { kind: "open"; granted: Granted; asked: Permission[]; chrome: ChromeState };

/// Something that changes the sheet.
export type SetupEvent =
  /// The app found permissions missing: at launch, or when the assistant needed one.
  | { kind: "needed"; missing: Permission[] }
  /// Settings > General asked for the sheet, with what macOS grants now.
  | { kind: "open"; granted: Granted }
  /// A check of what macOS grants now.
  | { kind: "checked"; granted: Granted }
  /// Allow on a step: macOS was asked and its page in System Settings opened.
  | { kind: "asked"; permission: Permission }
  /// A check of Chrome, or the assistant finding a Chrome switch off.
  | { kind: "chrome"; state: ChromeState }
  /// Not now, Esc or a click beside the sheet.
  | { kind: "dismiss" };

export const START: Setup = { kind: "closed", dismissed: false };

/// What `event` makes of `setup`.
export function step(setup: Setup, event: SetupEvent): Setup {
  switch (event.kind) {
    case "needed":
      if (setup.kind === "open" || setup.dismissed || !event.missing.length) return setup;
      // What is not named missing counts as granted until the sheet's first check.
      return { kind: "open", granted: { Accessibility: !event.missing.includes("Accessibility"), ScreenRecording: !event.missing.includes("ScreenRecording"), FullDiskAccess: !event.missing.includes("FullDiskAccess"), Microphone: !event.missing.includes("Microphone") }, asked: [], chrome: "unchecked" };
    case "open":
      return setup.kind === "open" ? setup : { kind: "open", granted: event.granted, asked: [], chrome: "unchecked" };
    case "chrome":
      if (setup.kind === "open") return setup.chrome === event.state ? setup : { ...setup, chrome: event.state };
      // The assistant needed a Chrome switch: the user asked for it just now, so a Not now from
      // earlier does not hold. What macOS grants shows at the sheet's first check.
      if (event.state === "Automation" || event.state === "ChromeJavaScript") return { kind: "open", granted: ALL, asked: [], chrome: event.state };
      return setup;
    case "checked":
      if (setup.kind === "closed") return setup;
      // The last switch went on: the sheet has nothing left to ask. One opened with everything
      // on already stays, to show it.
      if (allGranted(event.granted) && !allGranted(setup.granted)) return { kind: "closed", dismissed: false };
      if (STEPS.every(permission => setup.granted[permission] === event.granted[permission])) return setup;
      return { ...setup, granted: event.granted };
    case "asked":
      if (setup.kind === "closed" || setup.asked.includes(event.permission)) return setup;
      return { ...setup, asked: [...setup.asked, event.permission] };
    case "dismiss":
      // Done with everything on is no Not now: a permission turned off later asks again.
      return { kind: "closed", dismissed: !(setup.kind === "open" && allGranted(setup.granted)) };
  }
}

/// Where `permission` stands in the open sheet.
export function stepState(setup: Extract<Setup, { kind: "open" }>, permission: Permission): StepState {
  if (setup.granted[permission]) return "done";
  return setup.asked.includes(permission) ? "asked" : "todo";
}

/// Whether the sheet should offer to reopen Thingy: Screen Recording or Full Disk Access was
/// asked for and is still off, which is how it looks until macOS has Thingy quit and reopen.
export function offersReopen(setup: Setup): boolean {
  return setup.kind === "open" && REOPENS.some(permission => setup.asked.includes(permission) && !setup.granted[permission]);
}

export function allGranted(granted: Granted): boolean {
  return STEPS.every(permission => granted[permission]);
}

/// `payload` as the permissions it names, leaving out what is not one.
export function readPermissions(payload: unknown): Permission[] {
  if (!Array.isArray(payload)) return [];
  const known: Permission[] = [];
  for (const item of payload) if ((item === "Accessibility" || item === "ScreenRecording" || item === "FullDiskAccess" || item === "Microphone") && !known.includes(item)) known.push(item);
  return known;
}

/// The Chrome switch `payload`, the app's list of missing permissions, names as off; null when
/// it names none.
export function readChromeNeed(payload: unknown): ChromeState | null {
  if (!Array.isArray(payload)) return null;
  if (payload.includes("Automation")) return "Automation";
  return payload.includes("ChromeJavaScript") ? "ChromeJavaScript" : null;
}

/// `payload`, the app's answer to `desktop_chrome`; null when it is not one.
export function readChrome(payload: unknown): ChromeState | null {
  switch (payload) {
    case "Ready": case "Automation": case "ChromeJavaScript": case "NotRunning": case "Failed": return payload;
    default: return null;
  }
}

/// Whether the open sheet keeps checking Chrome: only while it waits for a switch the user is
/// turning on.
export function watchesChrome(chrome: ChromeState): boolean {
  return chrome === "Automation" || chrome === "ChromeJavaScript";
}

/// `payload`, the app's `{ accessibility, screen_recording, full_disk, microphone }`, as what is granted;
/// null when it is not that.
export function readGranted(payload: unknown): Granted | null {
  if (typeof payload !== "object" || payload === null) return null;
  const accessibility: unknown = Reflect.get(payload, "accessibility");
  const screen: unknown = Reflect.get(payload, "screen_recording");
  const fullDisk: unknown = Reflect.get(payload, "full_disk");
  const microphone: unknown = Reflect.get(payload, "microphone");
  if (typeof accessibility !== "boolean" || typeof screen !== "boolean" || typeof fullDisk !== "boolean" || typeof microphone !== "boolean") return null;
  return { Accessibility: accessibility, ScreenRecording: screen, FullDiskAccess: fullDisk, Microphone: microphone };
}

/// The name System Settings gives `permission`.
export function permissionName(permission: Permission): string {
  return NAMES[permission];
}
