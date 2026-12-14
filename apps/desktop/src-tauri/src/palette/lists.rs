//! What the palette searches. `follow` reads it for the app's whole life,
//! each source apart so a slow one holds up none of the rest, and rebuilds
//! the index on each answer. The server's lists are saved in the views file,
//! so a new launch finds them before the server answers.

use super::index::build_index;
use crate::{
    center::view_cache::{View, ViewCache, cache_view},
    error::section,
    thingy::{Thingy, state::LinkState},
};
use serde::{Deserialize, Serialize};
use std::{
    sync::{Arc, Mutex, MutexGuard, PoisonError},
    time::Duration,
};
use tauri::{AppHandle, Emitter, Manager, State, ipc::Response};
use thingy_proto::{Cron, ListCrons, ListMemories, Memory, Session};
use tokio::{join, select, sync::Notify, time::sleep};

/// Tells the windows to read the index again.
const PALETTE_CHANGED: &str = "palette-changed";
/// The lists are read again this often, and whenever the palette opens.
const READ_EVERY: Duration = Duration::from_secs(300);
/// The least time between two reads of the lists, however often it opens.
const READ_GAP: Duration = Duration::from_secs(10);
/// The least time between two reads of the chats, while one is busy.
const CHATS_GAP: Duration = Duration::from_secs(2);
/// The lists the index is built from. A list stays `None` until it was read
/// once; after that the last answer stays when a read fails.
#[derive(Default, Serialize, Deserialize)]
pub(crate) struct PaletteLists {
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
pub(crate) struct PaletteCache {
    held: Mutex<Held>,
    read_lists: Notify,
    read_chats: Notify,
}

fn index_json(lists: &PaletteLists) -> anyhow::Result<String> {
    Ok(serde_json::to_string(&build_index(lists))?)
}

impl PaletteCache {
    /// Starts from the lists saved in `views`, if it holds them.
    pub(crate) fn load(views: &ViewCache) -> anyhow::Result<Self> {
        let mut lists: PaletteLists = match views.get(View::Palette).map(serde_json::from_value) {
            Some(Ok(lists)) => lists,
            Some(Err(e)) => {
                // Only a head start: the server's lists replace it.
                log::info!("the saved palette lists do not parse: {e}");
                PaletteLists::default()
            }
            None => PaletteLists::default(),
        };
        lists.without_subscription = !crate::thingy::SERVER_ENABLED;
        let index = index_json(&lists)?;
        Ok(Self {
            held: Mutex::new(Held { lists, index }),
            read_lists: Notify::new(),
            read_chats: Notify::new(),
        })
    }

    fn held(&self) -> MutexGuard<'_, Held> {
        self.held.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// The chats in the local copy changed: read them for the index, soon.
    pub(crate) fn chats_changed(&self) {
        self.read_chats.notify_one();
    }

    /// Signing in or out changed what the server lists: read everything again, soon.
    pub(crate) fn link_changed(&self) {
        self.read_lists.notify_one();
        self.read_chats.notify_one();
    }

    /// Changes the lists and rebuilds the index. The windows hear of it only
    /// when the index came out different.
    fn update(&self, app: &AppHandle, change: impl FnOnce(&mut PaletteLists)) {
        let changed = {
            let mut held = self.held();
            change(&mut held.lists);
            cache_view(&app.state::<Arc<ViewCache>>(), View::Palette, &held.lists);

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

        if changed && let Err(e) = app.emit(PALETTE_CHANGED, ()) {
            log::warn!("telling the windows the palette changed: {e}");
        }
    }
}

/// The index as JSON.
#[tauri::command]
pub fn center_palette_index(cache: State<'_, PaletteCache>) -> Response {
    Response::new(cache.held().index.clone())
}

/// The palette opened: read the lists again, without anyone waiting for it.
#[tauri::command]
pub fn center_palette_refresh(cache: State<'_, PaletteCache>) {
    cache.read_lists.notify_one();
}

/// Keeps the index current for the app's life.
pub(crate) async fn follow(app: AppHandle, thingy: Arc<Thingy>) {
    join!(follow_lists(&app, &thingy), follow_chats(&app, &thingy));
}

async fn follow_lists(app: &AppHandle, thingy: &Arc<Thingy>) {
    let cache = app.state::<PaletteCache>();

    loop {
        let without = thingy.link_state() != LinkState::Linked;
        cache.update(app, |lists| lists.without_subscription = without);
        read_server_lists(app, thingy).await;
        sleep(READ_GAP).await;
        select! {
            () = sleep(READ_EVERY) => {}
            () = cache.read_lists.notified() => {}
        }
    }
}

async fn follow_chats(app: &AppHandle, thingy: &Arc<Thingy>) {
    let cache = app.state::<PaletteCache>();

    loop {
        // Walks every chat's messages, so off the async workers.
        let reader = Arc::clone(thingy);
        let copy = tauri::async_runtime::spawn_blocking(move || reader.chats().sessions()).await;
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
            cache.update(app, |lists| lists.chats = chats);
        }
        sleep(CHATS_GAP).await;
        cache.read_chats.notified().await;
    }
}

async fn read_server_lists(app: &AppHandle, thingy: &Thingy) {
    if thingy.link_state() != LinkState::Linked {
        return;
    }

    let (memories, routines) = join!(thingy.call(ListMemories {}), thingy.call(ListCrons {}));
    let memories = section("memories", memories);
    let routines = section("routines", routines);
    app.state::<PaletteCache>().update(app, |lists| {
        lists.memories = memories.or(lists.memories.take());
        lists.routines = routines.or(lists.routines.take());
    });
}

#[cfg(test)]
#[path = "../tests/palette_lists.rs"]
mod tests;
