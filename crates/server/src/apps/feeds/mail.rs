//! Learns about users from their email: Jev scores each new email, and likely ones go to the memory learner.
//! Seen emails are recorded so a stopped run resumes; email content is never logged.

use crate::{
    account::user::User,
    agent::decision::{Criteria, DecisionTool},
    app::App,
    memory::memories::{Reading, ReadingKind, clip},
    store::{AttentionItem, Feed, MemoryRef, MemoryRefKind},
};
use anyhow::{Context, Result, bail};
use chrono::{DateTime, Duration as Days, Utc};
use futures::{FutureExt, Stream, StreamExt, TryStreamExt, future, stream};
use serde_json::{Value, json};
use std::{
    fmt::{self, Write},
    iter::once,
    slice,
    sync::atomic::{AtomicUsize, Ordering},
    time::Duration,
};
use tokio::time::{MissedTickBehavior, interval};

/// How far back the first run reads.
const BACKFILL_DAYS: i64 = 30;
/// Each run starts this long before the last finished one; seen ids skip the overlap.
const OVERLAP_DAYS: i64 = 1;
/// Jev calls, and Fastmail body reads, in flight at once.
const CONCURRENCY: usize = 32;
/// Emails one mailbox run scores per `SCORE_WINDOW`, so a full mailbox spreads out.
const SCORES_PER_WINDOW: u32 = 5000;
const SCORE_WINDOW: Duration = Duration::from_secs(5 * 60);
const PAGE_SIZE: usize = 50;
/// Stops a provider that keeps handing out next pages.
const MAX_PAGES: usize = 10_000;
/// What Jev sees of each email: headers and the start of the body.
const JEV_EMAIL_CHARS: usize = 2500;
/// What the learner reads of an email Jev passed.
const LEARN_EMAIL_CHARS: usize = 4000;
/// Gmail's tabs for mail nobody wrote to the user in person.
pub(crate) const BULK_LABELS: [&str; 3] =
    ["CATEGORY_PROMOTIONS", "CATEGORY_SOCIAL", "CATEGORY_FORUMS"];
/// Above this Jev score the learner reads the email.
const MEMORY_THRESHOLD: f64 = 0.3;
const EMAIL_QUESTION: &str = "Does this email show something about the user's own life that a personal assistant should know to help them?";
/// Above this Jev score an email goes to the digest.
const ATTENTION_THRESHOLD: f64 = 0.7;
/// Only mail this recent is judged for the digest, so a backfill flags nothing old.
const ATTENTION_DAYS: i64 = 1;
/// What the digest shows of a flagged email.
const DIGEST_EMAIL_CHARS: usize = 1500;
const ATTENTION_QUESTION: &str = "Does this email need the user's own attention soon: a reply, a decision or an action from them?";
const ATTENTION_CRITERIA: Criteria = Criteria {
    yes: "A real person or organisation asking the user to reply, decide, pay, sign, confirm or \
show up; a deadline, or a time-sensitive problem with their accounts, money, travel or health",
    no: "Newsletters, marketing, social and automated notifications, receipts and confirmations \
that need nothing, FYIs, and anything the user only needs to know",
};
const EMAIL_CRITERIA: Criteria = Criteria {
    yes: "Written to or by the user personally, or a record of their own: homes and property, money, \
investments and banks they actually use, purchases, bookings and trips (past or ahead), health, insurance, visas \
and documents, work and projects, people in their life, pets, hobbies, beliefs and views",
    no: "Newsletters, marketing, promotions, generic notices sent to all customers, security codes, \
verification links, and news about the world",
};

/// A mailbox the user can connect.
#[derive(
    Debug, Clone, Copy, PartialEq, Eq, Hash, strum::AsRefStr, strum::IntoStaticStr, strum::Display,
)]
#[strum(serialize_all = "lowercase")]
pub enum Mailbox {
    Gmail,
    Fastmail,
    Outlook,
}

impl Mailbox {
    /// How the user knows the mailbox.
    pub fn name(self) -> &'static str {
        match self {
            Mailbox::Gmail => "Gmail",
            Mailbox::Fastmail => "Fastmail",
            Mailbox::Outlook => "Outlook",
        }
    }
}

/// One email, as the learner and Jev read it.
#[derive(Debug, Clone)]
pub struct Email {
    pub id: String,
    pub received: DateTime<Utc>,
    pub from: String,
    pub to: String,
    pub subject: String,
    /// Set for mail the user sent.
    pub sent: bool,
    /// Promotions, social or forum mail, as the mailbox files it.
    pub bulk: bool,
    /// The conversation it belongs to, when the mailbox says.
    pub thread: Option<String>,
    /// Plain text; only a preview until `fill_body` reads the rest.
    pub body: String,
}

impl Email {
    /// Headers and the body clipped to `chars`.
    pub fn render(&self, chars: usize) -> String {
        let mut text = String::new();
        let _ = writeln!(
            text,
            "Date: {}",
            self.received.format("%A %Y-%m-%d %H:%M UTC")
        );

        if self.sent {
            let _ = writeln!(text, "Sent by the user");
        }

        let _ = writeln!(text, "From: {}", self.from);
        let _ = writeln!(text, "To: {}", self.to);
        let _ = writeln!(text, "Subject: {}", self.subject);
        let _ = write!(text, "\n{}", clip(self.body.trim(), chars));
        text
    }

    /// The email as the memory learner reads it.
    fn reading(&self, provider: &str) -> Reading {
        let label = self.subject.trim();
        Reading {
            kind: ReadingKind::Email,
            id: self.id.clone(),
            query: format!("{}\n{}", self.subject, clip(&self.body, 300)),
            text: format!("Email:\n{}", self.render(LEARN_EMAIL_CHARS)),
            refs: vec![MemoryRef {
                kind: MemoryRefKind::Email,
                id: self.id.clone(),
                source: Some(provider.to_owned()),
                label: (!label.is_empty()).then(|| clip(label, 120)),
            }],
        }
    }
}

/// One page of a mailbox listing.
struct Page {
    emails: Vec<Email>,
    next: Option<String>,
}

/// Which emails a listing returns.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Listing<'a> {
    All,
    Unread,
    Evidence(&'a str),
}

impl Listing<'_> {
    fn limit(self) -> usize {
        match self {
            Self::Evidence(_) => 5,
            Self::All | Self::Unread => PAGE_SIZE,
        }
    }

    /// The Gmail-style search term Fastmail takes for it.
    fn query_term(self) -> String {
        match self {
            Self::All => String::new(),
            Self::Unread => "is:unread ".to_owned(),
            Self::Evidence(term) => format!("\"{term}\" "),
        }
    }
}

/// The stretch of time a listing covers.
#[derive(Debug, Clone, Copy)]
pub(crate) struct Window {
    pub after: DateTime<Utc>,
    pub before: Option<DateTime<Utc>>,
}

/// Where a user's mail is read from.
pub(crate) enum Source<'a> {
    Fastmail(&'a User),
}

impl<'a> Source<'a> {
    pub(crate) async fn new(user: &'a User, mailbox: Mailbox) -> Result<Self> {
        match mailbox {
            Mailbox::Fastmail => Ok(Source::Fastmail(user)),
            Mailbox::Gmail | Mailbox::Outlook => {
                bail!(
                    "{} sync is unavailable without an MCP server",
                    mailbox.name()
                )
            }
        }
    }

    async fn page(
        &self,
        window: Window,
        listing: Listing<'_>,
        cursor: Option<&str>,
    ) -> Result<Page> {
        let Window { after, before } = window;
        match self {
            Source::Fastmail(user) => {
                // Fastmail only takes days; the overlap and seen ids cover the rest.
                let mut query =
                    format!("{}after:{}", listing.query_term(), after.format("%Y-%m-%d"));
                if let Some(before) = before {
                    let _ = write!(query, " before:{}", before.format("%Y-%m-%d"));
                }

                let mut arguments = json!({"query": query, "limit": listing.limit()});

                if let Some(cursor) = cursor {
                    arguments["cursor"] = json!(cursor);
                }

                let value = user.call_fastmail(None, "search_email", arguments).await?;
                parse_fastmail(&value)
            }
        }
    }

    /// One page, without changing read flags or the daily sync cursor.
    pub(crate) async fn evidence(&self, term: &str) -> Result<Vec<String>> {
        let window = Window {
            after: Utc::now() - Days::days(365),
            before: None,
        };
        let page = self.page(window, Listing::Evidence(term), None).await?;
        Ok(page
            .emails
            .into_iter()
            .filter(|email| !email.bulk && email.received >= window.after)
            .take(5)
            .map(|email| clip(&email.render(400), 700))
            .collect())
    }

    /// Replaces a Fastmail preview with the whole body, keeping the preview on failure.
    pub(crate) async fn fill_body(&self, email: &mut Email) {
        let Source::Fastmail(user) = self;
        let arguments = json!({"id": email.id});

        match user.call_fastmail(None, "read_email", arguments).await {
            Ok(value) => {
                if let Some(body) = value["bodyText"].as_str() {
                    email.body = body.to_owned();
                }
            }
            Err(error) => log::debug!("mail: unable to read a Fastmail body: {error:#}"),
        }
    }

    /// Pages of emails received after `after`, each fetched once the previous is taken.
    fn pages<'b>(
        &'b self,
        window: Window,
        listing: Listing<'b>,
    ) -> impl Stream<Item = Result<Vec<Email>>> + 'b {
        // `None` once the last page is out; `Some(None)` before the first.
        let start: (Option<Option<String>>, usize) = (Some(None), 1);
        stream::try_unfold(start, move |(cursor, number)| async move {
            let Some(cursor) = cursor else {
                return Ok(None);
            };

            if number > MAX_PAGES {
                log::warn!("mail: stopped listing after {MAX_PAGES} pages");
                return Ok(None);
            }

            let page = self
                .page(window, listing, cursor.as_deref())
                .await
                .with_context(|| format!("page {number}"))?;
            log::debug!(
                "mail: listed page {number} with {} emails",
                page.emails.len()
            );
            let next = page.next.filter(|next| !next.is_empty()).map(Some);
            Ok(Some((page.emails, (next, number + 1))))
        })
    }

    /// Every email received after `after`.
    async fn list(&self, after: DateTime<Utc>, listing: Listing<'_>) -> Result<Vec<Email>> {
        let window = Window {
            after,
            before: None,
        };
        self.pages(window, listing).try_concat().await
    }

    /// Pages of every email in `window`.
    pub(crate) fn history(&self, window: Window) -> impl Stream<Item = Result<Vec<Email>>> + '_ {
        self.pages(window, Listing::All)
    }
}

/// How a mailbox run went.
#[derive(Debug, Default)]
pub(crate) struct Outcome {
    listed: usize,
    scored: usize,
    failed: usize,
    passed: usize,
    learned: usize,
    flagged: usize,
}

impl fmt::Display for Outcome {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let Outcome {
            listed,
            scored,
            failed,
            passed,
            learned,
            flagged,
        } = self;
        write!(
            f,
            "listed={listed} scored={scored} failed={failed} passed={passed} learned={learned} flagged={flagged}"
        )
    }
}

pub(crate) async fn sync(
    app: &App,
    decision: &DecisionTool,
    user: &User,
    mailbox: Mailbox,
) -> Result<Outcome> {
    let source = Source::new(user, mailbox).await?;
    let feed = Feed::Mail(mailbox);
    let after = match user.feed_synced_at(feed).await? {
        Some(synced) => synced - Days::days(OVERLAP_DAYS),
        None => Utc::now() - Days::days(BACKFILL_DAYS),
    };
    user.prune_feed_seen(feed, after - Days::days(OVERLAP_DAYS))
        .await?;
    let mut seen = user.feed_seen(feed).await?;
    let digest = user.digest_enabled().await?;
    log::info!(
        "mail: reading {} after {after}; user={user}",
        mailbox.as_ref()
    );

    // Each page is scored as soon as it is listed, several emails at once,
    // each waiting for a tick. `seen` also drops an email a page repeats.
    let listed = AtomicUsize::new(0);
    let mut every = interval(SCORE_WINDOW / SCORES_PER_WINDOW);
    every.set_missed_tick_behavior(MissedTickBehavior::Delay);
    let ticks = stream::unfold(every, |mut every| async move {
        every.tick().await;
        Some(((), every))
    });
    let today = Utc::now().format("%A %Y-%m-%d").to_string();
    let mut scored = source
        .pages(
            Window {
                after,
                before: None,
            },
            Listing::All,
        )
        .map_ok(|emails| stream::iter(emails).map(anyhow::Ok))
        .try_flatten()
        .inspect_ok(|_| {
            listed.fetch_add(1, Ordering::Relaxed);
        })
        .try_filter(move |email| future::ready(seen.insert(email.id.clone())))
        .zip(ticks)
        .map(|(email, ())| email)
        .map_ok(|email| score(decision, &source, &today, email, digest).map(Ok))
        .try_buffer_unordered(CONCURRENCY)
        .boxed();
    let mut outcome = Outcome::default();
    let generator = app.generator(user.id());

    while let Some((email, scores)) = scored.try_next().await? {
        // Left unseen, so the next run tries it again.
        let probability = match scores.memory {
            Ok(probability) => probability,
            Err(error) => {
                outcome.failed += 1;
                log::debug!("mail: not scored: {error:#}; user={user} id={}", email.id);
                continue;
            }
        };
        log::debug!(
            "mail: scored {probability:.2} attention={:?}; user={user} id={}",
            scores.attention,
            email.id
        );
        outcome.scored += 1;
        if worth_learning(probability) {
            outcome.passed += 1;
            outcome.learned += user
                .learn_reading(generator, &email.reading(mailbox.as_ref()))
                .await
                .len();
        }
        if scores.attention.is_some_and(|p| p >= ATTENTION_THRESHOLD) {
            outcome.flagged += 1;
            user.flag_attention(&AttentionItem {
                mailbox,
                message_id: email.id.clone(),
                received: email.received,
                text: email.render(DIGEST_EMAIL_CHARS),
            })
            .await?;
        }

        user.mark_feed_seen(feed, &email.id, email.received).await?;
    }

    drop(scored);
    outcome.listed = listed.into_inner();

    if outcome.failed > 0 {
        bail!("Jev could not score {} emails; {outcome}", outcome.failed);
    }

    Ok(outcome)
}

/// What Jev made of one email.
struct Scores {
    /// How likely it teaches a lasting fact.
    memory: Result<f64>,
    /// How likely it needs the user's attention, when that was asked.
    attention: Option<f64>,
}

/// How likely Jev finds `email` worth the learner's time; the bar is low on purpose.
pub(crate) async fn worth_reading(
    decision: &DecisionTool,
    today: &str,
    email: &Email,
) -> Result<f64> {
    memory_probability(decision, &jev_state(today, email)).await
}

async fn memory_probability(decision: &DecisionTool, state: &str) -> Result<f64> {
    decision
        .probability_with(state, EMAIL_QUESTION, &EMAIL_CRITERIA)
        .await
}

/// What Jev reads about `email`.
fn jev_state(today: &str, email: &Email) -> String {
    format!("Today: {today}\n{}", email.render(JEV_EMAIL_CHARS))
}

/// Passes `worth_reading`.
pub(crate) fn worth_learning(probability: f64) -> bool {
    probability >= MEMORY_THRESHOLD
}

/// Fetches the body and asks Jev whether it teaches a lasting fact and needs attention.
async fn score(
    decision: &DecisionTool,
    source: &Source<'_>,
    today: &str,
    mut email: Email,
    digest: bool,
) -> (Email, Scores) {
    source.fill_body(&mut email).await;
    let state = jev_state(today, &email);
    let memory = memory_probability(decision, &state);
    let recent = Utc::now() - Days::days(ATTENTION_DAYS);
    let attention = async {
        if !digest || email.sent || email.received < recent {
            return None;
        }

        decision
            .probability_with(&state, ATTENTION_QUESTION, &ATTENTION_CRITERIA)
            .await
            .inspect_err(|error| log::debug!("mail: attention not scored: {error:#}"))
            .ok()
    };
    let (memory, attention) = futures::join!(memory, attention);
    (email, Scores { memory, attention })
}

/// Unread emails of `mailbox` received after `after`, not sent by the user.
pub(crate) async fn unread_after(
    user: &User,
    mailbox: Mailbox,
    after: DateTime<Utc>,
) -> Result<Vec<Email>> {
    let source = Source::new(user, mailbox).await?;
    let mut unread = source.list(after, Listing::Unread).await?;
    unread.retain(|email| !email.sent);
    Ok(unread)
}

fn parse_fastmail(value: &Value) -> Result<Page> {
    let results = value["results"]
        .as_array()
        .context("Fastmail returned no results list")?;
    let mut emails = Vec::new();

    for result in results {
        let Some(id) = result["id"].as_str() else {
            continue;
        };
        let Some(received) = result["receivedAt"].as_str().and_then(timestamp) else {
            log::debug!("mail: Fastmail email without a usable date; id={id}");
            continue;
        };
        let sent = once(&result["folder"])
            .chain(result["labels"].as_array().into_iter().flatten())
            .any(|folder| folder["role"].as_str() == Some("sent"));
        emails.push(Email {
            id: id.to_owned(),
            received,
            from: addresses(&result["from"]),
            to: addresses(&result["to"]),
            subject: text(&result["subject"]),
            sent,
            bulk: false,
            thread: result["threadId"].as_str().map(str::to_owned),
            body: text(&result["preview"]),
        });
    }

    let more = value["hasMore"].as_bool().unwrap_or(false);
    let next = value["nextCursor"]
        .as_str()
        .filter(|_| more)
        .map(str::to_owned);
    Ok(Page { emails, next })
}

/// `Name <address>` for one Microsoft Graph recipient or a list of them.
pub(crate) fn recipients(value: &Value) -> String {
    let list = match value.as_array() {
        Some(list) => list.as_slice(),
        None => slice::from_ref(value),
    };
    list.iter()
        .filter_map(|recipient| {
            let address = &recipient["emailAddress"];
            let email = address["address"].as_str()?;
            Some(match address["name"].as_str() {
                Some(name) if !name.is_empty() && name != email => format!("{name} <{email}>"),
                _ => email.to_owned(),
            })
        })
        .collect::<Vec<_>>()
        .join(", ")
}

/// Reads RFC 3339 dates and the Unix seconds or milliseconds some APIs use.
pub(crate) fn timestamp(text: &str) -> Option<DateTime<Utc>> {
    if let Ok(date) = DateTime::parse_from_rfc3339(text) {
        return Some(date.with_timezone(&Utc));
    }

    if let Ok(date) = DateTime::parse_from_rfc2822(text) {
        return Some(date.with_timezone(&Utc));
    }

    let number: i64 = text.parse().ok()?;
    if number > 100_000_000_000 {
        DateTime::from_timestamp_millis(number)
    } else {
        DateTime::from_timestamp(number, 0)
    }
}

pub(crate) fn text(value: &Value) -> String {
    value.as_str().unwrap_or_default().to_owned()
}

/// `Name <address>` for each entry of a JMAP-style address list, or the text itself.
pub(crate) fn addresses(value: &Value) -> String {
    let Some(list) = value.as_array() else {
        return text(value);
    };
    list.iter()
        .map(
            |entry| match (entry["name"].as_str(), entry["email"].as_str()) {
                (Some(name), Some(email)) if !name.is_empty() => format!("{name} <{email}>"),
                (_, Some(email)) => email.to_owned(),
                _ => text(entry),
            },
        )
        .collect::<Vec<_>>()
        .join(", ")
}

#[cfg(test)]
#[path = "../../tests/apps_feeds_mail.rs"]
mod tests;
