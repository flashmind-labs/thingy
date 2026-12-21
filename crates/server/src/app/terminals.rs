//! Command sessions the assistant keeps running for a chat, on the server
//! and on the Mac, and the secret cards it shows for them.
//!
//! A secret the user types for a server session comes in `AnswerSecret`,
//! goes to the session's input with the terminal's echo off and stays only
//! in the session, to hide it from every tool result of the chat until the
//! session is gone. It is never logged, stored or put in a turn: the model
//! reads only that it was entered, and how long it was.

use super::{App, Reach, UserNotice};
use crate::{
    apps::permissions,
    protocol::{
        CommandSession, DeviceQuery, Notice, RunEvent, SecretAnswer, SecretAsk, SessionHost,
    },
};
use secrecy::SecretString;
use std::{
    collections::HashMap,
    sync::{Arc, Mutex, MutexGuard, PoisonError},
    time::Duration,
};
use thingy_terminal::{IDLE, Sessions};
use tokio::{sync::oneshot, time::timeout};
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
    asks: Mutex<HashMap<String, Pending>>,
}

/// A secret card waiting for the user.
struct Pending {
    user: String,
    run_id: String,
    owner: ChatKey,
    session: CommandSession,
    answer: oneshot::Sender<SecretOutcome>,
}

impl Default for Terminals {
    fn default() -> Self {
        Self {
            server: Sessions::new(IDLE),
            mac: Mutex::default(),
            asks: Mutex::default(),
        }
    }
}

impl Terminals {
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
        let Some(live) = self.live(run_id).await else {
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
        let _waiting = Asked {
            terminals: &self.terminals,
            query_id: &query_id,
        };

        let body = secret_notice_body(prompt, &started.command);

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

/// A secret card in `terminals`, taken away on drop.
struct Asked<'a> {
    terminals: &'a Terminals,
    query_id: &'a str,
}

impl Drop for Asked<'_> {
    fn drop(&mut self) {
        lock(&self.terminals.asks).remove(self.query_id);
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

fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}

#[cfg(test)]
#[path = "../tests/app_terminals.rs"]
mod tests;
