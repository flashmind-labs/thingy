//! Polls connected built-in mail sources (Fastmail) on each sweep.

use super::{Topic, normalize, submit};
use crate::{
    account::user::{Topics, User},
    app::App,
    apps::{
        catalog_app,
        feeds::mail::{self, Mailbox},
    },
    store::Feed,
};
use anyhow::Result;
use chrono::{DateTime, Duration as Days, Utc};
use std::sync::Arc;
use strum::IntoStaticStr;

/// How far back a source's first poll reads, so connecting does not replay the past.
const FIRST_LOOKBACK: Days = Days::minutes(10);
/// Overlap with the previous poll; the dedupe key drops repeats.
const OVERLAP: Days = Days::minutes(2);

/// A polled source, also the key of its cursor.
#[derive(Debug, Clone, Copy, PartialEq, Eq, IntoStaticStr, strum::AsRefStr, strum::Display)]
enum PollSource {
    #[strum(serialize = "mail:fastmail")]
    Fastmail,
}

impl PollSource {
    fn listed(self) -> bool {
        catalog_app(Into::<&'static str>::into(self.mailbox())).is_some()
    }

    fn mailbox(self) -> Mailbox {
        match self {
            PollSource::Fastmail => Mailbox::Fastmail,
        }
    }
}

/// Polls each of `user`'s sources that is connected and wanted.
pub(super) async fn poll_user(app: &Arc<App>, user: &Arc<User>) {
    let topics = match user.event_topics().await {
        Ok(topics) => topics,
        Err(error) => {
            log::warn!("events: unable to read topics: {error:#}; user={user}");
            return;
        }
    };

    for source in sources(user, &topics).await {
        let since = match user.polled_at(source.as_ref()).await {
            Ok(Some(at)) => at - OVERLAP,
            Ok(None) => Utc::now() - FIRST_LOOKBACK,
            Err(error) => {
                log::warn!("events: unable to read a poll cursor: {error:#}");
                continue;
            }
        };
        let started = Utc::now();

        match poll_mail(app, user, source.mailbox(), since).await {
            Ok(found) => {
                log::debug!(
                    "events: polled {}; user={user} found={found}",
                    source.as_ref()
                );

                if let Err(error) = user.mark_polled(source.as_ref(), started).await {
                    log::warn!("events: unable to save a poll cursor: {error:#}");
                }
            }
            // The cursor stays, so the next sweep reads the same stretch.
            Err(error) => log::warn!(
                "events: poll of {} failed: {error:#}; user={user}",
                source.as_ref()
            ),
        }
    }
}

/// The sources to poll for `user` now.
async fn sources(user: &User, topics: &Topics) -> Vec<PollSource> {
    let mut sources = Vec::new();
    if !topics.is_on(Topic::Mail) {
        return sources;
    }

    for feed in user.feeds().await {
        if matches!(feed, Feed::Mail(Mailbox::Fastmail)) && PollSource::Fastmail.listed() {
            sources.push(PollSource::Fastmail);
        }
    }

    sources
}

/// Queues new messages in `mailbox` since `since` and returns how many it read.
async fn poll_mail(
    app: &App,
    user: &User,
    mailbox: Mailbox,
    since: DateTime<Utc>,
) -> Result<usize> {
    let messages = mail::unread_after(user, mailbox, since).await?;
    let mut queued = 0;

    for message in messages {
        if let Some(event) = normalize::from_email(mailbox, &message) {
            submit(app, user.id(), event).await;
            queued += 1;
        }
    }

    Ok(queued)
}
