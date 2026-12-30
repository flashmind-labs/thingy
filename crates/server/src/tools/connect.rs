//! `connect_app`: connects an app from Settings > Apps when the user asks in
//! the chat or by voice. Fastmail signs in through the user's Mac, which the
//! desktop link asks to run the Apps page's sign-in; a Composio app opens
//! its sign-in page on the Mac, or the reply hands out the link. It only
//! opens a page the user completes, so it runs without asking.

pub(crate) mod app_triggers;
pub(crate) mod mcp_servers;
pub(crate) mod webhooks;

use crate::{
    account::user::User,
    app::desktop::{MacError, ask_once},
    apps::{catalog_app, connected_slugs, toolkit_name, valid_slug},
    protocol::{
        ApiError, AppKind,
        desktop::{Reply, Request},
    },
};
use async_trait::async_trait;
use flashmind::types::tool::{Tool, ToolContext, ToolResult};
use iroh::endpoint::Connection;
use serde::Deserialize;
use serde_json::{Value, json};
use std::{future::Future, sync::Arc, time::Duration};
use tokio::time::{Instant, interval_at, sleep};

pub(crate) const NAME: &str = "connect_app";

/// How long a sign-in through the Mac may take; the app gives up after five minutes.
const SIGN_IN_WAIT: Duration = Duration::from_secs(6 * 60);
/// How long opening a page on the Mac may take.
const OPEN_WAIT: Duration = Duration::from_secs(30);
/// How long to look for a Composio app to show up once its page is open.
const PAGE_WAIT: Duration = Duration::from_secs(5 * 60);
const POLL: Duration = Duration::from_secs(3);
/// How often a waiting call tells the turn it is still alive, well inside
/// the turn's idle limit.
const KEEP_ALIVE: Duration = Duration::from_secs(45);

/// What every connected result adds: the turn's tools were loaded before it.
const NEXT_MESSAGE: &str = "Its tools work from the user's next message, not in this turn. \
     Confirm in one line.";

pub(crate) struct ConnectAppTool {
    pub(crate) user: Arc<User>,
    /// The user's Mac, when one is linked now.
    pub(crate) desktop: Option<Connection>,
}

#[derive(Deserialize)]
struct Args {
    slug: String,
    #[serde(default)]
    add: bool,
}

#[async_trait]
impl Tool for ConnectAppTool {
    fn name(&self) -> &str {
        NAME
    }

    // One sign-in at a time: the Mac keeps one under way.
    fn concurrent(&self) -> bool {
        false
    }

    fn description(&self) -> &str {
        "Connect an app (Fastmail, Gmail, Google Calendar, Outlook, Slack, Notion, Linear, Jira, \
         GitHub, HubSpot, or any other Composio app slug) by opening its sign-in for the user, \
         instead of sending them to Settings. Use it when they ask to connect, sign in to or add \
         an account, or when a request needs an app that is not connected. Set add to sign in \
         another account of an app already connected, such as a second Fastmail account. It waits \
         until the sign-in is done, up to a few minutes."
    }

    fn parameters(&self) -> Value {
        json!({
            "type": "object",
            "properties": {
                "slug": {
                    "type": "string",
                    "description": "Lowercase app slug, e.g. fastmail, gmail, googlecalendar, outlook, slack, notion, linear, jira, github, hubspot"
                },
                "add": {
                    "type": "boolean",
                    "description": "Sign in another account of an app that is already connected"
                }
            },
            "required": ["slug"],
            "additionalProperties": false
        })
    }

    fn humanize(&self, args: &Value) -> String {
        let app = args
            .get("slug")
            .and_then(Value::as_str)
            .map(|slug| {
                catalog_app(slug).map_or_else(|| toolkit_name(slug), |app| app.name.to_owned())
            })
            .unwrap_or_else(|| "an app".to_owned());

        if args.get("add").and_then(Value::as_bool) == Some(true) {
            return format!("Adding a {app} account…");
        }

        format!("Connecting {app}…")
    }

    async fn execute(&self, ctx: ToolContext<'_>) -> anyhow::Result<ToolResult> {
        let args: Args = ctx.parse_args(NAME)?;
        let id = ctx.tool_call_id;
        let slug = args.slug.trim().to_ascii_lowercase();
        let (name, kind) = if let Some(app) = catalog_app(&slug) {
            (app.name.to_owned(), app.kind)
        } else if valid_slug(&slug) {
            let Some(composio) = self.user.composio_instance().await else {
                return Ok(ToolResult::failure(
                    id,
                    "App connections are not configured on this server. Tell the user in one line.",
                ));
            };
            let info = match composio.toolkit_info(&slug).await {
                Ok(Some(info)) => info,
                Ok(None) => {
                    return Ok(ToolResult::failure(
                        id,
                        format!("There is no app {:?} to connect.", args.slug),
                    ));
                }
                Err(error) => {
                    log::warn!("connect_app: unable to inspect {slug}: {error:#}");
                    return Ok(ToolResult::failure(
                        id,
                        format!("Could not check app {:?}. Try again later.", args.slug),
                    ));
                }
            };
            (info.name, AppKind::Composio {})
        } else {
            return Ok(ToolResult::failure(
                id,
                format!("There is no app {:?} to connect.", args.slug),
            ));
        };
        let listed = match self.user.apps().await {
            Ok(apps) => apps.into_iter().find(|listed| listed.slug == slug),
            Err(e) => {
                log::warn!(
                    "connect_app: unable to list apps: {e:?}; user={}",
                    self.user
                );
                None
            }
        };
        let (configured, connected) = listed.map_or((true, false), |listed| {
            (listed.configured, listed.connected)
        });

        if !configured {
            return Ok(ToolResult::failure(
                id,
                format!(
                    "{name} cannot be connected: this server is not set up for it. Tell the user \
                     in one line."
                ),
            ));
        }

        let several = matches!(kind, AppKind::Fastmail {} | AppKind::Telegram {});
        let add = args.add && connected && several;

        if connected && !add {
            let more = if several {
                format!(" To sign in another {name} account, call again with add.")
            } else {
                String::new()
            };
            return Ok(ToolResult::success(
                id,
                format!("{name} is already connected.{more}"),
            ));
        }

        let result = match kind {
            AppKind::Fastmail {} => self.sign_in_on_mac(&ctx, &slug, &name, add).await,
            AppKind::Telegram {} => ToolResult::success(
                id,
                format!(
                    "{name} signs in with your phone number and login code under Settings > Apps. \
                     Tell the user in one line to {} under Settings > Apps.",
                    if add {
                        "add another Telegram account"
                    } else {
                        "connect Telegram"
                    }
                ),
            ),
            AppKind::Composio {} => self.open_page(&ctx, &slug, &name).await,
        };
        Ok(result)
    }
}

impl ConnectAppTool {
    /// Has the Mac run the Apps page's sign-in for `app` and waits for it.
    async fn sign_in_on_mac(
        &self,
        ctx: &ToolContext<'_>,
        slug: &str,
        name: &str,
        add: bool,
    ) -> ToolResult {
        let id = ctx.tool_call_id;
        let Some(desktop) = &self.desktop else {
            return ToolResult::success(
                id,
                format!(
                    "Not started: {name} signs in through Thingy on the user's Mac, and no Mac \
                     is linked now. Tell the user in one line to open Thingy on their Mac with \
                     \"Let Thingy use this Mac\" on and ask again, or to connect {name} under \
                     Settings > Apps there."
                ),
            );
        };
        let request = Request::ConnectApp {
            slug: slug.to_owned(),
            add,
        };

        match keep_alive(
            ctx,
            "Waiting for the sign-in",
            ask_once(desktop, &request, SIGN_IN_WAIT),
        )
        .await
        {
            Ok(Reply::Done { .. }) => {
                self.user.queue_profile_scan(&[slug.to_owned()]);
                ToolResult::success(id, format!("Connected {name}. {NEXT_MESSAGE}"))
            }
            Ok(Reply::Failed { reason, .. }) => ToolResult::failure(
                id,
                format!(
                    "{name} did not connect: {reason}. Tell the user in one line; they can ask \
                     again or connect it under Settings > Apps."
                ),
            ),
            Ok(other) => {
                ToolResult::failure(id, format!("The Mac gave an unexpected answer: {other:?}."))
            }
            Err(MacError::Stopped) => ToolResult::failure(
                id,
                "The user stopped Thingy on their Mac, so the sign-in did not start.",
            ),
            Err(MacError::Lost(why)) => ToolResult::failure(
                id,
                format!(
                    "The sign-in did not finish on the Mac ({why}). Thingy on the Mac may need \
                     an update. Tell the user in one line that they can connect {name} under \
                     Settings > Apps."
                ),
            ),
        }
    }

    /// Opens `app`'s sign-in page on the Mac and waits for it to connect;
    /// without a Mac, the result hands out the link.
    async fn open_page(&self, ctx: &ToolContext<'_>, slug: &str, name: &str) -> ToolResult {
        let id = ctx.tool_call_id;
        let url = match self.user.connect_app(slug).await {
            Ok(link) => link.url,
            Err(ApiError::BadRequest { message }) => {
                return ToolResult::failure(id, format!("{name} cannot connect: {message}"));
            }
            Err(e) => {
                return ToolResult::failure(
                    id,
                    format!("Could not start connecting {name}: {e:?}. Try again later."),
                );
            }
        };
        let link = format!(
            "Not connected yet. Give the user this sign-in link in one line, as a markdown \
             link: [Connect {name}]({url}). {name} connects once they finish; its tools work \
             from their next message after that."
        );
        let Some(desktop) = &self.desktop else {
            return ToolResult::success(id, link);
        };
        let open = Request::Open {
            target: url.clone(),
        };

        match ask_once(desktop, &open, OPEN_WAIT).await {
            Ok(Reply::Done { .. }) => {}
            Ok(reply) => {
                log::info!("connect_app: the Mac did not open the page: {reply:?}");
                return ToolResult::success(id, link);
            }
            Err(e) => {
                log::info!("connect_app: the Mac did not open the page: {e}");
                return ToolResult::success(id, link);
            }
        }

        if keep_alive(ctx, "Waiting for the sign-in", self.until_connected(slug)).await {
            self.user.queue_profile_scan(&[slug.to_owned()]);
            return ToolResult::success(id, format!("Connected {name}. {NEXT_MESSAGE}"));
        }

        ToolResult::success(
            id,
            format!(
                "Opened the {name} sign-in in the browser on the user's Mac, but {name} is not \
                 connected yet. Tell them in one line to finish signing in there, or give them \
                 this link: [Connect {name}]({url})."
            ),
        )
    }

    /// Whether the Composio app `slug` shows up as connected within `PAGE_WAIT`.
    async fn until_connected(&self, slug: &str) -> bool {
        let Some(client) = self.user.composio_client().await else {
            return false;
        };
        let until = Instant::now() + PAGE_WAIT;

        while Instant::now() < until {
            sleep(POLL).await;

            match connected_slugs(&client, self.user.external_id()).await {
                Ok(slugs) if slugs.contains(slug) => return true,
                Ok(_) => {}
                Err(e) => log::debug!("connect_app: unable to list connected accounts: {e:#}"),
            }
        }

        false
    }
}

/// Runs `work`, telling the turn now and then with `note` that the call is
/// still going, so a sign-in that takes minutes does not read as a stalled turn.
pub(super) async fn keep_alive<T>(
    ctx: &ToolContext<'_>,
    note: &str,
    work: impl Future<Output = T>,
) -> T {
    tokio::pin!(work);
    let mut ticks = interval_at(Instant::now() + KEEP_ALIVE, KEEP_ALIVE);

    loop {
        tokio::select! {
            done = &mut work => return done,
            _ = ticks.tick() => ctx.progress(note),
        }
    }
}
