//! What the palette searches. `follow` reads it for the app's whole life,
//! each source apart so a slow one holds up none of the rest, and rebuilds
//! the index on each answer. The server's lists are saved in the views file,
//! so a new launch finds them before the server answers.

use super::index::build_index;
use crate::{
    center::view_cache::{View, ViewCache, cache_view},
    error::section,
    events::{CoreEvent, Events},
    state::LinkState,
    thingy::Thingy,
};
use serde::{Deserialize, Serialize};
use std::{
    sync::{Arc, Mutex, MutexGuard, PoisonError},
    time::Duration,
};
use thingy_proto::{Cron, ListCrons, ListMemories, Memory, Session};
use tokio::{join, select, sync::Notify, time::sleep};

/// The lists are read again this often, and whenever the palette opens.
const READ_EVERY: Duration = Duration::from_secs(300);
/// The least time between two reads of the lists, however often it opens.
const READ_GAP: Duration = Duration::from_secs(10);
/// The least time between two reads of the chats, while one is busy.
const CHATS_GAP: Duration = Duration::from_secs(2);
/// The lists the index is built from. A list stays `None` until it was read
/// once; after that the last answer stays when a read fails.
#[derive(Default, Serialize, Deserialize)]
pub struct PaletteLists {
    pub(super) memories: Option<Vec<Memory>>,
    pub(super) routines: Option<Vec<Cron>>,
    /// From the local copy of the chats, which has its own file.
    #[serde(skip)]
    pub(super) chats: Option<Vec<Session>>,
    /// Set while the app has no subscription: the index leaves out what is the assistant's.
    #[serde(skip)]
    pub(super) without_subscription: bool,
}

struct Held {
    lists: PaletteLists,
    /// The index as JSON, as the windows read it.
    index: String,
}

/// The lists and their index.
pub struct PaletteCache {
    held: Mutex<Held>,
    /// Where the lists are kept for the next launch.
    views: Arc<ViewCache>,
    /// Where the windows hear that the index changed.
    events: Events,
    read_lists: Notify,
    read_chats: Notify,
}

fn index_json(lists: &PaletteLists) -> anyhow::Result<String> {
    Ok(serde_json::to_string(&build_index(lists))?)
}

impl PaletteCache {
    /// Starts from the lists saved in `views`, if it holds them. With no
    /// `server`, the index leaves out what is the assistant's.
    pub fn load(views: Arc<ViewCache>, events: Events, server: bool) -> anyhow::Result<Self> {
        let mut lists: PaletteLists = match views.get(View::Palette).map(serde_json::from_value) {
            Some(Ok(lists)) => lists,
            Some(Err(e)) => {
                // Only a head start: the server's lists replace it.
                log::info!("the saved palette lists do not parse: {e}");
                PaletteLists::default()
            }
            None => PaletteLists::default(),
        };
        lists.without_subscription = !server;
        let index = index_json(&lists)?;
        Ok(Self {
            held: Mutex::new(Held { lists, index }),
            views,
            events,
            read_lists: Notify::new(),
            read_chats: Notify::new(),
        })
    }

    fn held(&self) -> MutexGuard<'_, Held> {
        self.held.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// The chats in the local copy changed: read them for the index, soon.
    pub fn chats_changed(&self) {
        self.read_chats.notify_one();
    }

    /// Signing in or out changed what the server lists: read everything again, soon.
    pub fn link_changed(&self) {
        self.read_lists.notify_one();
        self.read_chats.notify_one();
    }

    /// Changes the lists and rebuilds the index. The windows hear of it only
    /// when the index came out different.
    fn update(&self, change: impl FnOnce(&mut PaletteLists)) {
        let changed = {
            let mut held = self.held();
            change(&mut held.lists);
            cache_view(&self.views, View::Palette, &held.lists);

            match index_json(&held.lists) {
                Ok(index) if index != held.index => {
                    held.index = index;
                    true
                }
                Ok(_) => false,
                Err(e) => {
                    log::warn!("writing the palette's index: {e}");
                    false
                }
            }
        };

        if changed {
            self.events.send(CoreEvent::PaletteChanged);
        }
    }

    /// The index as JSON, as the windows read it.
    pub fn index(&self) -> String {
        self.held().index.clone()
    }

    /// The palette opened: read the lists again, without anyone waiting for it.
    pub fn refresh(&self) {
        self.read_lists.notify_one();
    }
}

/// Keeps `cache`'s index current for the app's life.
pub async fn follow(cache: Arc<PaletteCache>, thingy: Arc<Thingy>) {
    join!(follow_lists(&cache, &thingy), follow_chats(&cache, &thingy));
}

async fn follow_lists(cache: &PaletteCache, thingy: &Arc<Thingy>) {
    loop {
        let without = thingy.link_state() != LinkState::Linked;
        cache.update(|lists| lists.without_subscription = without);
        read_server_lists(cache, thingy).await;
        sleep(READ_GAP).await;
        select! {
            () = sleep(READ_EVERY) => {}
            () = cache.read_lists.notified() => {}
        }
    }
}

async fn follow_chats(cache: &PaletteCache, thingy: &Arc<Thingy>) {
    loop {
        // Walks every chat's messages, so off the async workers.
        let reader = Arc::clone(thingy);
        let copy = tokio::task::spawn_blocking(move || reader.chats().sessions()).await;
        let chats = match copy {
            // The chats are the assistant's: none without a subscription.
            Ok(_) if thingy.link_state() != LinkState::Linked => Some(Vec::new()),
            Ok(Some(chats)) => Some(chats),
            Ok(None) if thingy.link_state() == LinkState::Linked => {
                section("chats", thingy.sessions().await)
            }
            Ok(None) => None,
            Err(e) => {
                log::warn!("reading the chats for the palette: {e}");
                None
            }
        };
        if chats.is_some() {
            cache.update(|lists| lists.chats = chats);
        }
        sleep(CHATS_GAP).await;
        cache.read_chats.notified().await;
    }
}

async fn read_server_lists(cache: &PaletteCache, thingy: &Thingy) {
    if thingy.link_state() != LinkState::Linked {
        return;
    }

    let (memories, routines) = join!(thingy.call(ListMemories {}), thingy.call(ListCrons {}));
    let memories = section("memories", memories);
    let routines = section("routines", routines);
    cache.update(|lists| {
        lists.memories = memories.or(lists.memories.take());
        lists.routines = routines.or(lists.routines.take());
    });
}

#[cfg(test)]
#[path = "../tests/palette_lists.rs"]
mod tests;
