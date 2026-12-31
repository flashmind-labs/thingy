//! User profile and people profiles.

use super::{Reply, found, memories::memory_err};
use crate::{api::router::Cx, memory::profile::curator, protocol::*};

const MAX_TEXT: usize = 400;
const MAX_DETAIL: usize = 120;
const MAX_NAME: usize = 120;
const MAX_ALIAS: usize = 80;
const MAX_ALIASES: usize = 10;
const MAX_FACT: usize = 240;
const MAX_FACTS: usize = 30;
const MAX_RELATIONS: usize = 30;

pub(super) async fn get_user_profile(cx: Cx, _: GetUserProfile) -> Reply<UserProfile> {
    cx.user.user_profile().await.map_err(memory_err)
}

pub(super) async fn upsert_profile_entry(cx: Cx, req: UpsertProfileEntry) -> Reply<ProfileEntry> {
    if req.section == ProfileSection::Unknown {
        return Err(ApiError::bad_request("unknown profile section"));
    }

    let text = req.text.trim();
    if text.is_empty() || text.chars().count() > MAX_TEXT {
        return Err(ApiError::bad_request(format!(
            "profile entry must be 1 to {MAX_TEXT} characters"
        )));
    }

    let detail = req
        .detail
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty());
    if let Some(d) = detail
        && d.chars().count() > MAX_DETAIL
    {
        return Err(ApiError::bad_request(format!(
            "detail must be at most {MAX_DETAIL} characters"
        )));
    }

    cx.user
        .save_user_profile_entry(req.id.as_deref(), req.section, text, detail)
        .await
        .map_err(memory_err)
}

pub(super) async fn delete_profile_entry(
    cx: Cx,
    DeleteProfileEntry { id }: DeleteProfileEntry,
) -> Reply<()> {
    found(
        cx.user
            .remove_user_profile_entry(&id)
            .await
            .map_err(memory_err)?,
    )
}

pub(super) async fn upsert_person_profile(
    cx: Cx,
    req: UpsertPersonProfile,
) -> Reply<PersonProfile> {
    let name = req.name.trim();
    if name.is_empty() || name.chars().count() > MAX_NAME {
        return Err(ApiError::bad_request(format!(
            "name must be 1 to {MAX_NAME} characters"
        )));
    }

    let relation = req.relation.trim();
    if relation.chars().count() > MAX_DETAIL {
        return Err(ApiError::bad_request(format!(
            "relation must be at most {MAX_DETAIL} characters"
        )));
    }

    let summary = req.summary.trim();
    if summary.chars().count() > MAX_TEXT {
        return Err(ApiError::bad_request(format!(
            "summary must be at most {MAX_TEXT} characters"
        )));
    }

    if req.aliases.len() > MAX_ALIASES {
        return Err(ApiError::bad_request(format!(
            "at most {MAX_ALIASES} aliases"
        )));
    }
    let aliases: Vec<String> = req
        .aliases
        .into_iter()
        .map(|a| a.trim().to_owned())
        .filter(|a| !a.is_empty())
        .collect();
    if aliases.iter().any(|a| a.chars().count() > MAX_ALIAS) {
        return Err(ApiError::bad_request(format!(
            "each alias must be at most {MAX_ALIAS} characters"
        )));
    }

    if req.facts.len() > MAX_FACTS {
        return Err(ApiError::bad_request(format!("at most {MAX_FACTS} facts")));
    }
    let facts: Vec<String> = req
        .facts
        .into_iter()
        .map(|f| f.trim().to_owned())
        .filter(|f| !f.is_empty())
        .collect();
    if facts.iter().any(|f| f.chars().count() > MAX_FACT) {
        return Err(ApiError::bad_request(format!(
            "each fact must be at most {MAX_FACT} characters"
        )));
    }

    if req.relations.len() > MAX_RELATIONS {
        return Err(ApiError::bad_request(format!(
            "at most {MAX_RELATIONS} relations"
        )));
    }
    let mut relations = Vec::with_capacity(req.relations.len());

    for rel in req.relations {
        let predicate = rel.predicate.trim();
        let target_name = rel.target_name.trim();
        if predicate.is_empty() || predicate.chars().count() > MAX_DETAIL {
            return Err(ApiError::bad_request("invalid relation predicate"));
        }
        if target_name.is_empty() || target_name.chars().count() > MAX_NAME {
            return Err(ApiError::bad_request("invalid relation target name"));
        }
        if !matches!(
            rel.target_kind.as_str(),
            "person" | "organization" | "project" | "place" | "pet" | "thing"
        ) {
            return Err(ApiError::bad_request("invalid relation target kind"));
        }
        relations.push(PersonRelation {
            predicate: predicate.to_owned(),
            target_name: target_name.to_owned(),
            target_kind: rel.target_kind,
            target_entity_id: rel.target_entity_id,
            memory_id: rel.memory_id,
            incoming: rel.incoming,
        });
    }

    cx.user
        .save_user_person_profile(
            req.id.as_deref(),
            req.entity_id,
            name,
            relation,
            summary,
            &aliases,
            &facts,
            &relations,
        )
        .await
        .map_err(memory_err)
}

pub(super) async fn delete_person_profile(
    cx: Cx,
    DeletePersonProfile { id }: DeletePersonProfile,
) -> Reply<()> {
    found(
        cx.user
            .remove_user_person_profile(&id)
            .await
            .map_err(memory_err)?,
    )
}

pub(super) async fn curate_user_profile(cx: Cx, _: CurateUserProfile) -> Reply<UserProfile> {
    let caps = cx.user.memory_capabilities().await.map_err(memory_err)?;
    if !caps.native_background_sweeps {
        return Err(ApiError::bad_request(
            "profile curation requires the native memory backend",
        ));
    }

    curator::spawn_curate(&cx.app, &cx.user);
    cx.user.user_profile().await.map_err(memory_err)
}
