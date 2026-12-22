import test from "node:test";
import assert from "node:assert/strict";
import {
  filterPeople,
  findPersonTarget,
  timezoneOptions,
  type PersonProfile,
} from "../src/lists/profile-state.ts";

test("lists automatic option first and filters IANA timezones by query", () => {
  const all = timezoneOptions("", "Europe/Madrid");
  assert.deepEqual(all[0], { kind: "auto", systemTimezone: "Europe/Madrid" });
  assert.equal(all.some(opt => opt.kind === "zone" && opt.timezone === "UTC"), true);

  const tokyo = timezoneOptions("tokyo", "Europe/Madrid");
  assert.equal(tokyo.some(opt => opt.kind === "zone" && opt.timezone === "Asia/Tokyo"), true);
  assert.equal(tokyo[0]?.kind, "zone");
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
