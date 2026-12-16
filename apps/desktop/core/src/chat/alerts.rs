//! The assistant's alerts: what it told the user on its own, such as a mail
//! digest or an arrival. They are notifications, not chats, until the user
//! replies in one. The lists leave them out, and the bell lists them.

use crate::{
    error::{Result, known},
    events::CoreEvent,
    state::LinkState,
    thingy::{Thingy, epoch_ms},
};
use serde::Serialize;
use std::collections::HashSet;
use thingy_proto::{Alert, ListAlerts};
use uuid::Uuid;

/// One alert as the bell shows it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct AlertView {
    pub session_id: Uuid,
    pub title: String,
    pub source: String,
    pub text: String,
    pub read: bool,
    /// Milliseconds since the Unix epoch.
    pub at: u64,
}

impl From<Alert> for AlertView {
    fn from(alert: Alert) -> Self {
        Self {
            session_id: alert.session_id,
            title: alert.title,
            source: alert.source,
            text: alert.text,
            read: alert.read,
            at: epoch_ms(alert.at),
        }
    }
}

impl Thingy {
    /// The alerts, and the lists leave their chats out. `None` when there
    /// is nothing to ask: no server, an app not linked to one, or a server
    /// from before alerts, whose assistant notices are chats as they always
    /// were.
    ///
    /// An error, such as no connection, leaves what the lists hide as it
    /// was, so alerts do not turn into chats while the server is out of
    /// reach.
    pub async fn alerts(&self) -> Result<Option<Vec<AlertView>>> {
        let listed = if self.link_state() == LinkState::Linked {
            known(self.call(ListAlerts {}).await)?
        } else {
            None
        };
        let hidden: HashSet<Uuid> = listed
            .iter()
            .flatten()
            .map(|alert| alert.session_id)
            .collect();
        if self.chats().hide_alerts(hidden) {
            // The chat lists redraw without them, or with the one just answered.
            self.events().send(CoreEvent::SessionsChanged(None));
        }

        Ok(listed.map(|alerts| alerts.into_iter().map(AlertView::from).collect()))
    }

    /// Reads the alerts again and tells every window.
    pub async fn refresh_alerts(&self) {
        match self.alerts().await {
            Ok(alerts) => self.events().send(CoreEvent::Alerts(alerts)),
            Err(e) => log::info!("reading the alerts: {e}"),
        }
    }
}
