import type { PrivacyShield } from "./settings.ts";

/// `shield` with `app` added to its blocked apps; the same shield when it is blank or listed already.
export function blockApp(shield: PrivacyShield, app: string): PrivacyShield {
  const name = app.trim();
  const listed = shield.blocked.some(each => each.toLowerCase() === name.toLowerCase());
  return name === "" || listed ? shield : { ...shield, blocked: [...shield.blocked, name] };
}

/// `shield` without `app` among its blocked apps.
export function unblockApp(shield: PrivacyShield, app: string): PrivacyShield {
  return { ...shield, blocked: shield.blocked.filter(each => each !== app) };
}
