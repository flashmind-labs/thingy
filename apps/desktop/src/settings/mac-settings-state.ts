/// What the assistant may do on this Mac, by group: run commands and use files, and see and control the screen.
export interface MacAccess {
  commands: boolean;
  screen: boolean;
}

/// One group of `MacAccess`, as Settings switches it.
export type MacGroup = keyof MacAccess;

/// `access` with `group` turned to `on`; the other group stays as it was.
export function withGroup(access: MacAccess, group: MacGroup, on: boolean): MacAccess {
  return { ...access, [group]: on };
}

/// The rows Settings shows under the Mac switches: setting up permissions, working in the background and the
/// privacy shield are about the screen, so they show only while the screen is allowed.
export function screenOptionsShown(access: MacAccess): boolean {
  return access.screen;
}
