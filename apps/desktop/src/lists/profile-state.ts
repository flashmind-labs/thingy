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

export interface DesktopUserProfile {
  timezone: string;
  timezone_set: boolean;
  location: LocationSnapshot | null;
  places: SavedPlace[];
  entries: ProfileEntry[];
  people: PersonProfile[];
  last_curated_at: string | null;
  curating: boolean;
  system_timezone: string | null;
  timezone_manual: boolean;
}

export interface SectionMeta {
  key: ProfileSection;
  title: string;
  placeholder: string;
  detailPlaceholder: string | null;
}

export const PROFILE_SECTIONS: readonly SectionMeta[] = [
  { key: "about", title: "About", placeholder: "Add something about you (name, languages, home…)", detailPlaceholder: null },
  { key: "likes", title: "Likes", placeholder: "Add something you like or enjoy…", detailPlaceholder: null },
  { key: "dislikes", title: "Dislikes", placeholder: "Add something you dislike or avoid…", detailPlaceholder: null },
  { key: "preferences", title: "Preferences", placeholder: "Add a preference or how Thingy should act…", detailPlaceholder: null },
  { key: "current_location", title: "Where you are", placeholder: "Add where you live or are staying now…", detailPlaceholder: "Dates (optional)" },
  { key: "places_visited", title: "Where you've been", placeholder: "Add a city or trip you've been to…", detailPlaceholder: "When (e.g. Oct 2025)" },
  { key: "work", title: "Work", placeholder: "Add your role, team, project, or goal…", detailPlaceholder: null },
  { key: "routines", title: "Routines", placeholder: "Add a recurring habit or schedule…", detailPlaceholder: null },
];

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
