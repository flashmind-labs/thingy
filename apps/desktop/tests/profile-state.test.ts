import test from "node:test";
import assert from "node:assert/strict";
import {
  entriesBySection,
  filterPeople,
  findPersonTarget,
  formatClockInTimezone,
  isPreviewOnlyProfile,
  parseCsvList,
  personAvatarTone,
  personInitials,
  timezoneOptions,
  type DesktopUserProfile,
  type PersonProfile,
  type ProfileEntry,
} from "../src/lists/profile-state.ts";

test("lists automatic option first and filters IANA timezones by query", () => {
  const all = timezoneOptions("", "Europe/Madrid");
  assert.deepEqual(all[0], { kind: "auto", systemTimezone: "Europe/Madrid" });
  assert.equal(all.some(opt => opt.kind === "zone" && opt.timezone === "UTC"), true);

  const tokyo = timezoneOptions("tokyo", "Europe/Madrid");
  assert.equal(tokyo.some(opt => opt.kind === "zone" && opt.timezone === "Asia/Tokyo"), true);
  assert.equal(tokyo[0]?.kind, "zone");
});

test("formats clocks safely even for invalid timezones", () => {
  const valid = formatClockInTimezone("UTC", new Date("2026-10-05T12:30:00Z"));
  assert.match(valid, /12:30/);
  assert.equal(formatClockInTimezone("Not/A_Zone"), "Not/A_Zone");
});

test("groups profile entries by section and ignores unknown sections", () => {
  const entries: ProfileEntry[] = [
    { id: "1", section: "likes", text: "Likes tea", detail: null, source: "user", memory_ids: [], updated_at: "2026-01-01T00:00:00Z" },
    { id: "2", section: "dislikes", text: "Dislikes loud music", detail: null, source: "curated", memory_ids: [], updated_at: "2026-01-01T00:00:00Z" },
    { id: "3", section: "unknown", text: "Ignored", detail: null, source: "memory", memory_ids: [], updated_at: "2026-01-01T00:00:00Z" },
  ];
  const grouped = entriesBySection(entries);
  assert.equal(grouped.likes.length, 1);
  assert.equal(grouped.dislikes.length, 1);
  assert.equal(grouped.about.length, 0);
});

test("filters people across name, relationship, facts, and relations and resolves cross-links", () => {
  const people: PersonProfile[] = [
    {
      id: "p1",
      entity_id: "e1",
      name: "Ana",
      relation: "Wife",
      summary: "Architect in Lisbon",
      aliases: ["Ani"],
      facts: ["Loves ceramics"],
      relations: [
        { predicate: "friends with", target_name: "Sam", target_kind: "person", target_entity_id: "e2", memory_id: null, incoming: false },
        { predicate: "works at", target_name: "Studio North", target_kind: "organization", target_entity_id: null, memory_id: null, incoming: false },
      ],
      memory_ids: [],
      source: "curated",
      updated_at: "2026-01-01T00:00:00Z",
    },
    {
      id: "p2",
      entity_id: "e2",
      name: "Sam",
      relation: "Colleague",
      summary: "Backend engineer",
      aliases: [],
      facts: [],
      relations: [],
      memory_ids: [],
      source: "memory",
      updated_at: "2026-01-01T00:00:00Z",
    },
  ];

  assert.deepEqual(filterPeople(people, "wife").map(p => p.id), ["p1"]);
  assert.deepEqual(filterPeople(people, "studio north").map(p => p.id), ["p1"]);
  assert.deepEqual(filterPeople(people, "ceramics").map(p => p.id), ["p1"]);
  assert.deepEqual(filterPeople(people, "backend").map(p => p.id), ["p2"]);

  const linked = findPersonTarget(people, people[0].relations[0]);
  assert.equal(linked?.id, "p2");
  assert.equal(findPersonTarget(people, people[0].relations[1]), null);
});

test("parses comma-separated aliases cleanly", () => {
  assert.deepEqual(parseCsvList(" Ani, , Anna , "), ["Ani", "Anna"]);
});

test("derives stable initials, avatar tones, and preview-only status", () => {
  assert.equal(personInitials("Ana"), "AN");
  assert.equal(personInitials("Ana Maria Silva"), "AS");
  assert.equal(personInitials("   "), "?");
  assert.equal(personAvatarTone("Ana"), personAvatarTone("Ana"));

  const base: DesktopUserProfile = {
    timezone: "UTC",
    timezone_set: false,
    location: null,
    places: [],
    entries: [
      { id: "memory:1", section: "about", text: "From memory", detail: null, source: "memory", memory_ids: ["1"], updated_at: "2026-01-01T00:00:00Z" },
    ],
    people: [],
    last_curated_at: null,
    curating: false,
    activity: [],
    last_summary: null,
    system_timezone: "Europe/Madrid",
    timezone_manual: false,
  };
  assert.equal(isPreviewOnlyProfile(base), true);
  assert.equal(isPreviewOnlyProfile({
    ...base,
    entries: [{ ...base.entries[0], id: "c1", source: "curated" }],
  }), false);
});
