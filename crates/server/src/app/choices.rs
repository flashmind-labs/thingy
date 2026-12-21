//! Choice cards of `ask_user`, waiting for the user's answer.
//!
//! The turn waits while its card shows. The answer comes from the card
//! (`AnswerChoice`) or from a message the user sends into the turn, which
//! answers the card instead of steering the turn.

use super::{App, Reach, UserNotice};
use crate::{
    apps::permissions,
    protocol::{ChoiceAnswer, ChoiceAsk, DeviceQuery, Notice, RunEvent},
};
use std::{
    collections::HashMap,
    sync::{Mutex, MutexGuard, PoisonError},
    time::Duration,
};
use tokio::{sync::oneshot, time::timeout};
use tokio_util::sync::CancellationToken;
use uuid::Uuid;

/// What the user answered a choice card.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum Chosen {
    /// The labels of the options they picked, in the card's order.
    Picked(Vec<String>),
    /// Their own words, typed on the card or sent into the turn.
    Typed(String),
}

/// Why a choice card ended without an answer.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum NoAnswer {
    /// The turn is no longer running.
    Gone,
    /// The turn was stopped.
    Cancelled,
    /// The user did not answer in time.
    TimedOut,
}

/// Every open choice card, by query id.
#[derive(Default)]
pub(crate) struct Choices {
    asks: Mutex<HashMap<String, Pending>>,
}

struct Pending {
    user: String,
    run_id: String,
    ask: ChoiceAsk,
    answer: oneshot::Sender<Chosen>,
}

/// Longest question carried in a choice prompt notification.
const CHOICE_NOTICE_CHARS: usize = 240;

impl App {
    /// Shows the user of run `run_id` the choice card `ask` and waits up to
    /// `wait` for the answer, or until `cancel` fires.
    pub(crate) async fn ask_choice(
        &self,
        user: &str,
        run_id: &str,
        session_id: &str,
        ask: ChoiceAsk,
        wait: Duration,
        cancel: &CancellationToken,
    ) -> Result<Chosen, NoAnswer> {
        let Some(live) = self.live(run_id).await else {
            return Err(NoAnswer::Gone);
        };
        let query_id = Uuid::new_v4().to_string();
        let (answer, answered) = oneshot::channel();
        let body = permissions::shorten(&ask.question, CHOICE_NOTICE_CHARS);
        lock(&self.choices.asks).insert(
            query_id.clone(),
            Pending {
                user: user.to_owned(),
                run_id: run_id.to_owned(),
                ask: ask.clone(),
                answer,
            },
        );
        // Takes the card away however the wait ends.
        let _waiting = Asked {
            choices: &self.choices,
            query_id: &query_id,
        };

        live.push(RunEvent::DeviceQuery {
            query_id: query_id.clone(),
            query: DeviceQuery::Choice { ask },
        });
        let _ = self.notifications.send(UserNotice {
            user: user.to_owned(),
            notice: Notice {
                title: "Input needed".to_owned(),
                body,
                session_id: session_id.to_owned(),
                app: None,
                approval: None,
                changed: false,
                group: false,
                waiting: true,
            },
            desktop: None,
            to: Reach::Everyone,
        });

        tokio::select! {
            answered = timeout(wait, answered) => match answered {
                Ok(Ok(chosen)) => Ok(chosen),
                Ok(Err(_)) => Err(NoAnswer::Gone),
                Err(_) => Err(NoAnswer::TimedOut),
            },
            () = cancel.cancelled() => Err(NoAnswer::Cancelled),
            () = live.cancel.cancelled() => Err(NoAnswer::Cancelled),
        }
    }

    /// Takes user `user`'s answer to choice card `query_id` of run `run_id`.
    /// `Ok(false)` when nothing waits for it; `Err` for an answer the card
    /// does not take.
    pub(crate) fn answer_choice(
        &self,
        user: &str,
        run_id: &str,
        query_id: &str,
        answer: ChoiceAnswer,
    ) -> Result<bool, String> {
        let mut asks = lock(&self.choices.asks);
        let Some(pending) = asks
            .get(query_id)
            .filter(|pending| pending.user == user && pending.run_id == run_id)
        else {
            return Ok(false);
        };
        let chosen = chosen(&pending.ask, answer)?;
        let Some(pending) = asks.remove(query_id) else {
            return Ok(false);
        };
        drop(asks);

        Ok(pending.answer.send(chosen).is_ok())
    }

    /// Answers the choice card run `run_id` shows with `message`, which the
    /// user sent into the turn. False when no card waits, so the message
    /// steers the turn as usual.
    pub(crate) fn answer_choice_with_message(
        &self,
        user: &str,
        run_id: &str,
        message: &str,
    ) -> bool {
        let pending = {
            let mut asks = lock(&self.choices.asks);
            let query_id = asks
                .iter()
                .find(|(_, pending)| pending.user == user && pending.run_id == run_id)
                .map(|(query_id, _)| query_id.clone());
            query_id.and_then(|query_id| asks.remove(&query_id))
        };

        pending.is_some_and(|pending| {
            pending
                .answer
                .send(Chosen::Typed(message.trim().to_owned()))
                .is_ok()
        })
    }
}

/// What `answer` picks on `ask`, checked against it.
fn chosen(ask: &ChoiceAsk, answer: ChoiceAnswer) -> Result<Chosen, String> {
    match answer {
        ChoiceAnswer::Typed { text } => {
            let text = text.trim();
            match text.is_empty() {
                true => Err("The answer is empty.".to_owned()),
                false => Ok(Chosen::Typed(text.to_owned())),
            }
        }
        ChoiceAnswer::Picked { mut options } => {
            options.sort_unstable();
            options.dedup();

            if options.is_empty() {
                return Err("No option was picked.".to_owned());
            }
            if options.len() > 1 && !ask.multi_select {
                return Err("This question takes one option.".to_owned());
            }

            options
                .into_iter()
                .map(|at| {
                    usize::try_from(at)
                        .ok()
                        .and_then(|at| ask.options.get(at))
                        .map(|option| option.label.clone())
                        .ok_or_else(|| format!("The card has no option {at}."))
                })
                .collect::<Result<_, _>>()
                .map(Chosen::Picked)
        }
    }
}

/// A choice card in `choices`, taken away on drop.
struct Asked<'a> {
    choices: &'a Choices,
    query_id: &'a str,
}

impl Drop for Asked<'_> {
    fn drop(&mut self) {
        lock(&self.choices.asks).remove(self.query_id);
    }
}

fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}

#[cfg(test)]
#[path = "../tests/app_choices.rs"]
mod tests;
