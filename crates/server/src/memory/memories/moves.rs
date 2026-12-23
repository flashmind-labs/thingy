//! Moves users' memories to the embedding model they want, in the background.
//!
//! One task runs every move, a user at a time, in batches with a pause
//! between them. A move's state is in the database, so a restart resumes it.
//! Logs carry counts only, never memory text.

use crate::{account::user::User, app::App, store::Moved};
use std::{sync::Arc, time::Duration};
use tokio::time::{MissedTickBehavior, interval, sleep};

/// Memories one step embeds.
pub(crate) const MOVE_BATCH: usize = 16;
/// Wait between steps, so a move stays under the provider's rate limits.
const MOVE_PAUSE: Duration = Duration::from_millis(250);
/// Steps between progress lines in the log.
const LOG_EVERY: usize = 10;
/// How often memories missing a vector in their model are embedded.
const HEAL_SWEEP: Duration = Duration::from_secs(10 * 60);
/// Most steps one heal takes for a user.
const MAX_HEAL_STEPS: usize = 50;

/// Starts the moves the server's default asks for, then runs moves as they start.
pub fn start_moves(app: Arc<App>) {
    tokio::spawn(async move {
        for user in app.users() {
            if let Err(error) = user.reconcile_memory_space().await {
                log::warn!("memories: unable to check the embedding model: {error:#}; user={user}");
            }
        }

        let changed = app.store.moves_changed();
        let mut heal = interval(HEAL_SWEEP);
        heal.set_missed_tick_behavior(MissedTickBehavior::Delay);

        loop {
            run_moves(&app).await;

            tokio::select! {
                _ = changed.notified() => {}
                _ = heal.tick() => heal_all(&app).await,
            }
        }
    });
}

/// Runs every pending move to its end, failure or call-off.
async fn run_moves(app: &Arc<App>) {
    let pending = match app.store.pending_moves().await {
        Ok(pending) => pending,
        Err(error) => {
            log::warn!("memories: unable to read moves: {error:#}");
            return;
        }
    };

    for id in pending {
        if let Some(user) = app.user(&id) {
            move_user(&user).await;
        }
    }
}

async fn move_user(user: &User) {
    let mut moved = 0;
    let mut steps = 0;

    loop {
        match user.move_memories(MOVE_BATCH).await {
            Ok(Moved::Some(count)) => {
                moved += count;
                steps += 1;

                if steps % LOG_EVERY == 0 {
                    log::info!("memories: {moved} embedded with the new model; user={user}");
                }

                sleep(MOVE_PAUSE).await;
            }
            Ok(Moved::Done) => {
                log::info!("memories: move done, {moved} embedded; user={user}");
                user.refresh_index();
                return;
            }
            Ok(Moved::Idle) => return,
            Err(error) => {
                let error = format!("{error:#}");
                log::warn!("memories: move stopped after {moved}: {error}; user={user}");

                if let Err(error) = user.fail_memory_move(&error).await {
                    log::warn!("memories: unable to save the move error: {error:#}; user={user}");
                }

                return;
            }
        }
    }
}

/// Embeds every user's memories that have no vector in the model they are in.
async fn heal_all(app: &Arc<App>) {
    for user in app.users() {
        let mut healed = 0;

        for _ in 0..MAX_HEAL_STEPS {
            match user.heal_memory_vectors(MOVE_BATCH).await {
                Ok(0) => break,
                Ok(count) => healed += count,
                Err(error) => {
                    log::warn!("memories: unable to embed missing vectors: {error:#}; user={user}");
                    break;
                }
            }
        }

        if healed > 0 {
            log::info!("memories: embedded {healed} missing vectors; user={user}");
        }
    }
}
