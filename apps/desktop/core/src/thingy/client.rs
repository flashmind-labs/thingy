//! `Thingy`: the server's client, made once and reached over HTTPS or iroh
//! when a call needs it, its events stream while linked, and the state saved between
//! launches.

use crate::{
    address::{AddressSource, AssistantAddress, ServerChoice},
    desktop::privacy::Shield,
    error::{DesktopError, Result, known},
    events::Events,
    identity::{Identity, secret_key},
    link::{self, SERVER_VARIABLE},
    state::{
        Appearance, AvatarSpot, LinkState, NoticeVoice, PauseLength, Saved, ServerMode, StateFile,
        WindowFrame, Zoom,
    },
    thingy::Chats,
    voice::audio::Mics,
};
use iroh::{EndpointId, SecretKey};
use serde_bytes::ByteBuf;
use std::{
    fs::{self, File},
    io::Write,
    path::{Path, PathBuf},
    sync::{Arc, Mutex, MutexGuard, PoisonError},
    time::Duration,
};
use thingy_proto::{
    ApiError, AppEvent, Call, Dictate, Dictation, Duplex, GetFile, ListChats, ListDevices,
    ListSessions, LiveEngine, LiveTalk, LiveTalkEvent, Notice, RemoveDevice, SearchChats,
    SearchSessions, Session, SessionMatch, Stream, TRANSCRIBE_RATE, Transcribe, Transcription,
    client::{Client, Replies, Uplink, refusal},
    desktop::Access,
    follow::{Follow, OnEvent},
    http::Refusal,
};
use tokio::{
    sync::{mpsc, watch},
    time::timeout,
};
use uuid::Uuid;

/// The notices the server sends, for the app to show.
pub type Notices = mpsc::UnboundedReceiver<Notice>;

const CALL_TIMEOUT: Duration = Duration::from_secs(45);
/// How long reaching a server may take. Without a limit an unreachable
/// server held every call behind it for good.
const CONNECT_TIMEOUT: Duration = Duration::from_secs(15);
/// How long the server on this Mac may take to answer once started: it
/// sets up its database first.
const LOCAL_READY: Duration = Duration::from_secs(120);
/// How long one try to reach the server on this Mac may take.
const LOCAL_TRY: Duration = Duration::from_secs(10);
/// Chats remembered as live ones, for the mic in the chat list.
const MAX_LIVE_CHATS: usize = 200;

/// What the app starts `Thingy` with.
pub struct Setup {
    pub identity: Identity,
    /// Whether the app talks to a server at all.
    pub server: bool,
    pub file: StateFile,
    pub chats: Chats,
    /// Where the chats and the link tell the windows what changed.
    pub events: Events,
    /// The server a development build reaches when it has no other
    /// address, None in a released app, which asks for one.
    pub local: Option<&'static str>,
    /// Where the server on this Mac answers, used while the saved mode is
    /// `ServerMode::ThisMac`. None in a build without one.
    pub this_mac: Option<String>,
    /// The app's version, which its requests name.
    pub version: &'static str,
}

/// The server in use: its client and the address it was made for.
#[derive(Clone)]
struct Server {
    client: Arc<Client>,
    choice: ServerChoice,
}

pub struct Thingy {
    /// The server in use, if this app has one. Connecting to another
    /// address replaces it.
    server: Mutex<Option<Server>>,
    /// Counts the times the server in use was replaced, for what holds a
    /// connection of its own to it, such as the desktop link.
    replaced: watch::Sender<u64>,
    pub(super) identity: Identity,
    /// The events stream, followed from the first call while linked until
    /// a sign-out.
    follow: Mutex<Option<Follow>>,
    notices: mpsc::UnboundedSender<Notice>,
    /// The newest update id the events stream named, None while none is
    /// followed.
    updates: watch::Sender<Option<i64>>,
    /// The link as `link_state` gives it, for what waits for a sign-in.
    link: watch::Sender<LinkState>,
    saved: Mutex<Saved>,
    file: StateFile,
    chats: Chats,
    events: Events,
    version: &'static str,
}

impl Thingy {
    /// The app, with the server at its address or none.
    /// Reaches nothing: a call reaches the server when it needs it.
    pub fn start(setup: Setup) -> (Arc<Self>, Notices) {
        let Setup {
            identity,
            server,
            file,
            chats,
            events,
            local,
            this_mac,
            version,
        } = setup;
        let (tx, rx) = mpsc::unbounded_channel();
        let saved = file.load();
        crate::desktop::privacy::set(saved.privacy.clone());
        crate::desktop::background::set(saved.background);
        let this_mac = this_mac.filter(|_| saved.server_mode == ServerMode::ThisMac);
        let choice = server
            .then(|| link::server_choice(this_mac.as_deref(), saved.assistant.as_ref(), local))
            .flatten();
        let server =
            choice.and_then(
                |choice| match client_at(&choice.address, &identity, version) {
                    Ok(client) => Some(Server {
                        client: Arc::new(client),
                        choice,
                    }),
                    Err(e) => {
                        log::warn!("the server's address is not valid: {e:#}");
                        None
                    }
                },
            );
        let link = if server.is_some() {
            saved.effective_link()
        } else {
            LinkState::Unlinked
        };
        (
            Arc::new(Self {
                server: Mutex::new(server),
                replaced: watch::Sender::new(0),
                identity,
                follow: Mutex::new(None),
                notices: tx,
                updates: watch::Sender::new(None),
                link: watch::Sender::new(link),
                saved: Mutex::new(saved),
                file,
                chats,
                events,
                version,
            }),
            rx,
        )
    }

    pub fn id(&self) -> EndpointId {
        secret_key(&self.identity).public()
    }

    /// This Mac's device key, which signs what it sends.
    pub fn device_key(&self) -> SecretKey {
        secret_key(&self.identity)
    }

    /// The app's version, which its requests and problem reports name.
    pub fn version(&self) -> &'static str {
        self.version
    }

    /// Whether this app talks to a server now. Not while signed out, so
    /// what mirrors changes to the server leaves it alone.
    pub fn has_server(&self) -> bool {
        self.server().is_some() && !self.signed_out()
    }

    fn server(&self) -> Option<Server> {
        self.server
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .clone()
    }

    /// The address this app talks to and where it came from, None while it
    /// has none.
    pub fn address(&self) -> Option<ServerChoice> {
        self.server().map(|server| server.choice)
    }

    /// Talks to the assistant at `address` from now on, as its owner, and
    /// saves the address for the next launch. The server must answer this
    /// app's key first: an address that does not is not kept. Returns whether
    /// the app talked to another server before, whose chats are not this
    /// one's.
    pub async fn connect_assistant(
        &self,
        address: AssistantAddress,
        code: Option<&str>,
    ) -> Result<bool> {
        self.refuse_if_started()?;
        let client = Arc::new(client_at(
            &address.to_string(),
            &self.identity,
            self.version,
        )?);
        if let Some(code) = code {
            timeout(CALL_TIMEOUT, client.join_as_guest(code))
                .await
                .map_err(|_| DesktopError::BadRequest("The invitation timed out.".into()))??;
            let fresh = client_at(&address.to_string(), &self.identity, self.version)?;
            return Ok(self.use_assistant(Arc::new(fresh), address));
        }
        answers_this_key(timeout(CALL_TIMEOUT, client.call(&ListDevices {})).await)?;
        Ok(self.use_assistant(client, address))
    }

    /// Talks to the server on this Mac at `address` from now on, once it
    /// answers this app's key, and keeps doing so on the next launch. The
    /// app owns it, as the config the app started it on says, so this is
    /// the link. Returns whether the app talked to another server before.
    pub async fn use_this_mac(&self, address: &str) -> Result<bool> {
        self.refuse_if_started()?;
        let client = Arc::new(client_at(address, &self.identity, self.version)?);
        until_answers(&client).await?;
        let choice = ServerChoice {
            address: address.to_owned(),
            source: AddressSource::ThisMac,
        };
        Ok(self.use_server(client, choice, |s| s.server_mode = ServerMode::ThisMac))
    }

    /// Goes back to the server at the saved address. With none the app has
    /// no server, and asks for an address. Returns whether the app talked to
    /// another server before.
    pub fn use_remote(&self) -> Result<bool> {
        self.refuse_if_started()?;
        let saved = self.saved().assistant.clone();

        if let Some(address) = saved {
            let client = Arc::new(client_at(
                &address.to_string(),
                &self.identity,
                self.version,
            )?);
            return Ok(self.use_assistant(client, address));
        }

        let moved = self.address().is_some();
        self.stop_events();
        self.chats.clear();
        *self.server.lock().unwrap_or_else(PoisonError::into_inner) = None;
        self.replaced.send_modify(|count| *count += 1);
        self.update_saved(|s| s.server_mode = ServerMode::Remote);
        Ok(moved)
    }

    /// Where the assistant runs, as saved.
    pub fn server_mode(&self) -> ServerMode {
        self.saved().server_mode
    }

    /// An app started with `THINGY_SERVER_URL` keeps that server.
    fn refuse_if_started(&self) -> Result<()> {
        if self
            .address()
            .is_some_and(|choice| choice.source == AddressSource::Started)
        {
            return Err(DesktopError::BadRequest(format!(
                "This app was started with {SERVER_VARIABLE}, which sets its assistant."
            )));
        }

        Ok(())
    }

    /// Makes `client`, of the assistant at `address`, the server in use, and
    /// saves the address with the link its owner has. Returns whether the
    /// app talked to another server before.
    fn use_assistant(&self, client: Arc<Client>, address: AssistantAddress) -> bool {
        let choice = ServerChoice {
            address: address.to_string(),
            source: AddressSource::Saved,
        };
        self.use_server(client, choice, |s| {
            s.assistant = Some(address);
            s.server_mode = ServerMode::Remote;
        })
    }

    /// Makes `client` the server in use, linked as its owner, and saves
    /// what `save` sets. Returns whether the app talked to another server
    /// before, whose chats are not this one's.
    fn use_server(
        &self,
        client: Arc<Client>,
        choice: ServerChoice,
        save: impl FnOnce(&mut Saved),
    ) -> bool {
        let moved = self
            .address()
            .is_some_and(|before| before.address != choice.address);
        self.stop_events();

        if moved {
            // The copy of the chats is the other server's.
            self.chats.clear();
        }

        *self.server.lock().unwrap_or_else(PoisonError::into_inner) =
            Some(Server { client, choice });
        self.replaced.send_modify(|count| *count += 1);
        self.update_saved(|s| {
            save(s);
            s.link = LinkState::Linked;
            s.signed_out = false;
        });
        moved
    }

    /// The server's key, as the server at this app's address says.
    pub async fn server_id(&self) -> Result<EndpointId> {
        let client = self.reach()?;
        connect_in_time(client.server_id(), CONNECT_TIMEOUT).await
    }

    /// Whether this app is linked to a server: it has one and the link code
    /// was used. A server alone is not a link.
    pub fn linked(&self) -> bool {
        self.server().is_some() && self.link_state() == LinkState::Linked
    }

    /// The server's client, or `NoServer`. A Mac signed out gets
    /// `Unlinked`, the answer of one with no account, so every path that
    /// works without a server works the same.
    fn reach(&self) -> Result<Arc<Client>> {
        let server = self.server().ok_or(DesktopError::NoServer)?;

        if self.signed_out() {
            return Err(DesktopError::Unlinked);
        }

        Ok(server.client)
    }

    pub fn chats(&self) -> &Chats {
        &self.chats
    }

    /// The bus the windows hear what changed on.
    pub fn events(&self) -> &Events {
        &self.events
    }

    fn saved(&self) -> MutexGuard<'_, Saved> {
        self.saved.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// Changes the saved state and writes it to disk.
    fn update_saved(&self, f: impl FnOnce(&mut Saved)) {
        let mut saved = self.saved();
        f(&mut saved);
        self.file.save(&saved);

        let current = if self.server().is_some() {
            saved.effective_link()
        } else {
            LinkState::Unlinked
        };
        self.link.send_if_modified(|link| {
            let was = *link;
            *link = current;
            was != *link
        });
    }

    /// Waits until this app is linked to the server. Never returns with no
    /// server to link to.
    pub async fn until_linked(&self) {
        let mut link = self.link.subscribe();

        if link
            .wait_for(|link| *link == LinkState::Linked)
            .await
            .is_err()
        {
            std::future::pending::<()>().await;
        }
    }

    /// Waits until this app is no longer linked: signed out, unlinked or
    /// removed from the account.
    pub async fn until_unlinked(&self) {
        let mut link = self.link.subscribe();
        let _closed = link.wait_for(|link| *link != LinkState::Linked).await;
    }

    /// A new connection for the desktop link once this app is linked, from
    /// the endpoint and key its requests use. `None` with no server, or one
    /// reached by URL, which has no desktop link.
    pub async fn desktop_link(&self) -> Result<Option<iroh::endpoint::Connection>> {
        let Some(server) = self.server() else {
            return Ok(None);
        };

        self.until_linked().await;
        Ok(server.client.desktop_link().await?)
    }

    /// Waits until another server replaces the one in use now.
    pub async fn until_replaced(&self) {
        let mut replaced = self.replaced.subscribe();
        replaced.mark_unchanged();
        let _changed = replaced.changed().await;
    }

    /// Where the link stands. A Mac signed out reads as unlinked, and so does one with no server
    /// to talk to, whatever the saved link says: the saved link stays for the day a server is
    /// back.
    pub fn link_state(&self) -> LinkState {
        if self.server().is_none() {
            return LinkState::Unlinked;
        }

        self.saved().effective_link()
    }

    /// Sets the link, which ends a sign-out.
    pub fn set_link_state(&self, link: LinkState) {
        self.update_saved(|s| {
            s.link = link;
            s.signed_out = false;
        });
    }

    /// Whether the user signed this Mac out of the server in Settings.
    pub fn signed_out(&self) -> bool {
        self.saved().signed_out
    }

    /// Notes a sign-out or a sign-in, saved so a launch keeps it.
    pub fn set_signed_out(&self, signed_out: bool) {
        self.update_saved(|s| s.signed_out = signed_out);
    }

    /// Signs out: no call is made from now on, and the events stream ends.
    /// The key and the link are kept, so signing in returns to the same
    /// account.
    pub async fn sign_out(&self) {
        self.set_signed_out(true);
        self.stop_events();
    }

    pub fn session(&self) -> Option<String> {
        self.saved().session.clone()
    }

    pub fn set_session(&self, session: Option<String>) {
        self.update_saved(|s| s.session = session);
    }

    /// What a new notice does while the user is here.
    pub fn notice_voice(&self) -> NoticeVoice {
        self.saved().notice_voice()
    }

    pub fn set_notice_voice(&self, choice: NoticeVoice) {
        self.update_saved(|s| s.set_notice_voice(choice));
    }

    /// Whether a pause sends in live mode, rather than only "send".
    pub fn send_on_pause(&self) -> bool {
        self.saved().send_on_pause
    }

    pub fn set_send_on_pause(&self, on: bool) {
        self.update_saved(|s| s.send_on_pause = on);
    }

    /// How long a pause in live mode waits before it sends.
    pub fn pause_length(&self) -> PauseLength {
        self.saved().pause_length
    }

    pub fn set_pause_length(&self, length: PauseLength) {
        self.update_saved(|s| s.pause_length = length);
    }

    /// Whether live mode reads replies aloud.
    pub fn speak_replies(&self) -> bool {
        self.saved().speak_replies
    }

    pub fn set_speak_replies(&self, on: bool) {
        self.update_saved(|s| s.speak_replies = on);
    }

    /// Whether live mode plays its short sounds.
    pub fn voice_sounds(&self) -> bool {
        self.saved().voice_sounds
    }

    pub fn set_voice_sounds(&self, on: bool) {
        self.update_saved(|s| s.voice_sounds = on);
    }

    /// The microphones that open without voice processing, and how the
    /// audio engine remembers another.
    pub fn mics(self: &Arc<Self>) -> Mics {
        let thingy = self.clone();
        Mics {
            without_processing: self.saved().mics_without_processing.clone(),
            remember: Box::new(move |uid| {
                thingy.update_saved(|s| {
                    s.mics_without_processing.insert(uid);
                });
            }),
        }
    }

    /// What the assistant may do on this Mac through the desktop link.
    pub fn mac_access(&self) -> Access {
        self.saved().mac_access()
    }

    /// Whether the assistant may see the screen and use the mouse and keyboard.
    pub fn mac_screen(&self) -> bool {
        self.mac_access().screen
    }

    pub fn set_mac_access(&self, access: Access) {
        self.update_saved(|s| s.set_mac_access(access));
    }

    /// The privacy shield's settings.
    pub fn privacy(&self) -> Shield {
        self.saved().privacy.clone()
    }

    /// Saves `shield` and uses it for the next screenshot and screen read.
    pub fn set_privacy(&self, shield: Shield) {
        let shield = shield.tidy();
        crate::desktop::privacy::set(shield.clone());
        self.update_saved(|s| s.privacy = shield);
    }

    /// Whether the assistant works in the background on this Mac.
    pub fn background(&self) -> crate::desktop::background::Setting {
        self.saved().background
    }

    /// Saves `setting` and uses it from the next task on.
    pub fn set_background(&self, setting: crate::desktop::background::Setting) {
        crate::desktop::background::set(setting);
        self.update_saved(|s| s.background = setting);
    }

    /// Whether the avatar stays on screen.
    pub fn show_avatar(&self) -> bool {
        self.saved().show_avatar
    }

    pub fn set_show_avatar(&self, on: bool) {
        self.update_saved(|s| s.show_avatar = on);
    }

    /// Where the avatar is, and whether it is tucked away.
    pub fn avatar_spot(&self) -> AvatarSpot {
        self.saved().avatar
    }

    pub fn set_avatar_spot(&self, spot: AvatarSpot) {
        if self.saved().avatar != spot {
            self.update_saved(|s| s.avatar = spot);
        }
    }

    /// The main window's last frame.
    pub fn window_frame(&self) -> Option<WindowFrame> {
        self.saved().window
    }

    pub fn set_window_frame(&self, frame: WindowFrame) {
        if self.saved().window != Some(frame) {
            self.update_saved(|s| s.window = Some(frame));
        }
    }

    /// The page zoom of every window.
    pub fn zoom(&self) -> Zoom {
        self.saved().zoom
    }

    pub fn set_zoom(&self, zoom: Zoom) {
        self.update_saved(|s| s.zoom = zoom);
    }

    /// The skin, detail and sidebar width, each none until picked.
    pub fn appearance(&self) -> Appearance {
        self.saved().appearance.clone()
    }

    /// Saves the parts `change` sets and returns the whole appearance.
    pub fn change_appearance(&self, change: Appearance) -> Appearance {
        let mut appearance = self.appearance();
        appearance.apply(change);

        if self.saved().appearance != appearance {
            self.update_saved(|s| s.appearance = appearance.clone());
        }

        appearance
    }

    /// Chats live mode talked in, newest last.
    pub fn live_chats(&self) -> Vec<Uuid> {
        self.saved().live_chats.clone()
    }

    /// Remembers that live mode talked in `session`.
    pub fn add_live_chat(&self, session: Uuid) {
        if self.saved().live_chats.last() == Some(&session) {
            return;
        }

        self.update_saved(|s| {
            s.live_chats.retain(|id| *id != session);
            s.live_chats.push(session);
            let over = s.live_chats.len().saturating_sub(MAX_LIVE_CHATS);
            s.live_chats.drain(..over);
        });
    }

    /// The server's client, following its events. Never calls while
    /// unlinked, so the server does not make this key an account of its own.
    async fn client(&self) -> Result<Arc<Client>> {
        let client = self.reach()?;

        match self.link_state() {
            LinkState::Unlinked => return Err(DesktopError::Unlinked),
            LinkState::Revoked => return Err(DesktopError::Revoked),
            LinkState::Linked => {}
        }

        self.follow_events(&client);
        Ok(client)
    }

    /// Opens the events stream if none is followed.
    fn follow_events(&self, client: &Arc<Client>) {
        let mut follow = self.follow.lock().unwrap_or_else(PoisonError::into_inner);

        if follow.is_some() {
            return;
        }

        let notices = self.notices.clone();
        let updates = self.updates.clone();
        let on_event: OnEvent = Arc::new(move |event| match event {
            AppEvent::Notice { notice, .. } => notices.send(*notice).is_ok(),
            AppEvent::Updated { last } => {
                updates.send_replace(Some(last));
                false
            }
            AppEvent::Heartbeat {} | AppEvent::Resume { .. } => false,
        });
        *follow = Some(Follow::start(client.clone(), on_event));
    }

    pub fn events_open(&self) -> bool {
        self.follow
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .as_ref()
            .is_some_and(Follow::is_open)
    }

    /// Skip the stream's backoff once a request has reached the server again.
    pub fn retry_events(&self) {
        let follow = self.follow.lock().unwrap_or_else(PoisonError::into_inner);

        if let Some(stream) = follow.as_ref()
            && !stream.is_open()
        {
            stream.reconnect();
        }
    }

    /// Ends the events stream; the next call opens it again.
    fn stop_events(&self) {
        let stopped = self
            .follow
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .take();
        drop(stopped);
        self.updates.send_replace(None);
    }

    /// Whether the events stream is followed.
    #[cfg(test)]
    fn following(&self) -> bool {
        self.follow
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .is_some()
    }

    /// The newest update id, each time the events stream names one. It
    /// reads None once the stream is no longer followed.
    pub async fn watch_updates(&self) -> Result<watch::Receiver<Option<i64>>> {
        self.client().await?;
        let mut updates = self.updates.subscribe();
        updates.mark_changed();
        Ok(updates)
    }

    /// Opens the events stream again on the next call, as the account the
    /// key is on now.
    pub fn restart_events(&self) {
        self.stop_events();
    }

    /// Maps a failed request, marking the key revoked when the server said so.
    pub fn failed(&self, e: anyhow::Error) -> DesktopError {
        if refusal(&e) == Some(Refusal::Revoked) {
            self.set_link_state(LinkState::Revoked);
            self.stop_events();
            return DesktopError::Revoked;
        }

        e.into()
    }

    pub async fn call<R: Call>(&self, request: R) -> Result<R::Reply> {
        self.call_within(request, CALL_TIMEOUT).await
    }

    /// `call` for a request that may take longer, such as a clone.
    pub async fn call_within<R: Call>(&self, request: R, limit: Duration) -> Result<R::Reply> {
        let client = self.client().await?;

        match timeout(limit, client.call(&request)).await {
            Ok(Ok(reply)) => Ok(reply),
            Ok(Err(e)) => Err(self.failed(e)),
            Err(_) => Err(DesktopError::BadRequest("the server took too long".into())),
        }
    }

    pub async fn stream<R: Stream>(&self, request: R) -> Result<Replies<R::Reply>> {
        let client = self.client().await?;

        match client.stream(&request).await {
            Ok(replies) => Ok(replies),
            Err(e) => Err(self.failed(e)),
        }
    }

    /// Sends a request that keeps sending: what follows goes up the
    /// returned `Uplink`, and the replies come as they arrive.
    pub async fn duplex<R: Duplex>(
        &self,
        request: R,
    ) -> Result<(Uplink<R::Up>, Replies<R::Reply>)> {
        let client = self.client().await?;

        match client.duplex(&request).await {
            Ok(opened) => Ok(opened),
            Err(e) => Err(self.failed(e)),
        }
    }

    /// Opens a live transcription: audio goes up `Uplink`, words come
    /// back.
    pub async fn transcribe(&self) -> Result<(Uplink<ByteBuf>, Replies<Transcription>)> {
        self.duplex(Transcribe {
            sample_rate: TRANSCRIBE_RATE,
        })
        .await
    }

    /// Opens a dictation: audio goes up `Uplink`, and the words come back,
    /// with those that may still change.
    pub async fn dictate(&self) -> Result<(Uplink<ByteBuf>, Replies<Dictation>)> {
        // Words settle on the server before live mode's pause sends them.
        let pause = Into::<std::time::Duration>::into(self.pause_length());
        self.duplex(Dictate {
            sample_rate: TRANSCRIBE_RATE,
            pause_ms: self
                .send_on_pause()
                .then(|| u32::try_from(pause.as_millis()).unwrap_or(u32::MAX)),
        })
        .await
    }

    /// Opens live mode on a realtime engine: audio goes up `Uplink`, and
    /// what the engine hears, says and does comes back.
    pub async fn live_talk(
        &self,
        engine: LiveEngine,
        session_id: Option<Uuid>,
    ) -> Result<(Uplink<ByteBuf>, Replies<LiveTalkEvent>)> {
        let pause = Into::<std::time::Duration>::into(self.pause_length());
        self.duplex(LiveTalk {
            engine,
            sample_rate: TRANSCRIBE_RATE,
            pause_ms: Some(u32::try_from(pause.as_millis()).unwrap_or(u32::MAX)),
            session_id,
        })
        .await
    }

    /// What hears and answers in live mode.
    pub fn live_engine(&self) -> LiveEngine {
        self.saved().live_engine
    }

    pub fn set_live_engine(&self, engine: LiveEngine) {
        self.update_saved(|s| s.live_engine = engine);
    }

    /// Takes this computer off the account.
    pub async fn unlink(&self) -> Result<()> {
        let id = self.id().to_string();
        self.call(RemoveDevice { id }).await?;
        self.set_link_state(LinkState::Revoked);
        self.stop_events();
        Ok(())
    }

    pub async fn sessions(&self) -> Result<Vec<Session>> {
        if !self.has_server() {
            return Ok(self.chats.sessions().unwrap_or_default());
        }

        match self.chats.sessions() {
            Some(sessions) => Ok(sessions),
            // Without the alerts; a server from before them lists all.
            None => match known(self.call(ListChats {}).await)? {
                Some(chats) => Ok(chats),
                None => self.call(ListSessions {}).await,
            },
        }
    }

    /// Searches the local copy, off the async workers since it walks every
    /// message, or the server before the copy is ready.
    pub async fn search(self: &Arc<Self>, query: String) -> Result<Vec<SessionMatch>> {
        let (me, words) = (Arc::clone(self), query.clone());
        let copy = tokio::task::spawn_blocking(move || me.chats.search(&words))
            .await
            .map_err(anyhow::Error::from)?;
        match copy {
            Some(found) => Ok(found),
            None if !self.has_server() => Ok(Vec::new()),
            None => match known(
                self.call(SearchChats {
                    query: query.clone(),
                })
                .await,
            )? {
                Some(found) => Ok(found),
                None => self.call(SearchSessions { query }).await,
            },
        }
    }

    /// Downloads a sent file to `dest`, part by part. It lands under a
    /// `.part` name first, so a cut-off download is never opened.
    pub async fn download(&self, id: &str, dest: &Path) -> Result<()> {
        let mut partial = dest.as_os_str().to_owned();
        partial.push(".part");
        let partial = PathBuf::from(partial);
        let mut result = self.download_to(id, &partial).await;

        if result.is_ok() {
            result = fs::rename(&partial, dest).map_err(|e| anyhow::Error::from(e).into());
        }

        if result.is_err() {
            // Best effort: a leftover `.part` file is never opened.
            let _ = fs::remove_file(&partial);
        }

        result
    }

    /// Writes every part of file `id` to `path`.
    async fn download_to(&self, id: &str, path: &Path) -> Result<()> {
        let mut out = File::create(path).map_err(anyhow::Error::from)?;
        let mut offset = 0;

        loop {
            let part = self
                .call(GetFile {
                    id: id.to_owned(),
                    offset,
                })
                .await?;
            if part.data.is_empty() && offset < part.size {
                return Err(DesktopError::Other(anyhow::anyhow!(
                    "the download stopped at {offset} of {} bytes",
                    part.size
                )));
            }

            out.write_all(&part.data).map_err(anyhow::Error::from)?;
            offset += part.data.len() as u64;

            if offset >= part.size {
                return Ok(());
            }
        }
    }
}

/// A client of the server at `address`, signing as `identity` and naming
/// the app at `version`.
fn client_at(address: &str, identity: &Identity, version: &str) -> Result<Client> {
    Ok(link::client_at(address, identity, version)?)
}

/// Whether the server at a new address answered this app's key, from the
/// first call made to it. In words for the connect screen; the log has why.
fn answers_this_key<T>(
    answered: std::result::Result<anyhow::Result<T>, tokio::time::error::Elapsed>,
) -> Result<()> {
    let failed = match answered {
        Ok(Ok(_)) => return Ok(()),
        Ok(Err(e)) => e,
        Err(_) => anyhow::anyhow!("no answer in {} seconds", CALL_TIMEOUT.as_secs()),
    };
    log::info!("the assistant at the new address did not take this app: {failed:#}");
    let refused = refusal(&failed).is_some()
        || matches!(
            failed.downcast_ref::<ApiError>(),
            Some(ApiError::Unauthorized {})
        );

    Err(DesktopError::BadRequest(
        if refused {
            "That assistant belongs to another app. Create yours with the button above."
        } else {
            "Could not reach your assistant. Check the address, or try again in a minute."
        }
        .to_owned(),
    ))
}

/// Waits until the server on this Mac answers this app's key, trying again
/// while it starts.
async fn until_answers(client: &Client) -> Result<()> {
    let deadline = tokio::time::Instant::now() + LOCAL_READY;

    loop {
        let failed = match timeout(LOCAL_TRY, client.call(&ListDevices {})).await {
            Ok(Ok(_)) => return Ok(()),
            Ok(Err(e)) if refusal(&e).is_some() => return Err(e.into()),
            Ok(Err(e)) => e,
            Err(_) => anyhow::anyhow!("no answer in {} seconds", LOCAL_TRY.as_secs()),
        };

        if tokio::time::Instant::now() >= deadline {
            return Err(DesktopError::Other(
                failed.context("the server on this Mac did not answer"),
            ));
        }

        log::debug!("the server on this Mac does not answer yet: {failed:#}");
        tokio::time::sleep(Duration::from_millis(500)).await;
    }
}

/// What `connect` makes, or an error once `limit` passes without it.
async fn connect_in_time<T>(
    connect: impl Future<Output = anyhow::Result<T>>,
    limit: Duration,
) -> Result<T> {
    match timeout(limit, connect).await {
        Ok(connected) => Ok(connected?),
        Err(_) => Err(DesktopError::Other(anyhow::anyhow!(
            "the server did not answer in {} seconds",
            limit.as_secs()
        ))),
    }
}

#[cfg(test)]
#[path = "../tests/thingy_client.rs"]
mod tests;
