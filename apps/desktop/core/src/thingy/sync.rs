//! A copy of the user's chats on disk, kept current from the server's
//! update log: on connect the app asks for everything after the last update
//! it holds, then follows the newest update id on the events stream. Opening a chat reads
//! the copy, so it shows at once.

use crate::{
    chat::history::{self, ReplyStep, Turn},
    chat::markdown,
    error::Result,
    events::{CoreEvent, Events},
    state::{LinkState, write},
    thingy::{Field, Thingy},
    writer::Writer,
};
use serde::{Deserialize, Serialize};
use std::{
    cmp::Reverse,
    collections::{BTreeMap, HashMap, HashSet},
    fs,
    io::ErrorKind,
    mem,
    path::{Path, PathBuf},
    sync::{Arc, Mutex, MutexGuard, PoisonError},
    time::Duration,
};
use thingy_proto::{
    ChatInfo, ChatKind, ChatMessage, GetUpdates, MessageBody, Session, SessionMatch, TurnInfo,
    TurnThought, Update, UpdatePage, search::match_snippet,
};
use uuid::Uuid;

/// Sessions a search returns, as many as the server's.
const SEARCH_RESULTS: usize = 30;
/// The pause before following the updates again after they broke off: from
/// the first, doubling up to the last. Short, since the user is at this Mac.
const FIRST_RETRY: Duration = Duration::from_secs(1);
const LAST_RETRY: Duration = Duration::from_secs(2);

/// Whether the local copy of the chats is downloading or catching up with the server.
#[derive(Debug, Default, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum SyncStatus {
    /// Caught up, or not syncing.
    #[default]
    Idle,
    /// First download (or after a reset): `percent` is 0..=100 from cursor against newest.
    Downloading { percent: u8 },
    /// Catching up after already having a local copy.
    Syncing,
}

/// The chats the server has sent, by id, and the last update applied.
pub struct Chats {
    synced: Arc<Mutex<Synced>>,
    /// Writes what `Synced::unsaved` names.
    writer: Writer,
}

/// What the server says about a chat's tool calls beside its messages, by
/// call id. Kept in memory only.
#[derive(Debug, Default, Clone)]
pub struct ToolDetails {
    pub labels: HashMap<String, String>,
    pub arguments: HashMap<String, String>,
}

/// A chat's messages, by id.
type Messages = BTreeMap<i64, ChatMessage>;

#[derive(Default)]
struct Synced {
    /// The copy is worth showing: it was read from disk or caught up once.
    ready: bool,
    /// Read from a copy before `INDEX_VERSION`: shown until the first page,
    /// which replaces it as after a reset.
    outdated: bool,
    /// More pages of updates wait. The mark of a turn that read a shared chat
    /// can be in one of them, apart from its reply.
    behind: bool,
    /// The chats shown meanwhile, to show again with all of the marks.
    shown_behind: HashSet<Uuid>,
    last: i64,
    chats: HashMap<Uuid, ChatInfo>,
    /// Shared with a write under way rather than cloned for it.
    messages: HashMap<Uuid, Arc<Messages>>,
    /// Alerts the user has not replied to: sessions the lists leave out.
    alerts: HashSet<Uuid>,
    details: HashMap<Uuid, ToolDetails>,
    /// Pins the server has not answered yet. They show over what the log
    /// says and are never saved.
    pins: HashMap<Uuid, PendingPin>,
    /// The ticket of the newest pin.
    last_pin: u64,
    /// What the UI shows while the copy downloads or catches up.
    status: SyncStatus,
    /// Counts `clear`, so a page asked for before one is not applied after.
    cleared: u64,
    unsaved: Unsaved,
}

/// What changed since the files were last written.
#[derive(Default)]
struct Unsaved {
    /// The whole copy was dropped, before the other changes here.
    dropped: bool,
    /// The cursor, the chats or the alerts changed.
    index: bool,
    touched: HashSet<Uuid>,
    gone: HashSet<Uuid>,
}

/// A pin, unpin or pin-order change on its way to the server.
struct PendingPin {
    ticket: u64,
    pinned: bool,
    pin_order: Option<i64>,
}

/// Raised when `ChatInfo` gains a field the server may already have set: an
/// older copy is then read again from the start. 1 added `archived`. 2 left
/// out the tool outputs a chat does not draw. 3 added `shared_from` and
/// `newest_only`, with `ChatMessage::copied`. 4 added `TurnInfo::read_shared`.
/// 5 added `ChatInfo::pin_order`.
const INDEX_VERSION: u32 = 5;

/// `index.json`: the cursor and the chats, without their messages.
#[derive(Serialize, Deserialize)]
struct Index {
    /// `INDEX_VERSION` when written.
    #[serde(default)]
    version: u32,
    last: i64,
    chats: Vec<ChatInfo>,
    /// The alerts the lists leave out, kept so a start with no server
    /// does not show them as chats.
    #[serde(default)]
    alerts: Vec<Uuid>,
    /// False while the first sync, or one after a reset, has pages left.
    /// Copies from before this field count as whole.
    #[serde(default = "whole")]
    ready: bool,
    /// As `Synced::behind`.
    #[serde(default)]
    behind: bool,
}

/// The files to write, taken while the copy is held and serialized once it is let go.
struct Files {
    dropped: bool,
    gone: HashSet<Uuid>,
    chats: HashMap<Uuid, Arc<Messages>>,
    index: Option<Index>,
}

impl Files {
    /// What `synced` has not saved, which counts as saved from now on.
    fn take(synced: &mut Synced) -> Self {
        let Unsaved {
            dropped,
            index,
            touched,
            gone,
        } = mem::take(&mut synced.unsaved);
        let chats = touched
            .into_iter()
            .map(|id| (id, synced.messages.get(&id).cloned().unwrap_or_default()))
            .collect();
        let index = index.then(|| Index {
            version: if synced.outdated { 0 } else { INDEX_VERSION },
            last: synced.last,
            chats: synced.chats.values().cloned().collect(),
            alerts: synced.alerts.iter().copied().collect(),
            ready: synced.ready,
            behind: synced.behind,
        });
        Self {
            dropped,
            gone,
            chats,
            index,
        }
    }

    /// Writes them in `dir`, the index last. A crash in between leaves the index
    /// behind, so the next launch asks for the same updates again.
    fn save(&self, dir: &Path) -> anyhow::Result<()> {
        if self.dropped
            && let Err(e) = fs::remove_dir_all(dir)
            && e.kind() != ErrorKind::NotFound
        {
            log::warn!("dropping the chats: {e}");
        }

        let Some(index) = &self.index else {
            return Ok(());
        };
        fs::create_dir_all(dir.join("chats"))?;
        private_dir(dir)?;

        for id in &self.gone {
            let _ = fs::remove_file(chat_file(dir, *id));
        }

        for (id, messages) in &self.chats {
            let messages: Vec<&ChatMessage> = messages.values().collect();
            write(&chat_file(dir, *id), &serde_json::to_vec(&messages)?)?;
        }

        write(&dir.join("index.json"), &serde_json::to_vec(index)?)
    }
}

fn hold(synced: &Mutex<Synced>) -> MutexGuard<'_, Synced> {
    synced.lock().unwrap_or_else(PoisonError::into_inner)
}

fn whole() -> bool {
    true
}

/// The chats a page changed, for the bar to reload.
#[derive(Debug, Default, PartialEq)]
pub struct Changed {
    pub sessions: HashSet<Uuid>,
}

impl Chats {
    /// Reads the copy kept in `dir`. A missing or unreadable one starts
    /// empty and fills from the server.
    pub fn load(dir: PathBuf) -> Self {
        if dir.exists()
            && let Err(e) = private_dir(&dir)
        {
            log::warn!("closing the chats to other users: {e}");
        }

        let mut synced = Synced::default();
        let index = fs::read(dir.join("index.json"))
            .ok()
            .and_then(|bytes| serde_json::from_slice::<Index>(&bytes).ok());
        if let Some(index) = index {
            synced.ready = index.ready;
            synced.behind = index.behind;
            synced.outdated = index.version < INDEX_VERSION;
            synced.last = if synced.outdated { 0 } else { index.last };
            synced.alerts = index.alerts.into_iter().collect();

            for chat in index.chats {
                let messages: Vec<ChatMessage> = fs::read(chat_file(&dir, chat.id))
                    .ok()
                    .and_then(|bytes| serde_json::from_slice(&bytes).ok())
                    .unwrap_or_default();
                synced.messages.insert(
                    chat.id,
                    Arc::new(messages.into_iter().map(|m| (m.id, m)).collect()),
                );
                synced.chats.insert(chat.id, chat);
            }
        }
        let synced = Arc::new(Mutex::new(synced));
        let changed = synced.clone();
        let writer = Writer::start(Duration::ZERO, move || {
            let files = Files::take(&mut hold(&changed));

            if let Err(e) = files.save(&dir) {
                log::warn!("saving chats: {e:#}");
            }
        });
        Self { synced, writer }
    }

    fn synced(&self) -> MutexGuard<'_, Synced> {
        hold(&self.synced)
    }

    /// Returns once every change so far is on disk.
    pub fn flush(&self) {
        self.writer.flush();
    }

    pub fn last(&self) -> i64 {
        self.synced().last
    }

    /// Whether the copy is currently downloading or catching up.
    pub fn sync_status(&self) -> SyncStatus {
        self.synced().status
    }

    /// Updates the sync status and notifies listeners if it changed.
    pub fn set_sync_status(&self, status: SyncStatus, events: &Events) {
        let changed = {
            let mut synced = self.synced();
            let prev = mem::replace(&mut synced.status, status);
            prev != status
        };

        if changed {
            events.send(CoreEvent::SyncStatus(status));
        }
    }

    /// Status for an active catch-up toward `target` update id.
    fn status_for(&self, target: i64) -> SyncStatus {
        let synced = self.synced();

        if !synced.ready || synced.outdated {
            SyncStatus::Downloading {
                percent: sync_progress(synced.last, target),
            }
        } else {
            SyncStatus::Syncing
        }
    }

    /// How often the copy was dropped, for `apply_since`.
    pub fn cleared(&self) -> u64 {
        self.synced().cleared
    }

    /// Applies `page`, whose changes are saved soon after.
    pub fn apply(&self, page: UpdatePage) -> Changed {
        self.apply_to(self.synced(), page)
    }

    /// `apply` for a page asked for when `cleared` read `since`; `None`,
    /// and nothing kept, when the copy was dropped meanwhile.
    pub fn apply_since(&self, since: u64, page: UpdatePage) -> Option<Changed> {
        let synced = self.synced();
        (synced.cleared == since).then(|| self.apply_to(synced, page))
    }

    fn apply_to(&self, mut synced: MutexGuard<'_, Synced>, page: UpdatePage) -> Changed {
        if !page.reset && !synced.outdated && page.last <= synced.last {
            return Changed::default();
        }

        let mut changed = Changed::default();
        let mut touched = HashSet::new();
        let mut gone = HashSet::new();

        if page.reset || mem::take(&mut synced.outdated) {
            for (id, chat) in synced.chats.drain() {
                changed.note(&chat);
                gone.insert(id);
            }

            synced.messages.clear();
            synced.details.clear();
            synced.ready = false;
        }

        for update in page.updates {
            match update {
                Update::Message {
                    chat_id, message, ..
                } => {
                    let messages = synced.messages.entry(chat_id).or_default();
                    Arc::make_mut(messages).insert(message.id, message);
                    touched.insert(chat_id);
                }
                Update::Deleted {
                    chat_id,
                    message_id,
                    ..
                } => {
                    if let Some(messages) = synced.messages.get_mut(&chat_id) {
                        Arc::make_mut(messages).remove(&message_id);
                    }

                    touched.insert(chat_id);
                }
                Update::Chat { chat, .. } => {
                    touched.insert(chat.id);
                    gone.remove(&chat.id);
                    synced.chats.insert(chat.id, chat);
                }
                Update::ChatDeleted { chat_id, .. } => {
                    if let Some(chat) = synced.chats.remove(&chat_id) {
                        changed.note(&chat);
                    }

                    synced.messages.remove(&chat_id);
                    synced.details.remove(&chat_id);
                    touched.remove(&chat_id);
                    gone.insert(chat_id);
                }
            }
        }

        for id in &touched {
            if let Some(chat) = synced.chats.get(id) {
                changed.note(chat);
            }
        }

        synced.last = page.last;
        synced.behind = page.more;

        if !page.more {
            synced.ready = true;
            changed.sessions.extend(mem::take(&mut synced.shown_behind));
        }

        let unsaved = &mut synced.unsaved;
        unsaved.index = true;
        unsaved.touched.retain(|id| !gone.contains(id));
        unsaved.touched.extend(touched);
        unsaved.gone.extend(gone);
        drop(synced);
        self.writer.soon();

        changed
    }

    /// Drops the copy, when this computer leaves the account or moves to
    /// another server. Its files are gone when this returns.
    pub fn clear(&self) {
        {
            let mut synced = self.synced();
            *synced = Synced {
                cleared: synced.cleared + 1,
                unsaved: Unsaved {
                    dropped: true,
                    ..Unsaved::default()
                },
                ..Synced::default()
            };
        }
        self.writer.flush();
    }

    /// Whether chat `id` has tool calls from a server that sends their labels
    /// and arguments apart.
    pub fn lacks_tool_details(&self, id: Uuid) -> bool {
        self.synced().messages.get(&id).is_some_and(|messages| {
            messages
                .values()
                .any(|message| matches!(message.body, MessageBody::Tool { .. }))
        })
    }

    /// The tool details last fetched for chat `id`.
    pub fn tool_details(&self, id: Uuid) -> ToolDetails {
        self.synced().details.get(&id).cloned().unwrap_or_default()
    }

    /// Adds `fetched` to what is kept for chat `id`, and says whether that
    /// held anything new. A fetch that failed is empty and takes nothing away.
    pub fn keep_tool_details(&self, id: Uuid, fetched: ToolDetails) -> bool {
        let mut synced = self.synced();

        if !synced.chats.contains_key(&id) {
            return false;
        }

        let kept = synced.details.entry(id).or_default();
        let labels = merge(&mut kept.labels, fetched.labels);
        let arguments = merge(&mut kept.arguments, fetched.arguments);
        labels || arguments
    }

    /// Takes a chat out of the copy, after deleting or leaving it here,
    /// so the list does not show it until the log says so.
    pub fn forget(&self, id: Uuid) {
        let mut synced = self.synced();
        synced.chats.remove(&id);
        synced.messages.remove(&id);
        synced.details.remove(&id);
    }

    /// Marks a chat archived or not ahead of the log, after doing so here.
    pub fn set_archived(&self, id: Uuid, archived: bool) {
        if let Some(chat) = self.synced().chats.get_mut(&id) {
            chat.archived = archived;
        }
    }

    /// Shows a chat pinned or not while the server is asked. The ticket
    /// returned goes to `settle_pin` with the answer.
    pub fn start_pin(&self, id: Uuid, pinned: bool) -> u64 {
        let mut synced = self.synced();
        synced.last_pin += 1;
        let ticket = synced.last_pin;
        let pin_order = if pinned {
            let existing = synced
                .chats
                .get(&id)
                .filter(|chat| synced.pinned(chat))
                .and_then(|chat| synced.pin_order(chat));
            Some(existing.unwrap_or_else(|| synced.next_pin_order(id)))
        } else {
            None
        };
        synced.pins.insert(
            id,
            PendingPin {
                ticket,
                pinned,
                pin_order,
            },
        );
        ticket
    }

    /// Ends the pin `ticket` started: keeps `saved`, the state the server
    /// took, or goes back to the log's on `None`. A newer pin still shows.
    pub fn settle_pin(&self, id: Uuid, ticket: u64, saved: Option<bool>) {
        let mut synced = self.synced();
        let pending_order = synced
            .pins
            .get(&id)
            .filter(|pin| pin.ticket == ticket)
            .and_then(|pin| pin.pin_order);

        if let Some(pinned) = saved
            && let Some(chat) = synced.chats.get_mut(&id)
        {
            chat.pinned = pinned;
            chat.pin_order = if pinned {
                pending_order.or(chat.pin_order)
            } else {
                None
            };
        }

        if synced.pins.get(&id).is_some_and(|pin| pin.ticket == ticket) {
            synced.pins.remove(&id);
        }
    }

    /// Shows pinned chats in `ids` order while the server is asked.
    pub fn start_pin_order(&self, ids: &[Uuid]) -> u64 {
        let mut synced = self.synced();
        synced.last_pin += 1;
        let ticket = synced.last_pin;

        let mut pinned: Vec<(Uuid, Option<i64>)> = synced
            .chats
            .values()
            .filter(|chat| matches!(chat.kind, ChatKind::Session {}) && synced.pinned(chat))
            .map(|chat| (chat.id, synced.pin_order(chat)))
            .collect();
        pinned.sort_by_key(|(id, order)| (order.is_none(), *order, *id));

        let known: HashSet<Uuid> = pinned.iter().map(|(id, _)| *id).collect();
        let mut ordered = Vec::with_capacity(pinned.len());
        let mut seen = HashSet::with_capacity(pinned.len());

        for id in ids {
            if known.contains(id) && seen.insert(*id) {
                ordered.push(*id);
            }
        }

        for (id, _) in pinned {
            if seen.insert(id) {
                ordered.push(id);
            }
        }

        for (index, id) in ordered.into_iter().enumerate() {
            let order = i64::try_from(index + 1).expect("pinned chat count fits i64");
            synced.pins.insert(
                id,
                PendingPin {
                    ticket,
                    pinned: true,
                    pin_order: Some(order),
                },
            );
        }

        ticket
    }

    /// Ends the reorder `ticket` started: writes the order when `saved`, or
    /// drops it so the log's order shows again.
    pub fn settle_pin_order(&self, ticket: u64, saved: bool) {
        let mut synced = self.synced();
        let settled: Vec<(Uuid, Option<i64>)> = synced
            .pins
            .iter()
            .filter(|(_, pin)| pin.ticket == ticket)
            .map(|(id, pin)| (*id, pin.pin_order))
            .collect();

        for (id, pin_order) in settled {
            if saved && let Some(chat) = synced.chats.get_mut(&id) {
                chat.pinned = true;
                chat.pin_order = pin_order;
            }

            synced.pins.remove(&id);
        }
    }

    /// Marks a chat read or unread ahead of the log, after doing so on the server.
    pub fn set_unread(&self, id: Uuid, unread: bool) {
        if let Some(chat) = self.synced().chats.get_mut(&id) {
            chat.unread = unread;
        }
    }

    /// Leaves `alerts`, the sessions the assistant started on its own that
    /// the user has not replied to, out of `sessions` and `search`. Says
    /// whether that changed what those show.
    pub fn hide_alerts(&self, alerts: HashSet<Uuid>) -> bool {
        let mut synced = self.synced();

        if synced.alerts == alerts {
            return false;
        }

        synced.alerts = alerts;

        if synced.ready {
            synced.unsaved.index = true;
            drop(synced);
            self.writer.soon();
        }

        true
    }

    /// Whether `id` is an alert the lists leave out.
    pub fn hides(&self, id: Uuid) -> bool {
        self.synced().alerts.contains(&id)
    }

    /// Whether another person shared chat `id` with the user, also when the copy cannot tell yet.
    pub fn is_shared(&self, id: Uuid) -> bool {
        let synced = self.synced();
        let chat = synced.chats.get(&id);
        !synced.ready || chat.is_some_and(|chat| chat.shared_from.is_some())
    }

    /// The sessions, pinned first in their fixed order then newest, or `None`
    /// before the copy is worth showing.
    pub fn sessions(&self) -> Option<Vec<Session>> {
        let synced = self.synced();

        if !synced.ready {
            return None;
        }

        let mut sessions: Vec<Session> = synced
            .chats
            .values()
            .filter(|chat| matches!(chat.kind, ChatKind::Session {}))
            .filter(|chat| !synced.alerts.contains(&chat.id))
            .map(|chat| synced.session(chat))
            .collect();
        sessions.sort_by(|a, b| {
            b.pinned.cmp(&a.pinned).then_with(|| {
                if a.pinned {
                    (a.pin_order.is_none(), a.pin_order, &a.id).cmp(&(
                        b.pin_order.is_none(),
                        b.pin_order,
                        &b.id,
                    ))
                } else {
                    (Reverse(a.updated_at), &a.id).cmp(&(Reverse(b.updated_at), &b.id))
                }
            })
        });
        Some(sessions)
    }

    /// The sessions where the user or Thingy wrote `query`, newest first,
    /// each with the latest message that holds it, or `None` before the
    /// copy is worth showing.
    pub fn search(&self, query: &str) -> Option<Vec<SessionMatch>> {
        let synced = self.synced();

        if !synced.ready {
            return None;
        }

        let query = query.trim();

        if query.chars().count() < 2 {
            return Some(Vec::new());
        }

        let mut found: Vec<SessionMatch> = synced
            .chats
            .values()
            .filter(|chat| matches!(chat.kind, ChatKind::Session {}))
            .filter(|chat| !synced.alerts.contains(&chat.id))
            .filter_map(|chat| {
                let messages = synced.messages.get(&chat.id)?;
                let mut snippets = Vec::new();
                let mut from_user = true;
                for term in query.split_whitespace() {
                    let (snippet, user) =
                        messages
                            .values()
                            .rev()
                            .find_map(|message| match &message.body {
                                MessageBody::User { content, .. } => {
                                    Some((match_snippet(content, term)?, !message.copied))
                                }
                                MessageBody::Assistant { content } => {
                                    Some((match_snippet(content, term)?, false))
                                }
                                _ => None,
                            })?;
                    from_user &= user;
                    if !snippets.contains(&snippet) {
                        snippets.push(snippet);
                    }
                }
                let snippet = snippets.join(" · ");
                Some(SessionMatch {
                    session: synced.session(chat),
                    snippet,
                    from_user,
                })
            })
            .collect();
        found.sort_by_key(|found| Reverse(found.session.updated_at));
        found.truncate(SEARCH_RESULTS);
        Some(found)
    }

    /// Session `id`'s turns, or `None` when the copy does not have it.
    pub fn session(&self, id: Uuid) -> Option<Vec<Turn>> {
        let mut synced = self.synced();
        let chat = synced.chats.get(&id)?;

        if !synced.ready || !matches!(chat.kind, ChatKind::Session {}) {
            return None;
        }

        let unsure = synced.outdated || synced.behind;
        let turns = turns(synced.messages.get(&id)?.values(), unsure);

        if synced.behind {
            synced.shown_behind.insert(id);
        }

        Some(turns)
    }
}

impl Synced {
    /// Whether `chat` shows pinned: as last asked here, else as the log says.
    fn pinned(&self, chat: &ChatInfo) -> bool {
        self.pins
            .get(&chat.id)
            .map_or(chat.pinned, |pin| pin.pinned)
    }

    /// `chat`'s place among pinned chats: as last asked here, else as the log says.
    fn pin_order(&self, chat: &ChatInfo) -> Option<i64> {
        self.pins
            .get(&chat.id)
            .map_or(chat.pin_order, |pin| pin.pin_order)
    }

    /// The place a newly pinned chat gets, after any existing pinned ones.
    fn next_pin_order(&self, exclude: Uuid) -> i64 {
        let mut max_order = 0i64;
        let mut count = 0i64;

        for chat in self.chats.values() {
            if chat.id != exclude && matches!(chat.kind, ChatKind::Session {}) && self.pinned(chat)
            {
                count += 1;

                if let Some(order) = self.pin_order(chat) {
                    max_order = max_order.max(order);
                }
            }
        }

        max_order.max(count) + 1
    }

    /// `chat` as the lists show it.
    fn session(&self, chat: &ChatInfo) -> Session {
        Session {
            id: chat.id.to_string(),
            title: chat.title.clone(),
            pinned: self.pinned(chat),
            updated_at: self.latest(chat.id),
            bot_id: chat.bot_id.clone(),
            archived: chat.archived,
            unread: chat.unread,
            shared_from: chat.shared_from.clone(),
            newest_only: chat.newest_only,
            pin_order: self.pin_order(chat),
        }
    }

    /// When chat `id` last had a message, in milliseconds.
    fn latest(&self, id: Uuid) -> i64 {
        self.messages
            .get(&id)
            .and_then(|m| m.values().map(|m| m.timestamp).max())
            .unwrap_or(0)
    }
}

impl Changed {
    fn note(&mut self, chat: &ChatInfo) {
        if matches!(chat.kind, ChatKind::Session {}) {
            self.sessions.insert(chat.id);
        }
    }
}

/// Adds `new` to `kept`; true when an entry was not there as it is now.
fn merge(kept: &mut HashMap<String, String>, new: HashMap<String, String>) -> bool {
    let mut changed = false;

    for (key, value) in new {
        if kept.get(&key) != Some(&value) {
            kept.insert(key, value);
            changed = true;
        }
    }

    changed
}

/// Leaves `dir` to this user alone, as it holds the chats.
fn private_dir(dir: &Path) -> std::io::Result<()> {
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        fs::set_permissions(dir, fs::Permissions::from_mode(0o700))?;
    }

    // Windows keeps the app's data folder to its user already.
    #[cfg(not(unix))]
    let _ = dir;

    Ok(())
}

fn chat_file(dir: &Path, id: Uuid) -> PathBuf {
    dir.join("chats").join(format!("{id}.json"))
}

/// A session's messages as the bar draws them: each turn's text, tool steps
/// and thinking go in order on one reply, with its suggested replies, and a
/// waiting approval follows its turn. A step from another turn than the open
/// one, such as a routine's notice with no turn, closes it, so the turn
/// before keeps its own steps. A copy that is `unsure` cannot say which turns
/// read a chat that another person shared, so each may have.
fn turns<'a>(
    messages: impl IntoIterator<Item = &'a ChatMessage, IntoIter: Clone>,
    unsure: bool,
) -> Vec<Turn> {
    let messages = messages.into_iter();
    let readers = Readers::new(messages.clone(), unsure);
    let mut out = Vec::new();
    let mut open = OpenTurn::default();

    for message in messages {
        let opens = matches!(
            message.body,
            MessageBody::User { .. } | MessageBody::Scheduled { .. }
        );
        if !opens && message.turn_id != open.id {
            open.finish(&mut out);
            open.id = message.turn_id;
        }
        match &message.body {
            MessageBody::User {
                content,
                images,
                turn,
            } => {
                // Only the prompt that started a run records its model: one
                // without was sent into the turn before, which it cut short.
                open.steered = turn.model.is_empty();
                open.finish(&mut out);
                open.start(message.turn_id, turn);
                out.push(Turn::User {
                    text: content.clone(),
                    html: markdown::prompt_html(content),
                    at: message.timestamp,
                    images: images.clone(),
                    model: turn.model.clone(),
                    thinking: turn
                        .auto
                        .as_ref()
                        .map(|pick| pick.thinking.to_string())
                        .unwrap_or_default(),
                    copied: message.copied,
                    mentions: message.mentions.clone(),
                });
            }
            MessageBody::Scheduled { label, turn } => {
                open.finish(&mut out);
                open.start(message.turn_id, turn);
                out.push(Turn::Scheduled {
                    label: label.clone(),
                });
            }
            MessageBody::Assistant { content } => {
                open.read_shared = readers.has(message.turn_id);

                if !content.trim().is_empty() {
                    open.reply_at = Some(message.timestamp);
                }

                open.copied |= message.copied;
                open.posted |= message.posted;
                open.think_before(message.id);
                open.steps.push(ReplyStep::Text {
                    html: history::reply_html(content, message.copied),
                    text: content.clone(),
                });
            }
            MessageBody::Tool { name, output, .. }
            | MessageBody::ToolStep {
                name,
                output: Some(output),
                ..
            } if name == history::SUGGEST_REPLIES => {
                open.think_before(message.id);
                if let Some(replies) = history::suggested_replies(output) {
                    open.replies = replies;
                }
            }
            MessageBody::Tool {
                call_id,
                name,
                output,
                success,
            } => {
                open.think_before(message.id);
                open.steps.push(ReplyStep::Tool(Box::new(history::tool_step(
                    name, call_id, output, *success,
                ))));
            }
            MessageBody::ToolStep {
                call_id,
                name,
                success,
                label,
                arguments,
                output,
            } => {
                open.think_before(message.id);
                open.steps.push(ReplyStep::Tool(Box::new(history::slim_step(
                    message.id,
                    name,
                    call_id,
                    *success,
                    label,
                    arguments,
                    output.as_deref(),
                ))));
            }
            MessageBody::Approval { query_id, approval } => {
                open.approvals.push(Turn::Approval {
                    query_id: query_id.clone(),
                    app: approval.app.clone(),
                    action: approval.action.clone(),
                    fields: approval.fields.iter().cloned().map(Field::from).collect(),
                    arguments: approval.arguments.clone(),
                });
            }
            MessageBody::Member { .. } | MessageBody::Thingy { .. } => {}
        }
    }

    open.finish(&mut out);
    out
}

/// The turns that read a chat that another person shared, by the message that
/// opened each: only that one says so.
struct Readers {
    openers: HashMap<i64, bool>,
    /// A step whose turn is not known here counts as one of them.
    unknown: bool,
}

impl Readers {
    fn new<'a>(messages: impl Iterator<Item = &'a ChatMessage>, unsure: bool) -> Self {
        let openers: HashMap<i64, bool> = messages
            .filter_map(|message| match &message.body {
                MessageBody::User { turn, .. } | MessageBody::Scheduled { turn, .. } => {
                    let id = message.turn_id.unwrap_or(message.id);
                    Some((id, turn.read_shared || unsure))
                }
                _ => None,
            })
            .collect();
        let unknown = unsure || openers.values().any(|read| *read);
        Self { openers, unknown }
    }

    fn has(&self, turn: Option<i64>) -> bool {
        turn.and_then(|turn| self.openers.get(&turn).copied())
            .unwrap_or(self.unknown)
    }
}

#[derive(Default)]
struct OpenTurn {
    /// The message that opened the turn, `None` for steps outside any turn.
    id: Option<i64>,
    reply_at: Option<i64>,
    steps: Vec<ReplyStep>,
    /// The turn's thinking not placed yet, each before the message it names.
    thoughts: Vec<TurnThought>,
    replies: Vec<String>,
    approvals: Vec<Turn>,
    /// The model that answered, from the message that opened the turn.
    model: String,
    /// A prompt was sent into the turn before its reply came.
    steered: bool,
    /// Its reply came with a chat another person shared.
    copied: bool,
    /// A webhook posted it.
    posted: bool,
    /// Its reply can hold text of a chat that another person shared.
    read_shared: bool,
}

impl OpenTurn {
    /// Opens the turn of message `id`. A turn saved before the server placed
    /// its thinking shows it all first.
    fn start(&mut self, id: Option<i64>, turn: &TurnInfo) {
        self.id = id;
        self.model = turn.model.clone();
        self.thoughts = turn.thoughts.clone();

        if turn.thoughts.is_empty() && !turn.reasoning.trim().is_empty() {
            self.steps.push(ReplyStep::Thinking {
                text: turn.reasoning.clone(),
            });
        }
    }

    /// Places the thinking that came right before message `id`.
    fn think_before(&mut self, id: i64) {
        let (now, later) = mem::take(&mut self.thoughts)
            .into_iter()
            .partition(|thought| thought.before == id);
        self.thoughts = later;
        self.think(now);
    }

    fn think(&mut self, thoughts: Vec<TurnThought>) {
        self.steps.extend(
            thoughts
                .into_iter()
                .filter(|thought| !thought.text.trim().is_empty())
                .map(|thought| ReplyStep::Thinking { text: thought.text }),
        );
    }

    fn finish(&mut self, out: &mut Vec<Turn>) {
        // What came after every message, or before one gone since.
        let rest = mem::take(&mut self.thoughts);
        self.think(rest);
        let mut turn = mem::take(self);
        // Another person's text can end as the note of a stopped turn does.
        // A posted text can too.
        let written = turn.copied || turn.posted;
        let cut_short = !written && (turn.steered || history::cut_short(&turn.steps));
        let stopped = if written {
            None
        } else {
            history::take_stopped(&mut turn.steps)
        };

        if !turn.steps.is_empty() || !turn.replies.is_empty() || stopped.is_some() {
            out.push(Turn::Assistant {
                at: turn.reply_at,
                cut_short,
                stopped,
                steps: turn.steps,
                replies: turn.replies,
                model: turn.model,
                copied: turn.copied,
                posted: turn.posted,
                read_shared: turn.read_shared,
            });
        }

        out.extend(turn.approvals);
    }
}

/// Percentage (0..=99) of `cursor` toward `target` while more pages remain.
fn sync_progress(cursor: i64, target: i64) -> u8 {
    if target <= 0 || cursor <= 0 {
        return 0;
    }

    let ratio = (cursor.min(target) as u128 * 100) / (target as u128);
    ratio.min(99) as u8
}

/// Keeps the copy current for the app's life: catches up whenever the
/// server says its log moved, and tells the windows which chats changed.
pub async fn follow(thingy: Arc<Thingy>) {
    let mut wait = FIRST_RETRY;

    loop {
        if thingy.link_state() != LinkState::Linked {
            thingy
                .chats()
                .set_sync_status(SyncStatus::Idle, thingy.events());
            thingy.until_linked().await;
            continue;
        }

        if let Err(e) = follow_once(&thingy).await {
            log::info!("following chat updates: {e}");
        }

        tokio::time::sleep(wait).await;
        wait = (wait * 2).min(LAST_RETRY);
    }
}

async fn follow_once(thingy: &Thingy) -> Result<()> {
    // The lists must leave the alerts out from the first chat they show.
    thingy.refresh_alerts().await;
    let mut newest = thingy.watch_updates().await?;
    // Ends once the stream is no longer followed, as after a sign-out.
    while newest.changed().await.is_ok() {
        let last = *newest.borrow_and_update();

        match last {
            Some(last) if last != thingy.chats().last() => catch_up(thingy, last, &newest).await?,
            Some(_) => {
                thingy
                    .chats()
                    .set_sync_status(SyncStatus::Idle, thingy.events());
            }
            None => return Ok(()),
        }
    }

    Ok(())
}

/// Asks for pages until the copy holds every update, then says the chats
/// changed when a session did.
async fn catch_up(
    thingy: &Thingy,
    mut target: i64,
    newest: &tokio::sync::watch::Receiver<Option<i64>>,
) -> Result<()> {
    let mut sessions_changed = false;
    let mut alert_changed = false;
    thingy
        .chats()
        .set_sync_status(thingy.chats().status_for(target), thingy.events());

    loop {
        let since = thingy.chats().cleared();
        let after = thingy.chats().last();
        let page = thingy.call(GetUpdates { after, slim: true }).await?;
        let more = page.more;
        let Some(changed) = thingy.chats().apply_since(since, page) else {
            thingy
                .chats()
                .set_sync_status(SyncStatus::Idle, thingy.events());
            return Ok(());
        };

        for id in changed.sessions {
            sessions_changed = true;
            // A reply from another device makes an alert a chat.
            alert_changed |= thingy.chats().hides(id);
            thingy.events().send(CoreEvent::SessionsChanged(Some(id)));
        }

        if !more {
            thingy
                .chats()
                .set_sync_status(SyncStatus::Idle, thingy.events());

            if alert_changed {
                thingy.refresh_alerts().await;
            }

            if sessions_changed {
                thingy.events().send(CoreEvent::ChatsSynced);
            }

            return Ok(());
        }

        target = newest
            .borrow()
            .unwrap_or(target)
            .max(target)
            .max(thingy.chats().last());
        thingy
            .chats()
            .set_sync_status(thingy.chats().status_for(target), thingy.events());
    }
}

#[cfg(test)]
#[path = "../tests/thingy_sync.rs"]
mod tests;

impl Thingy {
    /// Pulls pending chat updates immediately so a newly saved direct edit is in the local copy.
    pub async fn sync_now(&self) {
        for _ in 0..8 {
            let since = self.chats().cleared();
            let after = self.chats().last();
            let Ok(page) = self.call(GetUpdates { after, slim: true }).await else {
                return;
            };
            let more = page.more;
            let Some(changed) = self.chats().apply_since(since, page) else {
                return;
            };

            for id in changed.sessions {
                self.events().send(CoreEvent::SessionsChanged(Some(id)));
            }

            if !more {
                self.events().send(CoreEvent::ChatsSynced);
                return;
            }
        }
    }
}
