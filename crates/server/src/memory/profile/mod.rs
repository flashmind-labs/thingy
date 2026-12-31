//! The profile pass: reads each connected mailbox and calendar once, and runs a bounded
//! read-only scan over newly connected apps and MCP servers that `DecisionTool` judges worth
//! reading to learn about the user. Content is never logged.

mod calendar;
mod condense;
pub mod curator;
mod mail;
mod notes;
mod scan;
mod source;
pub mod view;

use crate::{
    account::user::User,
    agent::metering::{as_agent, for_job},
    app::{App, Reach, TurnKind, UserNotice},
    apps::feeds::slack::SLACK,
    memory::starters::{Generator, background_paused},
    protocol::{AgentName, MemoryRead, MemorySource, Notice},
    store::{McpServerRow, MemoryRow, ProfileRead, READ_PREFIX},
};
use anyhow::Result;
use calendar::read_calendar;
use chrono::{DateTime, TimeDelta, Utc};
use condense::condense;
use mail::read_mail;
use notes::{CONCURRENCY, DOSSIER_SYSTEM, extract, pack, parse_day};
use scan::{ScanOutcome, scan_service};
pub use source::{Calendar, Source, Target};
use source::{ServiceSlug, source_label, targets};
use std::{
    collections::{HashMap, HashSet},
    fmt, mem,
    sync::{Arc, LazyLock, Mutex, MutexGuard},
};
use view::rfc3339;

/// How long an unfinished read waits after it last started.
const RETRY_AFTER: TimeDelta = TimeDelta::days(1);

/// People and senders a yearly count note names.
const TOP_COUNT: usize = 15;

/// Targets being read, by user, so a second request leaves them alone.
static RUNNING: LazyLock<Mutex<HashSet<(String, Target)>>> = LazyLock::new(Mutex::default);

/// A target being read; dropping it frees the target.
struct Claim {
    user: String,
    target: Target,
}

impl Claim {
    fn take(user: &User, target: Target) -> Option<Self> {
        let user = user.id().to_owned();
        let inserted = running().insert((user.clone(), target.clone()));
        inserted.then_some(Claim { user, target })
    }

    /// Frees a dedicated mail/calendar target and reports whether no other dedicated source for
    /// the same user is still running.
    fn release_last_dedicated(mut self) -> bool {
        let user = mem::take(&mut self.user);
        let target = mem::replace(&mut self.target, Target::Dedicated(Source::ALL[0]));
        let mut running = running();
        running.remove(&(user.clone(), target));
        let last = !running
            .iter()
            .any(|(id, item)| *id == user && matches!(item, Target::Dedicated(_)));
        drop(running);
        // Already freed above.
        mem::forget(self);
        last
    }
}

impl Drop for Claim {
    fn drop(&mut self) {
        if !self.user.is_empty() {
            let target = mem::replace(&mut self.target, Target::Dedicated(Source::ALL[0]));
            running().remove(&(mem::take(&mut self.user), target));
        }
    }
}

fn running() -> MutexGuard<'static, HashSet<(String, Target)>> {
    crate::lock(&RUNNING)
}

/// Reads, in the background, each unread source or service behind the connected `slugs`.
pub fn spawn(app: &Arc<App>, user: &Arc<User>, slugs: &[String]) {
    if !user.cached_memory_capabilities().native_background_sweeps {
        return;
    }

    for target in targets(slugs) {
        let Some(claim) = Claim::take(user, target.clone()) else {
            continue;
        };
        let reading = read_target(app.clone(), user.clone(), target, claim);
        tokio::spawn(for_job(TurnKind::Background.into(), reading));
    }
}

/// Rereads each source or service behind `slugs` from the start, dropping its notes; returns the
/// targets started.
pub async fn reread(app: &Arc<App>, user: &Arc<User>, slugs: &[String]) -> Result<Vec<Target>> {
    if !user
        .memory_capabilities()
        .await
        .is_ok_and(|cap| cap.native_background_sweeps)
    {
        return Ok(Vec::new());
    }

    let mut started = Vec::new();

    for target in targets(slugs) {
        let Some(claim) = Claim::take(user, target.clone()) else {
            continue;
        };
        user.reset_profile_read(target.key()).await?;
        let reading = read_target(app.clone(), user.clone(), target.clone(), claim);
        tokio::spawn(for_job(TurnKind::Background.into(), reading));
        started.push(target);
    }

    Ok(started)
}

async fn read_target(app: Arc<App>, user: Arc<User>, target: Target, claim: Claim) {
    if !user
        .memory_capabilities()
        .await
        .is_ok_and(|cap| cap.native_background_sweeps)
    {
        return;
    }

    match target {
        Target::Dedicated(source) => read_dedicated(app, user, source, claim).await,
        Target::Service(service) => read_service(app, user, service, claim).await,
    }
}

async fn read_dedicated(app: Arc<App>, user: Arc<User>, source: Source, claim: Claim) {
    let llm = app.background_llm(user.id());
    let generator = app.generator_at(user.id(), &llm);
    let state = match user.profile_read(source.key()).await {
        Ok(state) => state,
        Err(error) => {
            log::warn!("profile: unable to read state: {error:#}; user={user}");
            return;
        }
    };

    // Notes a failed condensing left wait for the next read's condensing.
    if !due(&state, Utc::now()) || background_paused() {
        return;
    }

    // Saved before any call, so a restart partway waits like a failure does.
    if let Err(error) = user.start_profile_read(source.key()).await {
        log::warn!("profile: unable to save state: {error:#}; user={user}");
        return;
    }

    log::info!("profile: reading {source}; user={user}");
    let mut summary = Summary::default();
    let read = match source {
        Source::Mail(mailbox) => {
            let decision = user.decision();
            read_mail(generator, decision.as_deref(), &user, mailbox, &mut summary).await
        }
        Source::Calendar(calendar) => read_calendar(generator, &user, calendar, &mut summary).await,
    };

    if let Err(error) = read {
        // Not finished, so it is tried again a day after it started. What it
        // noted so far is condensed now, or it would wait for a read that may
        // keep stopping.
        log::warn!("profile: read of {source} stopped: {error:#}; user={user} {summary}");

        if claim.release_last_dedicated() {
            let learned = condense_notes(
                generator,
                &user,
                source.key(),
                MemorySource::Email {},
                &Source::ALL_KEYS,
            )
            .await;

            if learned > 0 {
                curator::spawn_after_read(&app, &user);
            }
        }

        return;
    }

    if let Err(error) = user.finish_profile_read(source.key()).await {
        log::warn!("profile: unable to save state: {error:#}; user={user}");
        return;
    }

    log::info!("profile: read {source}; user={user} {summary}");

    if !claim.release_last_dedicated() {
        return;
    }

    let condensing = condense(
        generator,
        &user,
        source.key(),
        MemorySource::Email {},
        &Source::ALL_KEYS,
    );
    match as_agent(AgentName::ProfileCurator, condensing).await {
        Ok(learned) => {
            if learned > 0 {
                curator::spawn_after_read(&app, &user);
            }
            notify_dedicated(&user, source, &summary, learned);
        }
        Err(error) => log::warn!("profile: condensing stopped: {error:#}; user={user}"),
    }
}

async fn read_service(app: Arc<App>, user: Arc<User>, service: ServiceSlug, claim: Claim) {
    let state = match user.profile_read(service.as_ref()).await {
        Ok(state) => state,
        Err(error) => {
            log::warn!("profile: unable to read state: {error:#}; user={user}");
            return;
        }
    };

    if !due(&state, Utc::now()) || background_paused() {
        return;
    }

    let outcome = scan_service(&app, &user, &service).await;
    drop(claim);

    let llm = app.background_llm(user.id());
    let generator = app.generator_at(user.id(), &llm);
    let key = service.as_ref();
    let memory_source = if key == SLACK {
        MemorySource::Slack {}
    } else {
        MemorySource::Learned {}
    };

    match outcome {
        Ok(ScanOutcome::NotReady) => {}
        Ok(ScanOutcome::Skipped) => {
            if let Err(error) = user.finish_profile_read(key).await {
                log::warn!("profile: unable to save state: {error:#}; user={user}");
            }
        }
        Ok(ScanOutcome::Scanned {
            label,
            calls,
            notes,
        }) => {
            if let Err(error) = user.finish_profile_read(key).await {
                log::warn!("profile: unable to save state: {error:#}; user={user}");
                return;
            }

            log::info!("profile: scanned {service}; user={user} calls={calls} notes={notes}");

            let sources = [key];
            let condensing = condense(generator, &user, key, memory_source, &sources);
            match as_agent(AgentName::ProfileCurator, condensing).await {
                Ok(0) => {}
                Ok(learned) => {
                    curator::spawn_after_read(&app, &user);
                    notify_service(&user, &label, learned);
                }
                Err(error) => log::warn!("profile: condensing stopped: {error:#}; user={user}"),
            }
        }
        Err(error) => {
            log::warn!("profile: scan of {service} stopped: {error:#}; user={user}");
            let learned = condense_notes(generator, &user, key, memory_source, &[key]).await;

            if learned > 0 {
                curator::spawn_after_read(&app, &user);
            }
        }
    }
}

/// Whether a read of a source in `state` should start at `now`: never once
/// finished, and at most once per `RETRY_AFTER` while not.
fn due(state: &ProfileRead, now: DateTime<Utc>) -> bool {
    if state.finished {
        return false;
    }

    state
        .attempted_at
        .is_none_or(|attempted| now - attempted >= RETRY_AFTER)
}

/// Condenses uncondensed notes from `note_sources`, logging the outcome and returning how many
/// memories were saved.
async fn condense_notes(
    generator: Generator<'_>,
    user: &User,
    reference_key: &str,
    memory_source: MemorySource,
    note_sources: &[&str],
) -> usize {
    let condensing = condense(generator, user, reference_key, memory_source, note_sources);
    match as_agent(AgentName::ProfileCurator, condensing).await {
        Ok(0) => 0,
        Ok(learned) => {
            log::info!("profile: condensed; user={user} source={reference_key} learned={learned}");
            learned
        }
        Err(error) => {
            log::warn!("profile: condensing stopped: {error:#}; user={user}");
            0
        }
    }
}

/// What one dedicated source gave.
#[derive(Debug, Default)]
struct Summary {
    years: u32,
    items: usize,
    notes: usize,
}

impl fmt::Display for Summary {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(
            f,
            "years={} items={} notes={}",
            self.years, self.items, self.notes
        )
    }
}

fn notify_dedicated(user: &User, source: Source, summary: &Summary, learned: usize) {
    let read = match source {
        Source::Mail(_) if summary.years == 1 => "a year of your mail".to_owned(),
        Source::Mail(_) => format!("{} years of your mail", summary.years),
        Source::Calendar(_) => "your calendar".to_owned(),
    };
    send_notice(user, &read, learned);
}

fn notify_service(user: &User, label: &str, learned: usize) {
    send_notice(user, label, learned);
}

fn send_notice(user: &User, read: &str, learned: usize) {
    let things = if learned == 1 {
        "1 thing".to_owned()
    } else {
        format!("{learned} things")
    };
    let notice = UserNotice {
        user: user.id().to_owned(),
        notice: Notice {
            title: "Thingy got to know you".to_owned(),
            body: format!("Read {read} and learned {things}. See Memories."),
            session_id: String::new(),
            app: None,
            approval: None,
            changed: false,
            group: false,
            waiting: false,
        },
        desktop: None,
        to: Reach::Everyone,
    };
    // Nobody listening means the phone is offline; Memories still shows them.
    let _ = user.notifications.send(notice);
}

fn top(counts: HashMap<String, usize>) -> String {
    let mut counts: Vec<_> = counts.into_iter().collect();
    counts.sort_by(|a, b| b.1.cmp(&a.1).then_with(|| a.0.cmp(&b.0)));
    counts
        .into_iter()
        .take(TOP_COUNT)
        .map(|(name, count)| format!("{name} ({count})"))
        .collect::<Vec<_>>()
        .join(", ")
}

/// The address in `Name <address>`, lowercased.
fn address(from: &str) -> String {
    let from = from.trim();
    let inner = match (from.rfind('<'), from.rfind('>')) {
        (Some(start), Some(end)) if start < end => &from[start + 1..end],
        _ => from,
    };
    inner.trim().to_lowercase()
}

/// Marks a memory a read added or confirmed: `read:<source key>:<finished>`.
fn read_reference_key(key: &str, finished: DateTime<Utc>) -> String {
    format!("{READ_PREFIX}{key}:{}", rfc3339(finished))
}

/// The reads that added or confirmed `rows`, newest first.
pub fn memory_reads(rows: &[MemoryRow], servers: &[McpServerRow]) -> Vec<MemoryRead> {
    let mut reads: Vec<MemoryRead> = Vec::new();

    for row in rows {
        let Some(reference) = row.origin.as_ref().map(|origin| &origin.reference) else {
            continue;
        };
        let Some((key, finished_at)) = reference
            .strip_prefix(READ_PREFIX)
            .and_then(|rest| rest.split_once(':'))
        else {
            continue;
        };
        let Some(source) = source_label(key, servers) else {
            continue;
        };

        match reads.iter_mut().find(|read| &read.id == reference) {
            Some(read) => read.memories.push(row.id.clone()),
            None => reads.push(MemoryRead {
                id: reference.clone(),
                source,
                finished_at: finished_at.to_owned(),
                memories: vec![row.id.clone()],
            }),
        }
    }
    // RFC 3339 in UTC to the second sorts as text.
    reads.sort_by(|a, b| b.finished_at.cmp(&a.finished_at));
    reads
}
