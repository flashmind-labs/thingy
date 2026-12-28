//! Live assembly of the user's profile and people profiles from curated rows, memories, and graph links.

use crate::{
    memory::memories::current,
    protocol::{
        LocationSnapshot, MemoryLink, PersonProfile, PersonRelation, Place, ProfileActivityEvent,
        ProfileEntry, ProfileSection, ProfileSource, UserProfile,
    },
    store::{Location, MemoryRow, PersonProfileRow, ProfileEntryRow, SavedPlace, Scope},
};
use chrono::{DateTime, NaiveDate, SecondsFormat, Utc};
use std::collections::{HashMap, HashSet};
use uuid::Uuid;

/// Prefix for synthesized uncurated person profiles backed directly by a graph entity.
pub const ENTITY_PREFIX: &str = "entity:";

/// Prefix for synthesized uncurated profile entries backed directly by a memory row.
pub const MEMORY_PREFIX: &str = "memory:";

/// Maps a profile section to the memory category used when the user adds a fact from Profile.
pub fn section_memory_category(section: ProfileSection) -> &'static str {
    match section {
        ProfileSection::About => "identity",
        ProfileSection::Likes | ProfileSection::Dislikes | ProfileSection::Preferences => {
            "preference"
        }
        ProfileSection::CurrentLocation => "place",
        ProfileSection::PlacesVisited => "plan",
        ProfileSection::Work => "work",
        ProfileSection::Routines => "routine",
        ProfileSection::Unknown => "identity",
    }
}

pub fn rfc3339(time: DateTime<Utc>) -> String {
    time.to_rfc3339_opts(SecondsFormat::Secs, true)
}

pub fn location_snapshot(loc: Location) -> LocationSnapshot {
    LocationSnapshot {
        place: loc.place,
        latitude: loc.latitude,
        longitude: loc.longitude,
        timezone: loc.timezone,
        updated_at: rfc3339(loc.updated_at),
    }
}

pub fn place_view(place: SavedPlace) -> Place {
    Place {
        id: place.id.to_string(),
        name: place.name,
        latitude: place.latitude,
        longitude: place.longitude,
        radius: place.radius,
        address: place.address,
        created_at: rfc3339(place.created_at),
        here: place.inside,
        last_here_at: place.last_here_at.map(rfc3339),
        routines: place.routines,
    }
}

pub fn entry_view(row: ProfileEntryRow) -> ProfileEntry {
    ProfileEntry {
        id: row.id.to_string(),
        section: row.section,
        text: row.text,
        detail: row.detail,
        source: row.source,
        memory_ids: row.memory_ids,
        updated_at: rfc3339(row.updated_at),
    }
}

pub fn person_view(row: PersonProfileRow) -> PersonProfile {
    PersonProfile {
        id: row.id.to_string(),
        entity_id: row.entity_id,
        name: row.name,
        relation: row.relation,
        summary: row.summary,
        aliases: row.aliases,
        facts: row.facts,
        relations: row.relations,
        memory_ids: row.memory_ids,
        source: row.source,
        updated_at: rfc3339(row.updated_at),
    }
}

/// Heuristic fallback mapping an uncurated user memory into a profile section.
pub fn classify_memory(row: &MemoryRow, today: NaiveDate) -> Option<ProfileSection> {
    if row.scope != Scope::User || row.kind.is_episode() || looks_operational_noise(&row.content) {
        return None;
    }

    let lower = row.content.to_lowercase();

    if current(&row.valid, today) && matches!(row.category.as_str(), "place" | "plan" | "identity")
    {
        return Some(ProfileSection::CurrentLocation);
    }

    if row.valid.ended(today) {
        return matches!(row.category.as_str(), "place" | "plan")
            .then_some(ProfileSection::PlacesVisited);
    }

    match row.category.as_str() {
        "identity" => Some(ProfileSection::About),
        "preference" => Some(classify_preference(&lower)),
        "place" => Some(if looks_past_place(&lower) {
            ProfileSection::PlacesVisited
        } else {
            ProfileSection::CurrentLocation
        }),
        "plan" => looks_past_place(&lower).then_some(ProfileSection::PlacesVisited),
        "work" => Some(ProfileSection::Work),
        "routine" => Some(ProfileSection::Routines),
        // People facts belong in the People tab, not duplicated into user profile sections.
        "people" => None,
        _ => None,
    }
}

fn looks_operational_noise(content: &str) -> bool {
    if content.chars().count() > 200 {
        return true;
    }

    let lower = content.to_lowercase();
    const NOISE_CUES: &[&str] = &[
        "asked thingy",
        "thingy was corrected",
        "drafted ",
        "did not send",
        "mcp tool",
        "tgcli",
        "authenticate the ",
    ];
    NOISE_CUES.iter().any(|cue| lower.contains(cue))
}

fn classify_preference(lower: &str) -> ProfileSection {
    const DISLIKE_CUES: &[&str] = &[
        "dislike",
        "dislikes",
        "hate",
        "hates",
        "avoid",
        "avoids",
        "allergic",
        "allergy",
        "intolerant",
        "cannot stand",
        "can't stand",
        "doesn't like",
        "does not like",
        "don't like",
        "do not like",
        "never eats",
        "never drinks",
    ];
    const LIKE_CUES: &[&str] = &[
        "likes ",
        "love ",
        "loves ",
        "enjoy",
        "enjoys",
        "favorite",
        "favourite",
        "fan of",
    ];

    if DISLIKE_CUES.iter().any(|cue| lower.contains(cue)) {
        return ProfileSection::Dislikes;
    }

    if LIKE_CUES.iter().any(|cue| lower.contains(cue)) {
        return ProfileSection::Likes;
    }

    ProfileSection::Preferences
}

fn looks_past_place(lower: &str) -> bool {
    const PAST_CUES: &[&str] = &[
        "went to ",
        "visited ",
        "lived in ",
        "used to live",
        "traveled to ",
        "travelled to ",
        "stayed in ",
        "trip to ",
        "been to ",
        "grew up in ",
    ];
    PAST_CUES.iter().any(|cue| lower.contains(cue))
}

fn memory_detail(row: &MemoryRow) -> Option<String> {
    match (row.valid.from, row.valid.until) {
        (Some(from), Some(until)) => Some(format!("{from} to {until}")),
        (Some(from), None) => Some(format!("from {from}")),
        (None, Some(until)) => Some(format!("until {until}")),
        (None, None) => None,
    }
}

/// Combines curated/user profile entries with a clean fallback preview before first curation.
/// Once the background curator has produced curated entries, raw uncurated memories are no
/// longer dumped alongside them.
pub fn build_entries(
    stored: Vec<ProfileEntryRow>,
    memories: &[MemoryRow],
    today: NaiveDate,
) -> Vec<ProfileEntry> {
    const MAX_PREVIEW_PER_SECTION: usize = 8;

    let has_curated = stored
        .iter()
        .any(|row| row.source == ProfileSource::Curated);
    let mut covered: HashSet<String> = HashSet::new();
    let mut entries: Vec<ProfileEntry> = stored
        .into_iter()
        .map(|row| {
            covered.extend(row.memory_ids.iter().cloned());
            entry_view(row)
        })
        .collect();

    if !has_curated {
        let mut preview_counts: HashMap<ProfileSection, usize> = HashMap::new();

        for row in memories {
            if covered.contains(&row.id) {
                continue;
            }

            let Some(section) = classify_memory(row, today) else {
                continue;
            };

            let count = preview_counts.entry(section).or_insert(0);
            if *count >= MAX_PREVIEW_PER_SECTION {
                continue;
            }
            *count += 1;

            entries.push(ProfileEntry {
                id: format!("{MEMORY_PREFIX}{}", row.id),
                section,
                text: row.content.clone(),
                detail: memory_detail(row),
                source: ProfileSource::Memory,
                memory_ids: vec![row.id.clone()],
                updated_at: rfc3339(row.at),
            });
        }
    }

    entries.sort_by(|a, b| {
        source_rank(a.source)
            .cmp(&source_rank(b.source))
            .then_with(|| b.updated_at.cmp(&a.updated_at))
    });
    entries
}

/// Extracted live knowledge about one `person` entity from `memory_observations`.
#[derive(Default)]
struct EntityEvidence {
    name: String,
    aliases: Vec<String>,
    relation_to_user: Option<String>,
    facts: Vec<String>,
    relations: Vec<PersonRelation>,
    memory_ids: Vec<String>,
    latest_at: Option<DateTime<Utc>>,
}

/// Combines curated/user people profiles with live `person` entities and graph relations.
pub fn build_people(
    stored: Vec<PersonProfileRow>,
    memories: &[MemoryRow],
    links: &[MemoryLink],
) -> Vec<PersonProfile> {
    let by_mem: HashMap<&str, &MemoryRow> =
        memories.iter().map(|row| (row.id.as_str(), row)).collect();
    let mut evidence: HashMap<Uuid, EntityEvidence> = HashMap::new();

    for link in links {
        if !link.scope.is_empty() {
            continue;
        }

        let mem = by_mem.get(link.id.as_str()).copied();

        if let Some(subject) = &link.subject
            && subject.kind == "person"
        {
            let entry = evidence.entry(subject.id).or_default();
            record_names(entry, &subject.name, &subject.aliases);
            record_memory(entry, mem, &link.id);

            if let Some(object) = &link.object {
                push_unique_relation(
                    &mut entry.relations,
                    PersonRelation {
                        predicate: link.predicate.clone(),
                        target_name: object.name.clone(),
                        target_kind: object.kind.clone(),
                        target_entity_id: Some(object.id),
                        memory_id: Some(link.id.clone()),
                        incoming: false,
                    },
                );
            }
        }

        if let Some(object) = &link.object
            && object.kind == "person"
        {
            let entry = evidence.entry(object.id).or_default();
            record_names(entry, &object.name, &object.aliases);
            record_memory(entry, mem, &link.id);

            match &link.subject {
                None => {
                    if entry.relation_to_user.is_none() && looks_like_relation(&link.predicate) {
                        entry.relation_to_user = Some(title_relation(&link.predicate));
                    }
                }
                Some(subject) => {
                    push_unique_relation(
                        &mut entry.relations,
                        PersonRelation {
                            predicate: link.predicate.clone(),
                            target_name: subject.name.clone(),
                            target_kind: subject.kind.clone(),
                            target_entity_id: Some(subject.id),
                            memory_id: Some(link.id.clone()),
                            incoming: true,
                        },
                    );
                }
            }
        }
    }

    let has_curated = stored
        .iter()
        .any(|row| row.source == ProfileSource::Curated);
    let mut matched_entities: HashSet<Uuid> = HashSet::new();
    let mut people: Vec<PersonProfile> = Vec::new();

    for row in stored {
        let mut person = person_view(row);
        let entity_id = person.entity_id.or_else(|| {
            evidence.iter().find_map(|(id, ev)| {
                let same_name = ev.name.eq_ignore_ascii_case(&person.name)
                    || ev
                        .aliases
                        .iter()
                        .any(|alias| alias.eq_ignore_ascii_case(&person.name));
                same_name.then_some(*id)
            })
        });

        if let Some(entity_id) = entity_id {
            matched_entities.insert(entity_id);
            person.entity_id = Some(entity_id);

            if let Some(ev) = evidence.get(&entity_id) {
                if person.relation.trim().is_empty()
                    && let Some(rel) = &ev.relation_to_user
                {
                    person.relation = rel.clone();
                }

                for alias in &ev.aliases {
                    if !alias.eq_ignore_ascii_case(&person.name)
                        && !person
                            .aliases
                            .iter()
                            .any(|existing| existing.eq_ignore_ascii_case(alias))
                    {
                        person.aliases.push(alias.clone());
                    }
                }

                for rel in &ev.relations {
                    push_unique_relation(&mut person.relations, rel.clone());
                }

                for mem_id in &ev.memory_ids {
                    if !person.memory_ids.contains(mem_id) {
                        person.memory_ids.push(mem_id.clone());
                    }
                }
            }
        }

        people.push(person);
    }

    for (entity_id, ev) in evidence {
        if matched_entities.contains(&entity_id) || ev.name.is_empty() {
            continue;
        }

        // Once curated people exist, suppress single-mention noise entities that the curator skipped.
        if has_curated && ev.relation_to_user.is_none() && ev.memory_ids.len() < 2 {
            continue;
        }

        let updated_at = ev.latest_at.map_or_else(|| rfc3339(Utc::now()), rfc3339);
        people.push(PersonProfile {
            id: format!("{ENTITY_PREFIX}{entity_id}"),
            entity_id: Some(entity_id),
            name: ev.name,
            relation: ev.relation_to_user.unwrap_or_default(),
            summary: String::new(),
            aliases: ev.aliases,
            facts: ev.facts,
            relations: ev.relations,
            memory_ids: ev.memory_ids,
            source: ProfileSource::Memory,
            updated_at,
        });
    }

    people.sort_by(|a, b| {
        source_rank(a.source)
            .cmp(&source_rank(b.source))
            .then_with(|| a.relation.is_empty().cmp(&b.relation.is_empty()))
            .then_with(|| {
                (b.facts.len() + b.relations.len()).cmp(&(a.facts.len() + a.relations.len()))
            })
            .then_with(|| a.name.to_lowercase().cmp(&b.name.to_lowercase()))
    });
    people
}

fn record_names(entry: &mut EntityEvidence, name: &str, aliases: &[String]) {
    if entry.name.is_empty() {
        entry.name = name.to_owned();
    } else if !entry.name.eq_ignore_ascii_case(name)
        && !entry
            .aliases
            .iter()
            .any(|existing| existing.eq_ignore_ascii_case(name))
    {
        entry.aliases.push(name.to_owned());
    }

    for alias in aliases {
        if !entry.name.eq_ignore_ascii_case(alias)
            && !entry
                .aliases
                .iter()
                .any(|existing| existing.eq_ignore_ascii_case(alias))
        {
            entry.aliases.push(alias.clone());
        }
    }
}

fn record_memory(entry: &mut EntityEvidence, mem: Option<&MemoryRow>, id: &str) {
    if !entry.memory_ids.iter().any(|existing| existing == id) {
        entry.memory_ids.push(id.to_owned());
    }

    let Some(mem) = mem else {
        return;
    };

    if entry.latest_at.is_none_or(|latest| mem.at > latest) {
        entry.latest_at = Some(mem.at);
    }

    if !entry
        .facts
        .iter()
        .any(|existing| existing.eq_ignore_ascii_case(&mem.content))
    {
        entry.facts.push(mem.content.clone());
    }
}

fn push_unique_relation(relations: &mut Vec<PersonRelation>, candidate: PersonRelation) {
    let duplicate = relations.iter().any(|existing| {
        existing.incoming == candidate.incoming
            && existing
                .predicate
                .eq_ignore_ascii_case(&candidate.predicate)
            && existing
                .target_name
                .eq_ignore_ascii_case(&candidate.target_name)
    });

    if !duplicate {
        relations.push(candidate);
    }
}

fn looks_like_relation(predicate: &str) -> bool {
    let trimmed = predicate.trim();
    !trimmed.is_empty() && trimmed.chars().count() <= 40
}

fn title_relation(predicate: &str) -> String {
    let trimmed = predicate.trim();
    let mut chars = trimmed.chars();

    match chars.next() {
        Some(first) => first.to_uppercase().collect::<String>() + chars.as_str(),
        None => String::new(),
    }
}

fn source_rank(source: ProfileSource) -> u8 {
    match source {
        ProfileSource::User => 0,
        ProfileSource::Curated => 1,
        ProfileSource::Memory => 2,
        ProfileSource::Unknown => 3,
    }
}

/// Builds the full `UserProfile` payload sent to desktop and mobile clients.
#[allow(clippy::too_many_arguments)]
pub fn assemble(
    saved_timezone: Option<String>,
    location: Option<Location>,
    places: Vec<SavedPlace>,
    stored_entries: Vec<ProfileEntryRow>,
    stored_people: Vec<PersonProfileRow>,
    memories: &[MemoryRow],
    links: &[MemoryLink],
    today: NaiveDate,
    last_curated_at: Option<DateTime<Utc>>,
    curating: bool,
    activity: Vec<ProfileActivityEvent>,
    last_summary: Option<String>,
) -> UserProfile {
    let timezone_set = saved_timezone.is_some();
    let timezone = saved_timezone.unwrap_or_else(|| "UTC".to_owned());

    UserProfile {
        timezone,
        timezone_set,
        location: location.map(location_snapshot),
        places: places.into_iter().map(place_view).collect(),
        entries: build_entries(stored_entries, memories, today),
        people: build_people(stored_people, memories, links),
        last_curated_at: last_curated_at.map(rfc3339),
        curating,
        activity,
        last_summary,
    }
}
