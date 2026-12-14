// The permissions the assistant needs to use this Mac, as the app names them, with no page
// behind it.

export type Permission = "Accessibility" | "ScreenRecording";

const NAMES: Record<Permission, string> = { Accessibility: "Accessibility", ScreenRecording: "Screen Recording" };

/// `payload` as the permissions it names, leaving out what is not one.
export function readPermissions(payload: unknown): Permission[] {
  if (!Array.isArray(payload)) return [];
  const known: Permission[] = [];
  for (const item of payload) if ((item === "Accessibility" || item === "ScreenRecording") && !known.includes(item)) known.push(item);
  return known;
}

/// The name System Settings gives `permission`.
export function permissionName(permission: Permission): string {
  return NAMES[permission];
}

/// What the prompt says for `needed`, one permission or both.
export function accessLine(needed: Permission[]): string {
  const names = needed.map(permissionName);
  const list = names.length > 1 ? `${names.slice(0, -1).join(", ")} and ${names[names.length - 1]}` : names[0] ?? "";
  return `To use this Mac for you, Thingy needs ${list}.`;
}
