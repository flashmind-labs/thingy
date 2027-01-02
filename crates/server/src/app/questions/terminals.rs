//! Command sessions the assistant keeps running for a chat, on the server
//! and on the Mac, and the secret cards it shows for them.
//!
//! A secret the user types for a server session comes in `AnswerSecret`,
//! goes to the session's input with the terminal's echo off and stays only
//! in the session, to hide it from every tool result of the chat until the
//! session is gone. It is never logged, stored or put in a turn: the model
//! reads only that it was entered, and how long it was.

use crate::app::{App, Reach, UserNotice};
use crate::{
    Removed,
    apps::permissions,
    lock,
    protocol::{
        CommandSession, DeviceQuery, Notice, RunEvent, SecretAnswer, SecretAsk, SessionHost,
    },
};
use secrecy::SecretString;
use std::{
    collections::HashMap,
    mem,
    sync::{Arc, Mutex},
    time::Duration,
};
use thingy_terminal::{IDLE, Sessions};
use tokio::{
    sync::{oneshot, watch},
    time::timeout,
};
use tokio_util::sync::DropGuard;
use uuid::Uuid;

/// The chat a command session belongs to: only its turns use it.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub(crate) struct ChatKey {
    pub(crate) user: String,
    pub(crate) chat: Uuid,
}

/// What a session runs and where, for its secret card.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Started {
    pub(crate) command: String,
    pub(crate) cwd: String,
}

/// What became of a secret card.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum SecretOutcome {
    /// The user entered a secret of this many characters, and it went in.
    Entered {
        chars: u32,
    },
    Cancelled,
}

/// Every chat's command sessions and open secret cards.
pub(crate) struct Terminals {
    pub(crate) server: Arc<Sessions<ChatKey>>,
    mac: Mutex<HashMap<ChatKey, HashMap<u32, Started>>>,
    /// What the sessions printed, for the cards about them.
    printed: Mutex<HashMap<(ChatKey, CommandSession), Printed>>,
    /// How long a session may be left alone before its host stops it.
    pub(crate) idle: Duration,
    asks: Mutex<HashMap<String, Pending>>,
    /// The commands that outlived their tool call, oldest first, and who
    /// watches them.
    running: watch::Sender<Vec<Running>>,
}

/// A command something of which still runs.
pub(crate) struct Running {
    id: Uuid,
    owner: ChatKey,
    command: String,
}

/// What a session printed.
#[derive(Default)]
struct Printed {
    /// What the assistant read last.
    read: String,
    /// What came after it, read for a card: the assistant's next read starts with it.
    unread: String,
    /// Keeps the session open while its card waits.
    open: Option<DropGuard>,
}

/// The most of a session's unread output kept, from its end.
const MAX_UNREAD: usize = 64 * 1024;

/// Longest command line shown as running.
const RUNNING_COMMAND_CHARS: usize = 120;

/// A secret card waiting for the user.
struct Pending {
    user: String,
    run_id: String,
    owner: ChatKey,
    session: CommandSession,
    answer: oneshot::Sender<SecretOutcome>,
}

impl Terminals {
    /// `idle` is how long a session may be left alone; `None` for the usual time.
    pub(crate) fn new(idle: Option<Duration>) -> Self {
        let idle = idle.unwrap_or(IDLE);
        Self {
            server: Sessions::new(idle),
            mac: Mutex::default(),
            printed: Mutex::default(),
            idle,
            asks: Mutex::default(),
            running: watch::Sender::default(),
        }
    }

    /// Counts `command` as running in `owner`'s chat until `ended` resolves.
    pub(crate) fn running_until(
        &self,
        owner: &ChatKey,
        command: &str,
        ended: impl Future<Output = ()> + Send + 'static,
    ) {
        let id = Uuid::new_v4();
        let running = self.running.clone();
        running.send_modify(|all| {
            all.push(Running {
                id,
                owner: owner.clone(),
                command: permissions::shorten(command, RUNNING_COMMAND_CHARS),
            });
        });

        tokio::spawn(async move {
            ended.await;
            running.send_modify(|all| all.retain(|one| one.id != id));
        });
    }

    /// Every chat's running commands, to follow with [`Terminals::running_in`].
    pub(crate) fn watch_running(&self) -> watch::Receiver<Vec<Running>> {
        self.running.subscribe()
    }

    /// The running commands of `owner`'s chat in `all`.
    pub(crate) fn running_in(all: &[Running], owner: &ChatKey) -> Vec<String> {
        all.iter()
            .filter(|running| running.owner == *owner)
            .map(|running| running.command.clone())
            .collect()
    }

    /// Notes that `owner` started `session`, and forgets what sessions that are gone printed.
    pub(crate) fn started(&self, owner: &ChatKey, session: CommandSession) {
        lock(&self.printed).retain(|(of, other), _| {
            let is_kept = match other.host {
                SessionHost::Server => self.server.get(of, other.number).is_some(),
                SessionHost::Mac => self.owns_mac(of, other.number),
            };
            is_kept && (of, *other) != (owner, session)
        });
    }

    /// All that the assistant did not read of `session` yet, which now ends with `new`.
    pub(crate) fn read(&self, owner: &ChatKey, session: CommandSession, new: String) -> String {
        let mut printed = lock(&self.printed);
        let printed = printed.entry((owner.clone(), session)).or_default();
        let all = mem::take(&mut printed.unread) + &new;

        if !all.trim().is_empty() {
            printed.read.clone_from(&all);
        }

        all
    }

    /// The last of what `session` printed, which now ends with `new`. The assistant did not
    /// read `new` yet.
    pub(crate) fn peek(&self, owner: &ChatKey, session: CommandSession, new: &str) -> String {
        let mut printed = lock(&self.printed);
        let printed = printed.entry((owner.clone(), session)).or_default();
        printed.unread.push_str(new);
        let over = printed.unread.len().saturating_sub(MAX_UNREAD);
        let start = printed.unread.ceil_char_boundary(over);
        printed.unread.drain(..start);

        format!("{}{}", printed.read, printed.unread)
    }

    /// Notes that a card about `session` waits, which `open` keeps it open for.
    pub(crate) fn wait_on(&self, owner: &ChatKey, session: CommandSession, open: DropGuard) {
        let mut printed = lock(&self.printed);
        printed.entry((owner.clone(), session)).or_default().open = Some(open);
    }

    /// No card about a session of `owner` waits any more.
    pub(crate) fn release(&self, owner: &ChatKey) {
        let mut printed = lock(&self.printed);
        let owned = printed.iter_mut().filter(|((of, _), _)| of == owner);
        owned.for_each(|(_, printed)| printed.open = None);
    }

    /// Forgets what `session` printed, as it is gone.
    pub(crate) fn forget(&self, owner: &ChatKey, session: CommandSession) {
        lock(&self.printed).remove(&(owner.clone(), session));
    }

    /// Notes Mac session `number`, started for `owner`.
    pub(crate) fn started_on_mac(&self, owner: &ChatKey, number: u32, started: Started) {
        lock(&self.mac)
            .entry(owner.clone())
            .or_default()
            .insert(number, started);
    }

    /// Whether `owner` started Mac session `number`.
    pub(crate) fn owns_mac(&self, owner: &ChatKey, number: u32) -> bool {
        lock(&self.mac)
            .get(owner)
            .is_some_and(|started| started.contains_key(&number))
    }

    /// Forgets Mac session `number` of `owner`, as it was stopped.
    pub(crate) fn forget_mac(&self, owner: &ChatKey, number: u32) {
        if let Some(started) = lock(&self.mac).get_mut(owner) {
            started.remove(&number);
        }
    }

    /// Takes every Mac session `owner` started, to stop them.
    pub(crate) fn take_mac(&self, owner: &ChatKey) -> Vec<u32> {
        lock(&self.mac)
            .remove(owner)
            .map(|started| started.into_keys().collect())
            .unwrap_or_default()
    }

    /// The command line and folder of `owner`'s session `session`, while
    /// it may still run.
    pub(crate) fn describe(&self, owner: &ChatKey, session: CommandSession) -> Option<Started> {
        match session.host {
            SessionHost::Server => self
                .server
                .get(owner, session.number)
                .filter(|running| running.running())
                .map(|running| Started {
                    command: running.command.clone(),
                    cwd: running.cwd.clone(),
                }),
            SessionHost::Mac => lock(&self.mac)
                .get(owner)
                .and_then(|started| started.get(&session.number))
                .cloned(),
        }
    }

    /// The secrets typed into `owner`'s server sessions, to hide from
    /// everything the chat's turns read.
    pub(crate) fn secrets(&self, owner: &ChatKey) -> Vec<SecretString> {
        self.server.secrets(|of| of == owner)
    }
}

impl App {
    pub(crate) fn terminals(&self) -> &Terminals {
        &self.terminals
    }

    /// Shows the user of run `run_id` a card asking for a secret for
    /// `owner`'s session `session`, and waits up to `wait` for the answer.
    pub(crate) async fn ask_secret(
        &self,
        run_id: &str,
        owner: &ChatKey,
        session: CommandSession,
        prompt: &str,
        wait: Duration,
    ) -> Result<SecretOutcome, String> {
        let Some(started) = self.terminals.describe(owner, session) else {
            return Err(format!(
                "There is no running session {session} in this chat. Start the command with \
                 interactive set first."
            ));
        };
        let Some(live) = self.live(run_id) else {
            return Err("The turn is not running.".to_owned());
        };
        let query_id = Uuid::new_v4().to_string();
        let (answer, answered) = oneshot::channel();
        lock(&self.terminals.asks).insert(
            query_id.clone(),
            Pending {
                user: owner.user.clone(),
                run_id: run_id.to_owned(),
                owner: owner.clone(),
                session,
                answer,
            },
        );
        // Takes the card's entry away however the wait ends.
        let _waiting = Removed {
            map: &self.terminals.asks,
            key: &query_id,
        };

        let body = secret_notice_body(prompt, &started.command);

        self.surface_question(&owner.user, &owner.chat.to_string())
            .await;
        live.push(RunEvent::DeviceQuery {
            query_id: query_id.clone(),
            query: DeviceQuery::Secret {
                ask: SecretAsk {
                    prompt: prompt.to_owned(),
                    session,
                    command: started.command,
                    cwd: started.cwd,
                },
            },
        });
        let _ = self.notifications.send(UserNotice {
            user: owner.user.clone(),
            notice: Notice {
                title: "Secret needed".to_owned(),
                body,
                session_id: owner.chat.to_string(),
                app: None,
                approval: None,
                changed: false,
                group: false,
                waiting: true,
            },
            desktop: None,
            to: Reach::Everyone,
        });

        match timeout(wait, answered).await {
            Ok(Ok(outcome)) => Ok(outcome),
            Ok(Err(_)) => Err("The card was taken away before the user answered.".to_owned()),
            Err(_) => Err(format!(
                "The user did not answer in {} minutes.",
                wait.as_secs() / 60
            )),
        }
    }

    /// Takes user `user`'s answer to secret card `query_id` of run
    /// `run_id`. `Ok(false)` when nothing waits for it.
    pub(crate) async fn answer_secret(
        &self,
        user: &str,
        run_id: &str,
        query_id: &str,
        answer: SecretAnswer,
    ) -> Result<bool, String> {
        let pending = {
            let mut asks = lock(&self.terminals.asks);
            let waits = asks
                .get(query_id)
                .is_some_and(|pending| pending.user == user && pending.run_id == run_id);

            match waits {
                true => asks.remove(query_id),
                false => None,
            }
        };
        let Some(pending) = pending else {
            return Ok(false);
        };

        let outcome = match (answer, pending.session.host) {
            (SecretAnswer::Cancelled {}, _) => SecretOutcome::Cancelled,
            (SecretAnswer::Sent { chars }, SessionHost::Mac) => SecretOutcome::Entered { chars },
            (SecretAnswer::Typed { secret }, SessionHost::Server) => {
                let typed = match self
                    .terminals
                    .server
                    .get(&pending.owner, pending.session.number)
                {
                    Some(session) => session
                        .write_secret(SecretString::from(secret.expose()))
                        .await
                        .map_err(|e| format!("It could not be typed in: {e}")),
                    None => Err(format!("{} is no longer running.", pending.session)),
                };

                match typed {
                    Ok(chars) => SecretOutcome::Entered {
                        chars: u32::try_from(chars).unwrap_or(u32::MAX),
                    },
                    Err(reason) => {
                        // The card stays: the user may try again or cancel.
                        lock(&self.terminals.asks).insert(query_id.to_owned(), pending);
                        return Err(reason);
                    }
                }
            }
            (SecretAnswer::Typed { .. }, SessionHost::Mac) => {
                lock(&self.terminals.asks).insert(query_id.to_owned(), pending);
                return Err("A Mac session's secret is typed in on the Mac.".to_owned());
            }
            (SecretAnswer::Sent { .. }, SessionHost::Server) => {
                lock(&self.terminals.asks).insert(query_id.to_owned(), pending);
                return Err("A server session's secret goes to the server.".to_owned());
            }
        };

        Ok(pending.answer.send(outcome).is_ok())
    }
}

/// Longest command line carried in a secret prompt notification.
const SECRET_COMMAND_CHARS: usize = 120;

fn secret_notice_body(prompt: &str, command: &str) -> String {
    let prompt = prompt.trim();
    let command = command.trim();

    match (prompt.is_empty(), command.is_empty()) {
        (true, true) => "A command is waiting for a secret.".to_owned(),
        (true, false) => permissions::shorten(command, SECRET_COMMAND_CHARS),
        (false, true) => prompt.to_owned(),
        (false, false) => format!(
            "{prompt}\n{}",
            permissions::shorten(command, SECRET_COMMAND_CHARS)
        ),
    }
}
