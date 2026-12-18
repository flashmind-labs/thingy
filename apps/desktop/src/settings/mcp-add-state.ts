/// Labels at the start of a host that name a service, not the site.
const GENERIC = new Set(["www", "mcp", "api"]);
const MAX_NAME = 60;

/// A name for the server at `url`, from its host: `https://notes.example.com/mcp` is "Notes",
/// `https://mcp.example.com` is "Example". Empty for an IP address, localhost or no host.
export function nameFromUrl(url: string): string {
  const host = hostOf(url.trim());
  if (!host || host === "localhost" || host.startsWith("[") || /^[\d.]+$/.test(host)) return "";

  const labels = host.split(".").filter(Boolean);
  const site = labels.length > 1 ? labels.slice(0, -1) : labels;
  while (site.length > 1 && GENERIC.has(site[0] ?? "")) site.shift();

  const first = site[0] ?? "";
  return (first.charAt(0).toUpperCase() + first.slice(1)).slice(0, MAX_NAME);
}

/// The add form's name after the URL changed: derived from the URL until the user types a name.
export function nameAfterUrl(form: { name: string; nameTyped: boolean }, url: string): string {
  return form.nameTyped ? form.name : nameFromUrl(url);
}

function hostOf(url: string): string | null {
  if (!url) return null;
  const withScheme = /^[a-z][a-z\d+.-]*:\/\//i.test(url) ? url : `https://${url}`;
  try { return new URL(withScheme).hostname.toLowerCase() || null; } catch { return null; }
}
