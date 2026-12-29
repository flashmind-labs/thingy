//! A look at what a source says before there is a listener for it, for its user to pick from.
//! Nothing heard is stored, and it ends by itself.

use super::{
    Source,
    adapter::{self, Failure, Messages},
};
use crate::{account::user::User, app::App, memory::memories::clip};
use futures::StreamExt;
use secrecy::SecretString;
use std::time::Duration;
use tokio::{
    select,
    time::{Instant, timeout_at},
};

/// The longest one look lasts, and the most it hears.
pub(crate) const LONGEST: Duration = Duration::from_secs(5 * 60);
pub(crate) const MOST: usize = 500;

/// An open look at a source.
pub(crate) struct Preview<'a> {
    app: &'a App,
    messages: Messages,
    used: Vec<SecretString>,
    ends: Instant,
    left: usize,
    longest_message: usize,
}

/// How a look ended.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub(crate) enum End {
    /// It heard as much, or as long, as it may.
    #[error("it listened for as long as a preview may")]
    Enough,
    #[error(transparent)]
    Failed(#[from] Failure),
}

impl<'a> Preview<'a> {
    /// Connects to `source`, which was checked, to listen for `lasts` at most. Messages are cut
    /// to `longest_message` characters.
    pub(crate) async fn open(
        app: &'a App,
        user: &User,
        source: &Source,
        lasts: Duration,
        longest_message: usize,
    ) -> Result<Self, End> {
        let Some((settings, network)) = app.listeners.reach() else {
            return Err(Failure::Unreachable.into());
        };
        let mut adapter = adapter::of(source);
        let ends = Instant::now() + lasts.min(LONGEST);
        let opening = adapter::open(adapter.as_mut(), source, user, network, settings.idle);
        let (messages, used) = select! {
            _ = app.listeners.stopped() => return Err(End::Enough),
            opened = timeout_at(ends, opening) => opened.map_err(|_| Failure::Silent)??,
        };

        Ok(Self {
            app,
            messages,
            used,
            ends,
            left: MOST,
            longest_message,
        })
    }

    /// The next message, without the secrets it was opened with.
    pub(crate) async fn next(&mut self) -> Result<String, End> {
        self.left = self.left.checked_sub(1).ok_or(End::Enough)?;
        let heard = select! {
            _ = self.app.listeners.stopped() => return Err(End::Enough),
            heard = timeout_at(self.ends, self.messages.next()) => heard,
        };

        match heard {
            Err(_) => Err(End::Enough),
            Ok(None) => Err(Failure::Closed.into()),
            Ok(Some(Err(failure))) => Err(failure.into()),
            Ok(Some(Ok(message))) => Ok(clip(
                &adapter::scrub(message, &self.used),
                self.longest_message,
            )),
        }
    }
}
