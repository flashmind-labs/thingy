// Settings > Secrets: what the page checks before it sends, and the
// requests it builds. Values pass through here as typed and are never kept.

/// A secret as Settings lists it (`SecretView`), never with its value.
/// Times are in milliseconds since the Unix epoch.
export interface Secret {
  /// Also its environment variable, such as `GITHUB_TOKEN`.
  name: string;
  /// Where it may go, such as `api.github.com` or `*.github.com`.
  hosts: string[];
  created_at: number;
  updated_at: number;
  /// The server can no longer open it; the user has to enter it again.
  unreadable: boolean;
  /// Its hosts the user allowed it on with Always: commands in any chat,
  /// routine or agent use it there without asking.
  always: string[];
  /// Where the secret comes from when not saved directly in Thingy, such as `1Password`.
  source?: string | null;
}

/// The add form as typed.
export interface AddDraft {
  name: string;
  value: string;
  hosts: string;
}

/// A secret's edit form as typed: its hosts, and a new value or nothing.
export interface EditDraft {
  hosts: string;
  value: string;
}

/// A field of the add or edit form a mistake belongs to.
export type SecretField = "name" | "value" | "hosts";

/// A mistake shown on its field; `form` is one the server sent back.
export interface SecretError {
  field: SecretField | "form";
  message: string;
}

/// What `add_secret` takes.
export interface AddRequest {
  name: string;
  value: string;
  hosts: string[];
}

/// What `update_secret` takes; null keeps that part.
export interface UpdateRequest {
  name: string;
  hosts: string[] | null;
  value: string | null;
}

/// A form checked: the request to send, nothing to send, or why not.
export type Checked<T> = { kind: "send"; request: T } | { kind: "unchanged" } | { kind: "invalid"; error: SecretError };

const NAME_HINT = "Capital letters, digits and _, starting with a letter.";
export const HOSTS_HINT = "The value is sent only to these. Separate them with commas, and use *.example.com for subdomains.";

/// An environment variable name as the server takes it: `GITHUB_TOKEN`.
const NAME_SHAPE = /^[A-Z][A-Z0-9_]*$/;

/// The hosts in a comma or newline separated list, trimmed, lowercased and
/// each once, in the order typed.
export function parseHosts(text: string): string[] {
  const hosts = text.split(/[,\n]/).map(host => host.trim().toLowerCase()).filter(host => host !== "");
  return [...new Set(hosts)];
}

/// The hosts as the edit form starts with them.
export function hostsText(hosts: readonly string[]): string {
  return hosts.join(", ");
}

/// Why `name` cannot be a secret's name; null when it can. The server has
/// the last word, such as on names Thingy sets itself.
export function nameProblem(name: string, taken: readonly Secret[]): string | null {
  if (name === "") return "Enter a name.";
  if (!NAME_SHAPE.test(name)) return NAME_HINT;
  if (taken.some(secret => secret.name === name)) return `You already have ${name}.`;
  return null;
}

/// Why `hosts` cannot be a secret's hosts; null when they can.
export function hostsProblem(hosts: readonly string[]): string | null {
  if (!hosts.length) return "Allow at least one host.";
  const spaced = hosts.find(host => /\s/.test(host));
  if (spaced !== undefined) return `"${spaced}" is not one host. Separate hosts with commas.`;
  return null;
}

/// The add form as a request, or the first mistake in it.
export function checkAdd(draft: AddDraft, taken: readonly Secret[]): Checked<AddRequest> {
  const name = draft.name.trim();
  const named = nameProblem(name, taken);
  if (named !== null) return invalid("name", named);

  const value = draft.value.trim();
  if (value === "") return invalid("value", "Enter the secret's value.");

  const hosts = parseHosts(draft.hosts);
  const hostsWrong = hostsProblem(hosts);
  if (hostsWrong !== null) return invalid("hosts", hostsWrong);

  return { kind: "send", request: { name, value, hosts } };
}

/// The edit form as an update: hosts only when they changed, a value only
/// when one was typed. Nothing changed sends nothing.
export function checkEdit(secret: Secret, draft: EditDraft): Checked<UpdateRequest> {
  const parsed = parseHosts(draft.hosts);
  const hostsWrong = hostsProblem(parsed);
  if (hostsWrong !== null) return invalid("hosts", hostsWrong);

  const hosts = sameHosts(parsed, secret.hosts) ? null : parsed;
  const typed = draft.value.trim();
  const value = typed === "" ? null : typed;
  if (hosts === null && value === null) return { kind: "unchanged" };

  return { kind: "send", request: { name: secret.name, hosts, value } };
}

/// The list with `saved` in it, replacing the one by its name, sorted by
/// name. It keeps the Always hosts it still lists, as the server does.
export function withSaved(list: readonly Secret[], saved: Secret): Secret[] {
  const before = list.find(secret => secret.name === saved.name);
  const always = (before?.always ?? []).filter(host => saved.hosts.includes(host));
  return [...list.filter(secret => secret.name !== saved.name), { ...saved, always }].sort((a, b) => a.name.localeCompare(b.name));
}

/// The list with secret `name` no longer always allowed on `host`.
export function withoutAlways(list: readonly Secret[], name: string, host: string): Secret[] {
  return list.map(secret => secret.name === name ? { ...secret, always: secret.always.filter(h => h !== host) } : secret);
}

/// The list without secret `name`.
export function without(list: readonly Secret[], name: string): Secret[] {
  return list.filter(secret => secret.name !== name);
}

/// A refusal as the server worded it, without what the bridge puts before it.
export function refusal(error: unknown): SecretError {
  return { field: "form", message: String(error).replace(/^(bad request|error):\s*/i, "") };
}

function invalid<T>(field: SecretField, message: string): Checked<T> {
  return { kind: "invalid", error: { field, message } };
}

function sameHosts(a: readonly string[], b: readonly string[]) {
  const set = new Set(b);
  return a.length === set.size && a.every(host => set.has(host));
}
