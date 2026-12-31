//! Questions for the phone: device queries a tool waits on, and approvals a run stops on.

use crate::app::{App, Reach, UserNotice};
use crate::{
    Removed,
    account::user::User,
    agent::live::LiveRun,
    apps::permissions::ApprovalPayload,
    lock,
    protocol::{Approval, DeviceAnswer, DeviceQuery, Notice, PendingApproval, Run, RunEvent},
};
use anyhow::Result;
use flashmind::types::tool::ToolResult;
use std::{collections::HashMap, sync::Mutex, time::Duration};
use tokio::{sync::oneshot, time::timeout};
use uuid::Uuid;

/// A guarded call the run stopped on.
pub(crate) struct Parked {
    pub(crate) call_id: String,
    /// What the answer names: the call's ID, unless the chat had a call with it before.
    pub(crate) card: String,
    pub(crate) approval: Approval,
}

impl Parked {
    pub(crate) fn from(call_id: &str, result: &ToolResult) -> Option<Self> {
        let payload = result.payload()?;
        let payload = payload.as_any().downcast_ref::<ApprovalPayload>()?;
        Some(Self::new(call_id.to_owned(), payload.approval.clone()))
    }

    pub(crate) fn new(call_id: String, approval: Approval) -> Self {
        Self {
            card: call_id.clone(),
            call_id,
            approval,
        }
    }
}

impl App {
    /// Sends a `device_query` event to the connected device and waits for its answer or the timeout.
    pub async fn device_query(
        &self,
        run_id: &str,
        query: DeviceQuery,
        timeout_secs: u64,
    ) -> Result<DeviceAnswer> {
        let Some(live) = self.live(run_id) else {
            anyhow::bail!("run {run_id} is not running");
        };
        ask(&self.device_queries, &live, query, timeout_secs).await
    }

    /// Marks chat `session_id` unread before a card there asks `user`. A failure
    /// is logged and the card still asks.
    pub(super) async fn surface_question(&self, user: &str, chat: &str) {
        let Some(user) = self.user(user) else {
            return;
        };
        let Ok(chat) = Uuid::parse_str(chat) else {
            return;
        };

        if let Err(error) = user.surface_session(chat).await {
            log::warn!("unable to mark a waiting chat unread: {error:#}; chat={chat}");
        }
    }

    /// Shows the call the run stopped on as a card and notification; the answer starts a new run.
    pub(crate) async fn park(&self, user: &User, run: &Run, live: &LiveRun, parked: Parked) {
        let Parked { card, approval, .. } = parked;
        self.surface_question(user.id(), &run.session_id).await;
        live.push(RunEvent::DeviceQuery {
            query_id: card.clone(),
            query: DeviceQuery::Approve {
                approval: approval.clone(),
            },
        });
        let body = approval
            .fields
            .iter()
            .map(|field| format!("{}: {}", field.label, field.value))
            .collect::<Vec<_>>()
            .join("\n");
        let _ = self.notifications.send(UserNotice {
            user: user.id().to_owned(),
            notice: Notice {
                title: format!("Allow {}: {}?", approval.app, approval.action),
                body,
                session_id: run.session_id.clone(),
                app: None,
                approval: Some(PendingApproval {
                    run_id: run.id.clone(),
                    query_id: card,
                    approval,
                }),
                changed: false,
                group: false,
                waiting: true,
            },
            desktop: None,
            to: Reach::Everyone,
        });
    }

    /// Delivers a device's answer to a pending query; `false` when `query_id` is unknown.
    pub async fn resolve_device_query(&self, query_id: &str, answer: DeviceAnswer) -> bool {
        match lock(&self.device_queries).remove(query_id) {
            Some(tx) => tx.send(answer).is_ok(),
            None => false,
        }
    }
}

/// Questions waiting for the phone's answer, keyed by query id.
pub(crate) type DeviceQueries = Mutex<HashMap<String, oneshot::Sender<DeviceAnswer>>>;

/// Puts `query` on the run's event stream and waits for the phone's answer.
async fn ask(
    queries: &DeviceQueries,
    live: &LiveRun,
    query: DeviceQuery,
    timeout_secs: u64,
) -> Result<DeviceAnswer> {
    let query_id = Uuid::new_v4().to_string();
    let (tx, rx) = oneshot::channel();
    lock(queries).insert(query_id.clone(), tx);
    // Removes the query however the wait ends, including the tool call
    // being dropped when its run is cancelled.
    let _waiting = Removed {
        map: queries,
        key: &query_id,
    };
    live.push(RunEvent::DeviceQuery {
        query_id: query_id.clone(),
        query,
    });

    match timeout(Duration::from_secs(timeout_secs), rx).await {
        Ok(Ok(answer)) => Ok(answer),
        Ok(Err(_)) => anyhow::bail!("device query channel closed without a response"),
        Err(_) => anyhow::bail!("device query timed out after {timeout_secs}s"),
    }
}
