//! What a listener must meet before it is saved, for the agent's tools and for Settings.

use super::{Rules, Source, source::SourceError};
use crate::{
    account::user::User,
    routines::events::Topic,
    store::ListenerRow,
    vault::{HostPattern, SecretName},
};
use flashmind::cron::CronJob;
use uuid::Uuid;

pub(super) const MAX_NAME: usize = 120;
pub(super) const MAX_FIELDS: usize = 20;
/// How often a listener may start its routine in an hour, unless the user says otherwise.
pub(crate) const WAKES_PER_HOUR: i32 = 6;
pub(super) const MAX_WAKES: i32 = 60;

/// Why a listener is refused, worded for the user and the agent alike.
#[derive(Debug, thiserror::Error)]
pub(crate) enum Refusal {
    #[error("The name must be 1 to {MAX_NAME} characters.")]
    Name,
    #[error(transparent)]
    Source(#[from] SourceError),
    #[error("A Tractive source has no preview: pick its signals instead.")]
    TractivePreview,
    #[error("A Tractive source takes signals, not rules.")]
    TractiveRules,
    #[error("A rule takes at most {MAX_FIELDS} fields.")]
    TooManyFields,
    #[error("Name at least one field to watch for a change.")]
    NoChangeField,
    #[error("\"Contains\" compares text, and \"at least\" and \"at most\" compare numbers.")]
    Condition,
    #[error("There is no secret named {name}. Add it in Settings > Secrets, allowed for {hosts}.")]
    NoSecret { name: SecretName, hosts: String },
    #[error("The secret {name} is not allowed for {hosts}. Allow it there in Settings > Secrets.")]
    SecretHost { name: SecretName, hosts: String },
    #[error("A listener may start its routine 1 to {MAX_WAKES} times an hour.")]
    Wakes,
    #[error("The routine is not an event routine that is on with the topic listeners.")]
    Routine,
    #[error("Unable to read what is saved: {0}")]
    Read(#[from] anyhow::Error),
}

/// The name without the spaces around it.
pub(crate) fn name(name: &str) -> Result<&str, Refusal> {
    let name = name.trim();

    match !name.is_empty() && name.chars().count() <= MAX_NAME {
        true => Ok(name),
        false => Err(Refusal::Name),
    }
}

/// How often it may start its routine in an hour.
pub(crate) fn wakes(per_hour: impl TryInto<i32>) -> Result<i32, Refusal> {
    per_hour
        .try_into()
        .ok()
        .filter(|wakes| (1..=MAX_WAKES).contains(wakes))
        .ok_or(Refusal::Wakes)
}

/// Checks a source and its rules on their own, without what the user saved.
pub(crate) fn settings(source: &Source, rules: &Rules) -> Result<(), Refusal> {
    source.check()?;

    if matches!(source, Source::Tractive(_)) && *rules != Rules::default() {
        return Err(Refusal::TractiveRules);
    }

    let on_change = rules
        .on_change
        .as_ref()
        .map_or(0, |change| change.fields.len());
    let most = rules.filter.len().max(rules.include.len()).max(on_change);

    if most > MAX_FIELDS {
        return Err(Refusal::TooManyFields);
    }

    if rules.on_change.is_some() && on_change == 0 {
        return Err(Refusal::NoChangeField);
    }

    if !rules.filter.iter().all(|condition| condition.makes_sense()) {
        return Err(Refusal::Condition);
    }

    Ok(())
}

/// Checks a source to look at. What a tracker sends says where it is, so it has none.
pub(crate) async fn preview(user: &User, source: &Source) -> Result<(), Refusal> {
    if matches!(source, Source::Tractive(_)) {
        return Err(Refusal::TractivePreview);
    }

    settings(source, &Rules::default())?;
    secrets(user, source).await
}

/// Checks that each secret of `source` is saved and allowed for every host that gets it.
pub(crate) async fn secrets(user: &User, source: &Source) -> Result<(), Refusal> {
    let saved = user.saved_secrets().await?;
    let hosts = source.hosts();

    for name in source.secrets() {
        let Some(secret) = saved.iter().find(|secret| secret.name == name.as_ref()) else {
            return Err(Refusal::NoSecret {
                name: name.clone(),
                hosts: hosts.join(" and "),
            });
        };
        let patterns: Vec<HostPattern> = secret
            .hosts
            .iter()
            .filter_map(|host| host.parse().ok())
            .collect();
        let missing: Vec<&str> = hosts
            .iter()
            .copied()
            .filter(|host| !patterns.iter().any(|pattern| pattern.matches(host)))
            .collect();

        if !missing.is_empty() {
            return Err(Refusal::SecretHost {
                name: name.clone(),
                hosts: missing.join(" and "),
            });
        }
    }

    Ok(())
}

/// Checks a new source or new rules for the listener `old`, and its secrets when it gets a source
/// or is turned on.
pub(crate) async fn change(
    user: &User,
    old: &ListenerRow,
    source: Option<&Source>,
    rules: Option<&Rules>,
    enabled: Option<bool>,
) -> Result<(), Refusal> {
    let next = source.unwrap_or(&old.source);

    if source.is_some() || rules.is_some() {
        settings(next, rules.unwrap_or(&old.rules))?;
    }

    if source.is_some() || enabled == Some(true) {
        secrets(user, next).await?;
    }

    Ok(())
}

/// The user's event routine `id` for what listeners hear.
pub(crate) async fn routine(user: &User, id: Uuid) -> Result<CronJob, Refusal> {
    user.event_routines()
        .await?
        .into_iter()
        .find(|routine| routine.job.id == id && routine.topic == Topic::Listeners)
        .map(|routine| routine.job)
        .ok_or(Refusal::Routine)
}
