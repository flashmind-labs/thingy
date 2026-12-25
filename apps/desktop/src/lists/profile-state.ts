// Domain types, section metadata, timezone search/formatting, and people filtering for Profile.

export type ProfileSection =
  | "about"
  | "likes"
  | "dislikes"
  | "preferences"
  | "current_location"
  | "places_visited"
  | "work"
  | "routines";

export type ProfileSource = "user" | "curated" | "memory" | "unknown";

export type EntityKind = "person" | "organization" | "project" | "place" | "pet" | "thing";

export interface ProfileEntry {
  id: string;
  section: ProfileSection | "unknown";
  text: string;
  detail: string | null;
  source: ProfileSource;
  memory_ids: string[];
  updated_at: string;
}

export interface PersonRelation {
  predicate: string;
  target_name: string;
  target_kind: EntityKind | string;
  target_entity_id: string | null;
  memory_id: string | null;
  incoming: boolean;
}

export interface PersonProfile {
  id: string;
  entity_id: string | null;
  name: string;
  relation: string;
  summary: string;
  aliases: string[];
  facts: string[];
  relations: PersonRelation[];
  memory_ids: string[];
  source: ProfileSource;
  updated_at: string;
}

export interface LocationSnapshot {
  place: string | null;
  latitude: number;
  longitude: number;
  timezone: string;
  updated_at: string;
}

export interface SavedPlace {
  id: string;
  name: string;
  latitude: number;
  longitude: number;
  radius: number;
  address: string | null;
  created_at: string;
  here: boolean;
  last_here_at: string | null;
  routines: number;
}

export interface ProfileActivityEvent {
  at: string;
  kind: string;
  message: string;
}

export interface DesktopUserProfile {
  timezone: string;
  timezone_set: boolean;
  location: LocationSnapshot | null;
  places: SavedPlace[];
  entries: ProfileEntry[];
  people: PersonProfile[];
  last_curated_at: string | null;
  curating: boolean;
  activity: ProfileActivityEvent[];
  last_summary: string | null;
  system_timezone: string | null;
  timezone_manual: boolean;
  /// Whether this phone shares its location; null on a computer.
  location_sharing: boolean | null;
}

export interface SectionMeta {
  key: ProfileSection;
  title: string;
  placeholder: string;
  detailPlaceholder: string | null;
  layout: "list" | "chips";
}

export const PROFILE_SECTIONS: readonly SectionMeta[] = [
  { key: "about", title: "About", placeholder: "Add something about you (name, languages, home…)", detailPlaceholder: null, layout: "list" },
  { key: "current_location", title: "Where you are", placeholder: "Add where you live or are staying now…", detailPlaceholder: "Dates (optional)", layout: "list" },
  { key: "work", title: "Work", placeholder: "Add your role, team, project, or goal…", detailPlaceholder: null, layout: "list" },
  { key: "likes", title: "Likes", placeholder: "Add something you like or enjoy…", detailPlaceholder: null, layout: "chips" },
  { key: "dislikes", title: "Dislikes", placeholder: "Add something you dislike or avoid…", detailPlaceholder: null, layout: "chips" },
  { key: "preferences", title: "Preferences", placeholder: "Add a preference or how Thingy should act…", detailPlaceholder: null, layout: "list" },
  { key: "places_visited", title: "Places visited", placeholder: "Add a city or trip you've been to…", detailPlaceholder: "When (e.g. Oct 2025)", layout: "chips" },
  { key: "routines", title: "Routines", placeholder: "Add a recurring habit or schedule…", detailPlaceholder: null, layout: "list" },
];

const AVATAR_TONES = ["#729de0", "#4cb9ae", "#9b8bea", "#e5aa54", "#dd86a1", "#8bb66f"] as const;

export function personInitials(name: string): string {
  const parts = name.trim().split(/\s+/).filter(Boolean);
  if (parts.length === 0) return "?";
  if (parts.length === 1) return parts[0].slice(0, 2).toUpperCase();
  return `${parts[0][0] ?? ""}${parts[parts.length - 1][0] ?? ""}`.toUpperCase();
}

export function personAvatarTone(name: string): string {
  let hash = 0;
  for (let i = 0; i < name.length; i += 1) {
    hash = (hash * 31 + name.charCodeAt(i)) >>> 0;
  }
  return AVATAR_TONES[hash % AVATAR_TONES.length];
}

export function isPreviewOnlyProfile(data: DesktopUserProfile): boolean {
  const hasCurated = data.entries.some(e => e.source === "curated")
    || data.people.some(p => p.source === "curated");
  return !hasCurated && data.entries.some(e => e.source === "memory");
}

export const ENTITY_KINDS: readonly { kind: EntityKind; label: string; color: string }[] = [
  { kind: "person", label: "Person", color: "#9b8bea" },
  { kind: "organization", label: "Org", color: "#4cb9ae" },
  { kind: "project", label: "Project", color: "#729de0" },
  { kind: "place", label: "Place", color: "#e5aa54" },
  { kind: "pet", label: "Pet", color: "#dd86a1" },
  { kind: "thing", label: "Thing", color: "#8bb66f" },
];

export function entityKindColor(kind: string): string {
  return ENTITY_KINDS.find(item => item.kind === kind)?.color ?? "#8894a8";
}

export function sourceLabel(source: ProfileSource): string {
  switch (source) {
    case "user": return "Edited by you";
    case "curated": return "Curated";
    case "memory": return "From memory";
    case "unknown": return "";
  }
}

export type TimezoneOption =
  | { kind: "auto"; systemTimezone: string | null }
  | { kind: "zone"; timezone: string };

const FALLBACK_TIMEZONES = [
  "UTC",
  "America/New_York",
  "America/Chicago",
  "America/Denver",
  "America/Los_Angeles",
  "America/Sao_Paulo",
  "Europe/London",
  "Europe/Madrid",
  "Europe/Paris",
  "Europe/Berlin",
  "Europe/Zurich",
  "Asia/Dubai",
  "Asia/Singapore",
  "Asia/Tokyo",
  "Australia/Sydney",
];

let cachedZones: readonly string[] | null = null;

export function supportedTimezones(): readonly string[] {
  if (cachedZones) return cachedZones;
  try {
    const intl = Intl as unknown as { supportedValuesOf?: (key: string) => string[] };
    const zones = intl.supportedValuesOf?.("timeZone");
    if (zones && zones.length > 0) {
      cachedZones = zones.includes("UTC") ? zones : ["UTC", ...zones];
      return cachedZones;
    }
  } catch {
    // Fall back to common zones in environments without supportedValuesOf.
  }
  cachedZones = FALLBACK_TIMEZONES;
  return cachedZones;
}

export function timezoneOptions(query: string, systemTimezone: string | null): TimezoneOption[] {
  const needle = query.trim().toLowerCase();
  const options: TimezoneOption[] = [];

  const autoMatches = !needle
    || "automatic".includes(needle)
    || "system".includes(needle)
    || (systemTimezone !== null && systemTimezone.toLowerCase().includes(needle));
  if (autoMatches) {
    options.push({ kind: "auto", systemTimezone });
  }

  for (const zone of supportedTimezones()) {
    if (!needle || zone.toLowerCase().includes(needle) || zone.replace(/_/g, " ").toLowerCase().includes(needle)) {
      options.push({ kind: "zone", timezone: zone });
    }
    if (options.length >= 80) break;
  }

  return options;
}

export function formatClockInTimezone(timezone: string, now: Date = new Date()): string {
  try {
    return new Intl.DateTimeFormat(undefined, {
      timeZone: timezone,
      weekday: "short",
      day: "numeric",
      month: "short",
      hour: "2-digit",
      minute: "2-digit",
      hour12: false,
      timeZoneName: "short",
    }).format(now);
  } catch {
    return timezone;
  }
}

export function formatZoneOffset(timezone: string, now: Date = new Date()): string {
  try {
    const parts = new Intl.DateTimeFormat("en-US", {
      timeZone: timezone,
      timeZoneName: "shortOffset",
    }).formatToParts(now);
    return parts.find(p => p.type === "timeZoneName")?.value ?? "";
  } catch {
    return "";
  }
}

export function entriesBySection(entries: readonly ProfileEntry[]): Record<ProfileSection, ProfileEntry[]> {
  const grouped: Record<ProfileSection, ProfileEntry[]> = {
    about: [],
    likes: [],
    dislikes: [],
    preferences: [],
    current_location: [],
    places_visited: [],
    work: [],
    routines: [],
  };

  for (const entry of entries) {
    if (entry.section !== "unknown" && Object.hasOwn(grouped, entry.section)) {
      grouped[entry.section].push(entry);
    }
  }

  return grouped;
}

export function filterPeople(people: readonly PersonProfile[], query: string): PersonProfile[] {
  const needle = query.trim().toLowerCase();
  if (!needle) return [...people];

  return people.filter(person => {
    if (person.name.toLowerCase().includes(needle)) return true;
    if (person.relation.toLowerCase().includes(needle)) return true;
    if (person.summary.toLowerCase().includes(needle)) return true;
    if (person.aliases.some(a => a.toLowerCase().includes(needle))) return true;
    if (person.facts.some(f => f.toLowerCase().includes(needle))) return true;
    if (person.relations.some(r =>
      r.predicate.toLowerCase().includes(needle) || r.target_name.toLowerCase().includes(needle),
    )) return true;
    return false;
  });
}

export function findPersonTarget(
  people: readonly PersonProfile[],
  rel: PersonRelation,
): PersonProfile | null {
  if (rel.target_kind !== "person") return null;

  if (rel.target_entity_id) {
    const byEntity = people.find(p => p.entity_id === rel.target_entity_id);
    if (byEntity) return byEntity;
  }

  const targetLower = rel.target_name.toLowerCase();
  return people.find(p =>
    p.name.toLowerCase() === targetLower
    || p.aliases.some(a => a.toLowerCase() === targetLower),
  ) ?? null;
}

export function parseCsvList(raw: string): string[] {
  return raw
    .split(",")
    .map(part => part.trim())
    .filter(part => part.length > 0);
}

export function formatActivityTime(iso: string): string {
  const ms = Date.parse(iso);
  if (!Number.isFinite(ms)) return "";
  try {
    return new Intl.DateTimeFormat(undefined, {
      hour: "2-digit",
      minute: "2-digit",
      second: "2-digit",
      hour12: false,
    }).format(new Date(ms));
  } catch {
    return "";
  }
}

export function buildPersonChatPrompt(person: PersonProfile): string {
  const who = person.relation ? `${person.name} (${person.relation})` : person.name;
  return `About ${who}: `;
}

export function buildProfileChatPrompt(): string {
  return "About my profile and memories: ";
}

export type ProfileTab = "you" | "people";

export interface PersonDraft {
  id: string | null;
  entity_id: string | null;
  name: string;
  relation: string;
  summary: string;
  aliases: string[];
  facts: string[];
  relations: PersonRelation[];
}
