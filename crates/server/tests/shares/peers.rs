//! Two servers over local iroh endpoints: one asks for a share, the other's
//! user approves, and the copy arrives once. A bare endpoint stands in for a
//! server that breaks the rules.

use super::{CARD_REPLY, Harness, NOTE, Setup, api_error, asked, replied, texts};
use futures::future::{join_all, select_all};
use iroh::{
    Endpoint, EndpointAddr, SecretKey,
    endpoint::{Connection, QuicTransportConfig, RecvStream, SendStream, presets},
};
use std::{
    net::Ipv4Addr,
    ops::AsyncFnMut,
    time::{Duration, Instant},
};
use thingy_server::{
    account::user::User,
    api::peer,
    app::{ShareTimes, UserNotice},
    protocol::{
        AnswerIncomingShare, AnswerShareRequest, ApiError, CancelShare, DeleteSession,
        IncomingRefusal, IncomingShare, IncomingState, ListIncomingShares, ListSessions,
        ListSharePeople, ListShareRequests, ListShares, MadeShare, OpenShare, PeerReceipt,
        PeerReply, PeerRequest, PeerReveal, RemoveSharePerson, SHARE_ALPN, SecretText, ShareAsker,
        ShareCommitment, ShareHandshake, ShareNonce, SharePerson, ShareRequest, ShareSecret,
        ShareState, ShareTicket, SharedCopy, SharedText, Speaker,
        client::Client,
        desktop::{read_frame, write_frame},
        http::{self, IROH_ALPN},
    },
};
use tokio::{
    io::{AsyncReadExt, AsyncWriteExt},
    select,
    sync::broadcast,
    time::timeout,
};
use uuid::Uuid;

/// How long to wait before a test fails, however busy the machine is.
pub(super) const WAIT: Duration = Duration::from_secs(20);

/// What a peer answers or asks with when a test does not say.
const NONCE: ShareNonce = ShareNonce([5; 32]);

impl Harness {
    /// Makes this server able to dial `other`.
    pub(super) fn knows(&self, other: impl Into<EndpointAddr>) {
        self.lookup.set_endpoint_info(other.into());
    }

    pub(super) async fn share(&self, chat: Uuid, person: Option<Uuid>) -> (MadeShare, ShareTicket) {
        let make = self.make(chat, person).await;
        let made = self.client().call(&make).await.expect("a share");
        let ticket = made.url.as_ref().expect("a link").expose().parse();
        (made, ticket.expect("a share link"))
    }

    /// A share of a new chat that holds one message.
    pub(super) async fn share_of(&self, text: &str) -> (MadeShare, ShareTicket) {
        let chat = self.chat_of(vec![asked(text)]).await;
        self.share(chat, None).await
    }

    pub(super) async fn open(&self, ticket: &ShareTicket) -> IncomingShare {
        let open = OpenShare {
            link: SecretText::new(ticket.app_url()),
        };
        self.client().call(&open).await.expect("the link opens")
    }

    async fn requests(&self) -> Vec<ShareRequest> {
        let requests = self.client().call(&ListShareRequests {}).await;
        requests.expect("the requests")
    }

    /// The one request, once it is here.
    pub(super) async fn request(&self) -> ShareRequest {
        self.until(async || self.requests().await.pop()).await
    }

    pub(super) async fn answer(&self, id: Uuid, approve: bool, save_as: Option<&str>) {
        let answer = AnswerShareRequest {
            id,
            approve,
            save_as: save_as.map(str::to_owned),
        };
        self.client().call(&answer).await.expect("answered");
    }

    /// The opened shares, only `copy_of` with its copy.
    async fn listed(&self, copy_of: Option<Uuid>) -> Vec<IncomingShare> {
        let list = ListIncomingShares { copy_of };
        let incoming = self.client().call(&list).await;
        incoming.expect("the opened shares")
    }

    pub(super) async fn incoming(&self) -> Vec<IncomingShare> {
        self.listed(None).await
    }

    /// The opened share `id` with its copy, if it is listed.
    pub(super) async fn incoming_share(&self, id: Uuid) -> Option<IncomingShare> {
        let incoming = self.listed(Some(id)).await;
        incoming.into_iter().find(|share| share.id == id)
    }

    /// The code of the opened share `id`, once it has one that is not `old`.
    async fn code(&self, id: Uuid, old: Option<&str>) -> String {
        self.until(async || {
            let share = self.incoming_share(id).await?;
            share.code.filter(|code| Some(code.as_str()) != old)
        })
        .await
    }

    /// The one opened share, once it is in `state`, with its copy.
    pub(super) async fn incoming_in(&self, state: IncomingState) -> IncomingShare {
        self.until(async || {
            let incoming = self.incoming().await;
            assert_eq!(incoming.len(), 1);
            let share = self.incoming_share(incoming[0].id).await?;
            (share.state == state).then_some(share)
        })
        .await
    }

    async fn made(&self, share: Uuid) -> MadeShare {
        let shares = self.client().call(&ListShares {}).await.expect("shares");
        let share = shares.into_iter().find(|made| made.id == share);
        share.expect("the share is listed")
    }

    async fn state(&self, share: Uuid) -> ShareState {
        self.made(share).await.state
    }

    pub(super) async fn share_in(&self, share: Uuid, state: ShareState) {
        self.until(async || (self.state(share).await == state).then_some(()))
            .await;
    }

    async fn people(&self) -> Vec<SharePerson> {
        let people = self.client().call(&ListSharePeople {}).await;
        people.expect("the saved people")
    }

    /// What `read` finds, tried again each time the server tells its apps
    /// that something changed.
    pub(super) async fn until<T>(&self, mut read: impl AsyncFnMut() -> Option<T>) -> T {
        let mut told = self.app.notifications.subscribe();
        timeout(WAIT, async {
            loop {
                if let Some(found) = read().await {
                    return found;
                }

                let _ = told.recv().await;
            }
        })
        .await
        .expect("the change comes in time")
    }
}

/// Two servers that can dial each other: who shares, and who asks.
pub(super) async fn two_servers() -> (Harness, Harness) {
    let (sender, recipient) = tokio::join!(Harness::new(), Harness::new());
    recipient.knows(sender.endpoint().addr());
    (sender, recipient)
}

/// A bare endpoint that speaks `SHARE_ALPN` as it likes.
pub(super) struct Peer(pub(super) Endpoint);

impl Peer {
    pub(super) async fn new() -> Self {
        let endpoint = peer::bind_local(SecretKey::generate(), 0).await;
        let endpoint = endpoint.expect("a peer's endpoint");
        endpoint.set_alpns(vec![SHARE_ALPN.to_vec()]);
        Self(endpoint)
    }

    /// A peer that takes a server's request and nonce, and not one byte after them.
    async fn that_stops_reading() -> Self {
        let request = PeerRequest {
            secret: ShareSecret([7; 32]),
            commitment: ShareCommitment([0; 32]),
            asker: ShareAsker([1; 32]),
            name: None,
        };
        let request = http::encode(&request).expect("an encoded request");
        let reveal = http::encode(&PeerReveal { nonce: NONCE }).expect("an encoded nonce");
        let taken = 2 * size_of::<u32>() + request.len() + reveal.len();
        let window = u32::try_from(taken).expect("short messages");
        let config = QuicTransportConfig::builder().stream_receive_window(window.into());
        let endpoint = Endpoint::builder(presets::Minimal)
            .transport_config(config.build())
            .clear_ip_transports()
            .bind_addr((Ipv4Addr::LOCALHOST, 0))
            .expect("a local address")
            .alpns(vec![SHARE_ALPN.to_vec()])
            .bind();
        Self(endpoint.await.expect("a peer's endpoint"))
    }

    async fn dial(&self, server: &Harness, alpn: &[u8]) -> Line {
        let connection = self.0.connect(server.endpoint().addr(), alpn).await;
        let connection = connection.expect("a connection");
        let (send, recv) = connection.open_bi().await.expect("a stream");
        Line {
            _endpoint: self.0.clone(),
            connection,
            send,
            recv,
            heard: None,
        }
    }

    /// A link to this peer, with a secret of `byte`s.
    pub(super) fn ticket(&self, byte: u8) -> ShareTicket {
        ShareTicket {
            server: self.0.id(),
            secret: ShareSecret([byte; 32]),
        }
    }

    pub(super) async fn ask(&self, server: &Harness, secret: &ShareSecret) -> Line {
        self.ask_as(server, secret, None).await
    }

    /// Asks and shows its nonce when it gets one. The next reply is what follows, or the
    /// refusal.
    async fn ask_as(&self, server: &Harness, secret: &ShareSecret, name: Option<&str>) -> Line {
        let commitment = NONCE.commitment(&self.0.id(), &server.endpoint().id());
        let mut line = self.request(server, secret, commitment, name).await;

        match line.reply().await {
            Some(PeerReply::Nonce(_)) => line.reveal(&NONCE).await,
            other => line.heard = Some(other),
        }

        line
    }

    /// Sends a request, and nothing after it.
    async fn request(
        &self,
        server: &Harness,
        secret: &ShareSecret,
        commitment: ShareCommitment,
        name: Option<&str>,
    ) -> Line {
        self.request_of(1, server, secret, commitment, name).await
    }

    /// `request` for the user of this server that `asker` stands for.
    async fn request_of(
        &self,
        asker: u8,
        server: &Harness,
        secret: &ShareSecret,
        commitment: ShareCommitment,
        name: Option<&str>,
    ) -> Line {
        let mut line = self.dial(server, SHARE_ALPN).await;
        let request = PeerRequest {
            secret: secret.clone(),
            commitment,
            asker: ShareAsker([asker; 32]),
            name: name.map(str::to_owned),
        };
        write_frame(&mut line.send, &request).await.expect("asked");
        line
    }

    /// Asks for `asker` with `nonce` and shows it, and returns what comes after the
    /// server's nonce, or the refusal.
    async fn asks_with(
        &self,
        asker: u8,
        nonce: &ShareNonce,
        server: &Harness,
        secret: &ShareSecret,
    ) -> (Line, Option<PeerReply>) {
        let commitment = nonce.commitment(&self.0.id(), &server.endpoint().id());
        let mut line = self
            .request_of(asker, server, secret, commitment, None)
            .await;
        let mut reply = line.reply().await;

        if let Some(PeerReply::Nonce(_)) = reply {
            line.reveal(nonce).await;
            reply = line.reply().await;
        }

        (line, reply)
    }

    /// Takes the next server that dials, its request and its nonce.
    pub(super) async fn accept(&self) -> (Line, PeerRequest) {
        timeout(WAIT, async {
            loop {
                let (mut line, request) = self.accept_request().await;
                // The server can have gone since.
                if write_frame(&mut line.send, &PeerReply::Nonce(NONCE))
                    .await
                    .is_ok()
                    && let Ok(Some(PeerReveal { nonce })) = read_frame(&mut line.recv).await
                {
                    let requester = line.connection.remote_id();
                    let commitment = nonce.commitment(&requester, &self.0.id());
                    assert_eq!(commitment, request.commitment);
                    return (line, request);
                }
            }
        })
        .await
        .expect("a server dials in time")
    }

    /// Takes the next server that dials and its request, and answers nothing.
    async fn accept_request(&self) -> (Line, PeerRequest) {
        timeout(WAIT, async {
            loop {
                let incoming = self.0.accept().await.expect("an open endpoint");
                // One from before a restart can be gone.
                let Ok(connection) = incoming.await else {
                    continue;
                };
                let Ok((send, mut recv)) = connection.accept_bi().await else {
                    continue;
                };

                if let Ok(Some(request)) = read_frame(&mut recv).await {
                    let line = Line {
                        _endpoint: self.0.clone(),
                        connection,
                        send,
                        recv,
                        heard: None,
                    };
                    return (line, request);
                }
            }
        })
        .await
        .expect("a server dials in time")
    }
}

/// One connection and its stream.
pub(super) struct Line {
    /// Its connections end when it is dropped.
    _endpoint: Endpoint,
    pub(super) connection: Connection,
    send: SendStream,
    pub(super) recv: RecvStream,
    /// A reply that was read already.
    heard: Option<Option<PeerReply>>,
}

impl Line {
    /// The next reply; `None` when the server closed instead.
    pub(super) async fn reply(&mut self) -> Option<PeerReply> {
        if let Some(heard) = self.heard.take() {
            return heard;
        }

        timeout(WAIT, read_frame(&mut self.recv))
            .await
            .expect("a reply in time")
            .unwrap_or(None)
    }

    /// The nonce that comes next.
    async fn nonce(&mut self) -> ShareNonce {
        match self.reply().await {
            Some(PeerReply::Nonce(nonce)) => nonce,
            other => panic!("expected a nonce, got {other:?}"),
        }
    }

    async fn reveal(&mut self, nonce: &ShareNonce) {
        let reveal = PeerReveal {
            nonce: nonce.clone(),
        };
        write_frame(&mut self.send, &reveal).await.expect("shown");
    }

    async fn copy(&mut self) -> SharedCopy {
        match self.reply().await {
            Some(PeerReply::Copy(copy)) => copy,
            other => panic!("expected the copy, got {other:?}"),
        }
    }

    /// Leaves once the server took all that was sent, or has closed itself.
    async fn leave(mut self) {
        self.send.finish().expect("nothing more is sent");
        let _ = self.send.stopped().await;
        // Taken by its transport; the server still has to read it.
        let _ = timeout(Duration::from_millis(100), self.connection.closed()).await;
        self.connection.close(0u32.into(), b"");
    }

    pub(super) async fn say(&mut self, reply: &PeerReply) {
        write_frame(&mut self.send, reply).await.expect("sent");
    }
}

/// The titled notices sent so far.
pub(super) fn notices(told: &mut broadcast::Receiver<UserNotice>) -> Vec<String> {
    std::iter::from_fn(|| told.try_recv().ok())
        .filter(|sent| !sent.notice.title.is_empty())
        .map(|sent| format!("{} {}", sent.notice.title, sent.notice.body))
        .collect()
}

pub(super) fn copy_of(title: &str, text: &str) -> SharedCopy {
    SharedCopy {
        title: title.to_owned(),
        messages: vec![SharedText {
            from: Speaker::Assistant,
            text: text.to_owned(),
            sent_at: 1000,
        }],
    }
}

#[tokio::test]
async fn an_approved_key_gets_the_copy() {
    let sender = Harness::new().await;
    let recipient = Harness::with(Setup {
        name: Some("Ana\u{202E}'s\n box"),
        ..Setup::default()
    })
    .await;
    recipient.knows(sender.endpoint().addr());
    let mut sender_told = sender.app.notifications.subscribe();
    let mut recipient_told = recipient.app.notifications.subscribe();
    let chat = sender
        .chat_of(vec![asked("SECRET-PLAN"), replied(CARD_REPLY)])
        .await;
    let preview = sender.preview(chat).await.copy;
    let (made, ticket) = sender.share(chat, None).await;

    let opened = recipient.open(&ticket).await;
    assert_eq!(opened.state, IncomingState::Waiting);
    assert_eq!(opened.copy, None);
    let request = sender.request().await;
    assert_eq!(request.share_id, made.id);
    assert_eq!(request.title, made.title);
    assert_eq!(request.code, recipient.code(opened.id, None).await);
    assert_eq!(request.claimed_name.as_deref(), Some("Ana's box"));
    assert_eq!(request.person, None);

    sender.answer(request.id, true, Some("Ana")).await;
    let ready = recipient.incoming_in(IncomingState::Ready).await;
    assert_eq!(ready.id, opened.id);
    assert_eq!(ready.code, Some(request.code));
    assert_eq!(ready.copy, Some(preview));
    sender.share_in(made.id, ShareState::Delivered).await;
    assert!(sender.requests().await.is_empty());
    assert_eq!(sender.people().await[0].name, "Ana");

    for told in [&mut sender_told, &mut recipient_told] {
        let notices = notices(told);
        assert_eq!(notices.len(), 1, "{notices:?}");
        assert!(!notices[0].contains("SECRET-PLAN"));
    }

    let cancel = CancelShare { id: made.id };
    assert!(matches!(
        api_error(sender.client().call(&cancel).await),
        ApiError::Conflict { .. }
    ));
}

#[tokio::test]
async fn nothing_is_sent_before_approval() {
    let sender = Harness::new().await;
    let peer = Peer::new().await;
    let (_, ticket) = sender.share_of("hi").await;

    let mut line = peer.ask_as(&sender, &ticket.secret, Some("Thingy")).await;
    assert_eq!(line.reply().await, Some(PeerReply::Waiting));
    // A receipt before the copy does not count as one.
    write_frame(&mut line.send, &PeerReceipt {})
        .await
        .expect("sent");
    let request = sender.request().await;
    let early = timeout(
        Duration::from_millis(100),
        read_frame::<PeerReply>(&mut line.recv),
    );
    assert!(early.await.is_err(), "the sender said more than Waiting");

    sender.answer(request.id, true, None).await;
    assert_eq!(texts(&line.copy().await), [(Speaker::User, "hi")]);
}

#[tokio::test]
async fn a_second_key_is_refused_after_approval() {
    let sender = Harness::new().await;
    let (_, ticket) = sender.share_of("hi").await;
    let (first, second, late) = tokio::join!(Peer::new(), Peer::new(), Peer::new());

    let mut approved = first.ask(&sender, &ticket.secret).await;
    assert_eq!(approved.reply().await, Some(PeerReply::Waiting));
    let request = sender.request().await;
    let mut waiting = second.ask(&sender, &ticket.secret).await;
    assert_eq!(waiting.reply().await, Some(PeerReply::Waiting));

    sender.answer(request.id, true, None).await;
    approved.copy().await;
    assert_eq!(waiting.reply().await, Some(PeerReply::Unavailable));
    let mut line = late.ask(&sender, &ticket.secret).await;
    assert_eq!(line.reply().await, Some(PeerReply::Unavailable));
    assert!(sender.requests().await.is_empty());

    // The other request went away with the approval.
    let again = AnswerShareRequest {
        id: request.id,
        approve: true,
        save_as: None,
    };
    let again = sender.client().call(&again).await;
    assert_eq!(api_error(again), ApiError::NotFound {});
}

#[tokio::test]
async fn two_approvals_at_once_bind_one_key() {
    let sender = Harness::new().await;
    let (_, ticket) = sender.share_of("hi").await;
    let peers = [Peer::new().await, Peer::new().await];
    let mut lines = Vec::new();

    for peer in &peers {
        let mut line = peer.ask(&sender, &ticket.secret).await;
        assert_eq!(line.reply().await, Some(PeerReply::Waiting));
        lines.push(line);
    }

    let requests = sender.requests().await;
    let approve = |request: &ShareRequest| AnswerShareRequest {
        id: request.id,
        approve: true,
        save_as: None,
    };
    let (one, two) = (approve(&requests[0]), approve(&requests[1]));
    let client = sender.client();
    let (one, two) = tokio::join!(client.call(&one), client.call(&two));
    assert_ne!(one.is_ok(), two.is_ok(), "one approval wins");

    let mut copies = 0;

    for line in &mut lines {
        match line.reply().await {
            Some(PeerReply::Copy(_)) => copies += 1,
            other => assert_eq!(other, Some(PeerReply::Unavailable)),
        }
    }

    assert_eq!(copies, 1);
}

#[tokio::test]
async fn a_refused_key_stays_refused_and_others_can_still_ask() {
    let (sender, recipient) = two_servers().await;
    let (made, ticket) = sender.share_of("hi").await;
    recipient.open(&ticket).await;
    let request = sender.request().await;

    sender.answer(request.id, false, None).await;
    recipient.incoming_in(IncomingState::Unavailable).await;
    assert!(sender.requests().await.is_empty());
    assert_eq!(sender.state(made.id).await, ShareState::Open);

    // Opening the link again tries again, and is refused again.
    let again = recipient.open(&ticket).await;
    assert_eq!(again.state, IncomingState::Waiting);
    recipient.incoming_in(IncomingState::Unavailable).await;
    assert!(sender.requests().await.is_empty());

    let mut line = Peer::new().await.ask(&sender, &ticket.secret).await;
    assert_eq!(line.reply().await, Some(PeerReply::Waiting));
}

#[tokio::test]
async fn wrong_expired_cancelled_and_used_links_look_the_same() {
    let peer = Peer::new().await;
    let expired = async {
        let brief = Harness::with(Setup {
            times: ShareTimes {
                life: Duration::from_secs(1),
                ..ShareTimes::default()
            },
            ..Setup::default()
        })
        .await;
        // It expires while its request waits.
        let (_, ticket) = brief.share_of("one").await;
        let mut line = peer.ask(&brief, &ticket.secret).await;
        assert_eq!(line.reply().await, Some(PeerReply::Waiting));
        assert_eq!(line.reply().await, Some(PeerReply::Unavailable));
        assert!(brief.requests().await.is_empty());
        (brief, ticket)
    };
    let cancelled_and_used = async {
        let sender = Harness::new().await;
        let (cancelled, cancelled_ticket) = sender.share_of("two").await;
        let mut line = peer.ask(&sender, &cancelled_ticket.secret).await;
        assert_eq!(line.reply().await, Some(PeerReply::Waiting));
        let cancel = CancelShare { id: cancelled.id };
        sender.client().call(&cancel).await.expect("cancelled");
        assert_eq!(line.reply().await, Some(PeerReply::Unavailable));

        let (used, used_ticket) = sender.share_of("three").await;
        let mut line = peer.ask(&sender, &used_ticket.secret).await;
        assert_eq!(line.reply().await, Some(PeerReply::Waiting));
        let request = sender.request().await;
        sender.answer(request.id, true, None).await;
        line.copy().await;
        write_frame(&mut line.send, &PeerReceipt {})
            .await
            .expect("sent");
        sender.share_in(used.id, ShareState::Delivered).await;
        (sender, cancelled_ticket, used_ticket)
    };
    let ((brief, expired_ticket), (sender, cancelled_ticket, used_ticket)) =
        tokio::join!(expired, cancelled_and_used);

    for (server, secret) in [
        (&sender, &ShareSecret([9; 32])),
        (&sender, &cancelled_ticket.secret),
        (&sender, &used_ticket.secret),
        (&brief, &expired_ticket.secret),
    ] {
        let mut line = peer.ask(server, secret).await;
        assert_eq!(line.reply().await, Some(PeerReply::Unavailable));
        assert_eq!(line.reply().await, None);
    }
}

#[tokio::test]
async fn deleting_the_chat_ends_its_request() {
    let sender = Harness::new().await;
    let peer = Peer::new().await;
    let (made, ticket) = sender.share_of("hi").await;
    let mut line = peer.ask(&sender, &ticket.secret).await;
    assert_eq!(line.reply().await, Some(PeerReply::Waiting));

    let delete = DeleteSession {
        id: made.session_id.to_string(),
    };
    sender.client().call(&delete).await.expect("deleted");

    assert_eq!(line.reply().await, Some(PeerReply::Unavailable));
    assert!(sender.requests().await.is_empty());

    // The server deletes chats itself too, such as old alerts.
    let (made, ticket) = sender.share_of("hi").await;
    let mut line = peer.ask(&sender, &ticket.secret).await;
    assert_eq!(line.reply().await, Some(PeerReply::Waiting));
    let deleted = sender.user.delete_session(made.session_id).await;
    assert!(deleted.expect("the store"));
    assert_eq!(line.reply().await, Some(PeerReply::Unavailable));
}

#[tokio::test]
async fn a_lost_receipt_lets_the_same_key_fetch_again() {
    let sender = Harness::new().await;
    let peer = Peer::new().await;
    let (made, ticket) = sender.share_of("hi").await;
    let mut line = peer.ask(&sender, &ticket.secret).await;
    assert_eq!(line.reply().await, Some(PeerReply::Waiting));
    let request = sender.request().await;
    sender.answer(request.id, true, None).await;
    let copy = line.copy().await;
    line.connection.close(0u32.into(), b"");
    assert_eq!(sender.state(made.id).await, ShareState::Bound);

    let mut line = peer.ask(&sender, &ticket.secret).await;
    assert_eq!(line.copy().await, copy);
    write_frame(&mut line.send, &PeerReceipt {})
        .await
        .expect("sent");
    // The share is used now.
    assert_eq!(line.reply().await, Some(PeerReply::Unavailable));
    assert_eq!(sender.state(made.id).await, ShareState::Delivered);
}

#[tokio::test]
async fn the_recipient_sends_its_receipt_until_the_sender_has_it() {
    let recipient = Harness::new().await;
    let sender = Peer::new().await;
    recipient.knows(sender.0.addr());
    let ticket = sender.ticket(7);
    recipient.open(&ticket).await;

    // A sender that goes away while the request waits is dialed again.
    let (mut line, request) = sender.accept().await;
    assert_eq!(request.secret, ticket.secret);
    line.say(&PeerReply::Waiting).await;
    drop(line);
    let (mut line, _) = sender.accept().await;
    line.say(&PeerReply::Copy(copy_of("Trip", "first"))).await;
    let receipt = read_frame::<PeerReceipt>(&mut line.recv).await;
    assert!(receipt.expect("a frame").is_some());
    // The copy is stored before the receipt goes out.
    let ready = recipient.incoming_in(IncomingState::Ready).await;
    // The sender goes away before it says it has the receipt, and the
    // recipient restarts.
    drop(line);
    let recipient = recipient.stop().await.start().await;
    recipient.knows(sender.0.addr());

    let mut line = loop {
        // A dial from before the restart may still be in line.
        let (mut line, _) = sender.accept().await;
        let copy = PeerReply::Copy(copy_of("Trip", "second"));
        if write_frame(&mut line.send, &copy).await.is_ok()
            && let Ok(Some(PeerReceipt {})) = read_frame(&mut line.recv).await
        {
            break line;
        }
    };
    line.say(&PeerReply::Unavailable).await;
    line.connection.closed().await;
    // The first copy stays, and nothing more is asked.
    assert_eq!(recipient.incoming_in(IncomingState::Ready).await, ready);
}

#[tokio::test]
async fn a_sender_that_takes_no_receipt_does_not_hold_the_recipient() {
    let recipient = Harness::with(Setup {
        times: ShareTimes {
            redial: Duration::from_millis(20),
            receipt: Duration::from_millis(300),
            ..ShareTimes::default()
        },
        ..Setup::default()
    })
    .await;
    let sender = Peer::that_stops_reading().await;
    recipient.knows(sender.0.addr());
    recipient.open(&sender.ticket(7)).await;

    let incoming = sender.0.accept().await.expect("an open endpoint");
    let connection = incoming.await.expect("a connection");
    // Reading the request would let the recipient send more.
    let (mut send, _recv) = connection.accept_bi().await.expect("a stream");
    let copy = PeerReply::Copy(copy_of("Trip", "hi"));

    for reply in [PeerReply::Nonce(NONCE), copy] {
        write_frame(&mut send, &reply).await.expect("sent");
    }

    recipient.incoming_in(IncomingState::Ready).await;

    timeout(Duration::from_secs(3), connection.closed())
        .await
        .expect("the recipient gives this connection up");
    timeout(WAIT, sender.0.accept())
        .await
        .expect("the receipt is tried again");
}

#[tokio::test]
async fn a_waiting_request_survives_a_restart_of_either_server() {
    let (sender, recipient) = two_servers().await;
    let (made, ticket) = sender.share_of("hi").await;
    let opened = recipient.open(&ticket).await;
    let request = sender.request().await;

    // The recipient asks again with the same code, which is no other request.
    let recipient = recipient.stop().await.start().await;
    recipient.knows(sender.endpoint().addr());
    let mut line = sender.app.notifications.subscribe();
    assert_eq!(recipient.code(opened.id, None).await, request.code);
    let recipient = recipient.stop().await;
    let sender = sender.stop().await.start().await;
    assert_eq!(sender.requests().await, std::slice::from_ref(&request));
    assert_eq!(notices(&mut line), [""; 0]);
    // Approved while the recipient is away.
    sender.answer(request.id, true, None).await;
    let recipient = recipient.start().await;
    recipient.knows(sender.endpoint().addr());

    let ready = recipient.incoming_in(IncomingState::Ready).await;
    assert_eq!((ready.id, ready.code), (opened.id, Some(request.code)));
    sender.share_in(made.id, ShareState::Delivered).await;
}

#[tokio::test]
async fn an_approved_server_that_dials_again_keeps_its_code() {
    let sender = Harness::new().await;
    let peer = Peer::new().await;
    let (_, ticket) = sender.share_of("hi").await;
    let commitment = NONCE.commitment(&peer.0.id(), &sender.endpoint().id());
    let mut line = peer
        .request(&sender, &ticket.secret, commitment.clone(), None)
        .await;
    let nonce = line.nonce().await;
    line.reveal(&NONCE).await;
    assert_eq!(line.reply().await, Some(PeerReply::Waiting));
    let request = sender.request().await;
    drop(line);

    sender.answer(request.id, true, None).await;
    let sender = sender.stop().await.start().await;

    let mut line = peer
        .request(&sender, &ticket.secret, commitment, None)
        .await;
    assert_eq!(line.nonce().await, nonce);
    line.reveal(&NONCE).await;
    assert_eq!(texts(&line.copy().await), [(Speaker::User, "hi")]);
}

#[tokio::test]
async fn a_server_between_the_two_gets_other_codes_on_each_side() {
    let (sender, recipient) = tokio::join!(Harness::new(), Harness::new());
    let between = Peer::new().await;
    recipient.knows(between.0.addr());
    let (_, real) = sender.share_of("hi").await;
    // The recipient got a link to the one between, which has the real one.
    let opened = recipient.open(&between.ticket(7)).await;
    let (mut to_recipient, asked) = between.accept_request().await;

    // It can pass on what each side says, but the values name the servers.
    let mut to_sender = between
        .request(&sender, &real.secret, asked.commitment, None)
        .await;
    let nonce = to_sender.nonce().await;
    to_recipient.say(&PeerReply::Nonce(nonce)).await;
    let reveal = read_frame::<PeerReveal>(&mut to_recipient.recv).await;
    let reveal = reveal.expect("a frame").expect("the recipient's nonce");
    to_sender.reveal(&reveal.nonce).await;
    assert_eq!(to_sender.reply().await, Some(PeerReply::Unavailable));
    assert!(sender.requests().await.is_empty());

    // Nor does it help to know the recipient's nonce before it asks for itself.
    let commitment = reveal
        .nonce
        .commitment(&between.0.id(), &sender.endpoint().id());
    let mut to_sender = between
        .request(&sender, &real.secret, commitment, None)
        .await;
    to_sender.nonce().await;
    to_sender.reveal(&reveal.nonce).await;
    assert_eq!(to_sender.reply().await, Some(PeerReply::Waiting));

    let request = sender.request().await;
    assert_ne!(recipient.code(opened.id, None).await, request.code);
}

#[tokio::test]
async fn a_nonce_that_does_not_fit_is_refused_and_not_shown() {
    let sender = Harness::new().await;
    let mut told = sender.app.notifications.subscribe();
    let peer = Peer::new().await;
    let (made, ticket) = sender.share_of("hi").await;
    let (peer_id, sender_id) = (peer.0.id(), sender.endpoint().id());

    // Another nonce, and the right one for other servers.
    for commitment in [
        ShareNonce([6; 32]).commitment(&peer_id, &sender_id),
        NONCE.commitment(&sender_id, &peer_id),
    ] {
        let mut line = peer
            .request(&sender, &ticket.secret, commitment, None)
            .await;
        line.nonce().await;
        line.reveal(&NONCE).await;
        assert_eq!(line.reply().await, Some(PeerReply::Unavailable));
        assert_eq!(line.reply().await, None);
    }

    assert!(sender.requests().await.is_empty());
    assert_eq!(notices(&mut told), [""; 0]);
    // It can still ask as it should.
    let mut line = peer.ask(&sender, &ticket.secret).await;
    assert_eq!(line.reply().await, Some(PeerReply::Waiting));
    assert_eq!(sender.request().await.share_id, made.id);
}

#[tokio::test]
async fn the_recipient_takes_one_nonce_for_each_of_its_own() {
    let recipient = Harness::new().await;
    let sender = Peer::new().await;
    recipient.knows(sender.0.addr());
    let ticket = sender.ticket(7);
    let opened = recipient.open(&ticket).await;
    let (mut line, first) = sender.accept_request().await;

    // No code before the other server says something.
    let waiting = recipient.incoming_share(opened.id).await.expect("it waits");
    assert_eq!(
        (waiting.state, waiting.code),
        (IncomingState::Waiting, None)
    );

    line.say(&PeerReply::Nonce(NONCE)).await;
    let shown = read_frame::<PeerReveal>(&mut line.recv).await;
    let shown = shown
        .expect("a frame")
        .expect("the recipient's nonce")
        .nonce;
    let code_of = |requester_nonce: &ShareNonce, sender_nonce: &ShareNonce| {
        let handshake = ShareHandshake {
            sender: &sender.0.id(),
            requester: &recipient.endpoint().id(),
            secret: &ticket.secret,
            requester_nonce,
            sender_nonce,
        };
        handshake.code()
    };
    let code = recipient.code(opened.id, None).await;
    assert_eq!(code, code_of(&shown, &NONCE));
    drop(line);

    // It asks the same way again. Another answer now does not count: it starts over.
    let other = ShareNonce([6; 32]);
    let (mut line, second) = sender.accept_request().await;
    assert_eq!(second.commitment, first.commitment);
    line.say(&PeerReply::Nonce(other.clone())).await;
    assert_eq!(
        read_frame::<PeerReveal>(&mut line.recv)
            .await
            .ok()
            .flatten(),
        None
    );

    let (mut line, third) = sender.accept_request().await;
    assert_ne!(third.commitment, first.commitment);
    let waiting = recipient.incoming_share(opened.id).await.expect("it waits");
    assert_eq!(waiting.code, None);
    line.say(&PeerReply::Nonce(other.clone())).await;
    let fresh = read_frame::<PeerReveal>(&mut line.recv).await;
    let fresh = fresh.expect("a frame").expect("a new nonce").nonce;
    assert_ne!(fresh, shown);
    assert_eq!(
        recipient.code(opened.id, None).await,
        code_of(&fresh, &other)
    );

    // Nor does a copy count that comes before the nonces.
    let eager = recipient.open(&sender.ticket(8)).await;
    let mut line = loop {
        let (line, request) = sender.accept_request().await;
        if request.secret == sender.ticket(8).secret {
            break line;
        }
    };
    line.say(&PeerReply::Copy(copy_of("Trip", "hi"))).await;
    recipient
        .until(async || {
            let share = recipient.incoming_share(eager.id).await?;
            (share.state == IncomingState::Unavailable).then_some(())
        })
        .await;
}

#[tokio::test]
async fn an_approval_is_for_the_code_that_the_user_saw() {
    let sender = Harness::new().await;
    let mut told = sender.app.notifications.subscribe();
    let peer = Peer::new().await;
    let (made, ticket) = sender.share_of("hi").await;
    let mut line = peer.ask(&sender, &ticket.secret).await;
    assert_eq!(line.reply().await, Some(PeerReply::Waiting));
    let seen = sender.request().await;

    let nonce = ShareNonce([6; 32]);
    let commitment = nonce.commitment(&peer.0.id(), &sender.endpoint().id());
    let mut line = peer
        .request(&sender, &ticket.secret, commitment, None)
        .await;
    line.nonce().await;
    // It is gone before the new one has a code.
    assert!(sender.requests().await.is_empty());

    for id in [seen.id, Uuid::new_v4()] {
        let approve = AnswerShareRequest {
            id,
            approve: true,
            save_as: None,
        };
        let refusal = api_error(sender.client().call(&approve).await);
        assert_eq!(refusal, ApiError::NotFound {});
    }

    assert_eq!(sender.state(made.id).await, ShareState::Open);
    line.reveal(&nonce).await;
    assert_eq!(line.reply().await, Some(PeerReply::Waiting));
    let now = sender.request().await;
    assert_ne!((now.id, &now.code), (seen.id, &seen.code));
    // However often a server starts over, the user has one notice of it.
    assert_eq!(notices(&mut told).len(), 1);

    sender.answer(now.id, true, None).await;
    assert_eq!(texts(&line.copy().await), [(Speaker::User, "hi")]);
}

#[tokio::test]
async fn an_approval_is_for_one_user_of_a_server() {
    let sender = Harness::new().await;
    let peer = Peer::new().await;
    let (ana, bob) = (ShareNonce([6; 32]), ShareNonce([7; 32]));
    let (made, ticket) = sender.share_of("hi").await;
    let (line, reply) = peer.asks_with(1, &ana, &sender, &ticket.secret).await;
    assert_eq!(reply, Some(PeerReply::Waiting));
    let approved = sender.request().await;
    drop(line);
    // Approved while that server is away.
    sender.answer(approved.id, true, None).await;
    let sender = sender.stop().await.start().await;

    // The other user comes first, also as one who says to be the approved one.
    for asker in [2, 1] {
        let (_, reply) = peer.asks_with(asker, &bob, &sender, &ticket.secret).await;
        assert_eq!(reply, Some(PeerReply::Unavailable));
    }

    // The approved one has its copy, and nobody else has it before the receipt.
    let (_waits, reply) = peer.asks_with(1, &ana, &sender, &ticket.secret).await;
    assert!(matches!(reply, Some(PeerReply::Copy(_))), "{reply:?}");
    let (_, reply) = peer.asks_with(2, &bob, &sender, &ticket.secret).await;
    assert_eq!(reply, Some(PeerReply::Unavailable));
    let (mut line, reply) = peer.asks_with(1, &ana, &sender, &ticket.secret).await;
    assert!(matches!(reply, Some(PeerReply::Copy(_))), "{reply:?}");
    write_frame(&mut line.send, &PeerReceipt {})
        .await
        .expect("sent");
    sender.share_in(made.id, ShareState::Delivered).await;
}

#[tokio::test]
async fn a_link_for_a_saved_person_is_for_the_first_who_shows_their_nonce() {
    let sender = Harness::new().await;
    let peer = Peer::new().await;
    let (_, ticket) = sender.share_of("first").await;
    let (_line, _) = peer.asks_with(1, &NONCE, &sender, &ticket.secret).await;
    let request = sender.request().await;
    sender.answer(request.id, true, Some("Ana")).await;
    let people = sender.people().await;
    let chat = sender.chat_of(vec![asked("second")]).await;
    let (_, ticket) = sender.share(chat, Some(people[0].id)).await;

    let (ana, bob) = (ShareNonce([6; 32]), ShareNonce([7; 32]));
    let commitment = ana.commitment(&peer.0.id(), &sender.endpoint().id());
    let mut silent = peer
        .request_of(1, &sender, &ticket.secret, commitment, None)
        .await;
    silent.nonce().await;
    let (_line, reply) = peer.asks_with(2, &bob, &sender, &ticket.secret).await;
    assert!(matches!(reply, Some(PeerReply::Copy(_))), "{reply:?}");
    silent.reveal(&ana).await;
    assert_eq!(silent.reply().await, None);

    let (_, reply) = peer.asks_with(1, &ana, &sender, &ticket.secret).await;
    assert_eq!(reply, Some(PeerReply::Unavailable));
    let (_, reply) = peer.asks_with(2, &bob, &sender, &ticket.secret).await;
    assert!(matches!(reply, Some(PeerReply::Copy(_))), "{reply:?}");
}

/// What `user` of `server` has of the link they opened, once it is settled.
async fn settled(server: &Harness, user: &User) -> IncomingState {
    let state = async || {
        let shares = server.app.shares().incoming(user, None).await;
        let share = shares.expect("the opened shares").pop();
        share.expect("one share").state
    };
    server
        .until(async || Some(state().await).filter(|state| *state != IncomingState::Waiting))
        .await
}

#[tokio::test]
async fn two_users_of_one_server_ask_beside_each_other() {
    for approves_first in [true, false] {
        let (sender, recipient) = two_servers().await;
        let (made, ticket) = sender.share_of("hi").await;
        let bob = recipient.other().await;
        let first = recipient.open(&ticket).await;
        let first_request = sender.request().await;
        assert_eq!(first_request.code, recipient.code(first.id, None).await);
        let shares = recipient.app.shares();
        shares
            .open(&bob, &ticket.app_url())
            .await
            .expect("it opens");
        let both = sender
            .until(async || Some(sender.requests().await).filter(|all| all.len() == 2))
            .await;
        // Neither replaced the other.
        assert!(both.contains(&first_request), "{both:?}");
        let second_request = both.iter().find(|request| request.id != first_request.id);
        let second_request = second_request.expect("the other request");
        assert_ne!(second_request.card, first_request.card);

        let recipient = recipient.stop().await;
        let approved = match approves_first {
            true => first_request.id,
            false => second_request.id,
        };
        sender.answer(approved, true, None).await;
        let sender = sender.stop().await.start().await;
        let recipient = recipient.start().await;
        recipient.knows(sender.endpoint().addr());

        let bob = recipient.other().await;
        let states = (
            settled(&recipient, &recipient.user).await,
            settled(&recipient, &bob).await,
        );
        let expected = match approves_first {
            true => (IncomingState::Ready, IncomingState::Unavailable),
            false => (IncomingState::Unavailable, IncomingState::Ready),
        };
        assert_eq!(states, expected);
        sender.share_in(made.id, ShareState::Delivered).await;
    }
}

#[tokio::test]
async fn a_refusal_is_for_one_user_of_a_server() {
    let sender = Harness::new().await;
    let peer = Peer::new().await;
    let (_, ticket) = sender.share_of("hi").await;
    let (ana, bob) = (ShareNonce([6; 32]), ShareNonce([7; 32]));
    let (mut refused, _) = peer.asks_with(1, &ana, &sender, &ticket.secret).await;
    let request = sender.request().await;
    let (mut waiting, reply) = peer.asks_with(2, &bob, &sender, &ticket.secret).await;
    assert_eq!(reply, Some(PeerReply::Waiting));

    sender.answer(request.id, false, None).await;
    assert_eq!(refused.reply().await, Some(PeerReply::Unavailable));
    // Nor does another nonce help.
    let (_, reply) = peer.asks_with(1, &NONCE, &sender, &ticket.secret).await;
    assert_eq!(reply, Some(PeerReply::Unavailable));

    let request = sender.request().await;
    sender.answer(request.id, true, None).await;
    assert_eq!(texts(&waiting.copy().await), [(Speaker::User, "hi")]);
}

#[tokio::test]
async fn a_request_has_one_code_for_as_long_as_it_has_its_id() {
    let sender = Harness::new().await;
    let peer = Peer::new().await;
    let (_, ticket) = sender.share_of("hi").await;
    let commitment = |nonce: &ShareNonce| nonce.commitment(&peer.0.id(), &sender.endpoint().id());
    let other = ShareNonce([6; 32]);
    let mut late = peer
        .request(&sender, &ticket.secret, commitment(&NONCE), None)
        .await;
    let old = late.nonce().await;

    // It starts over, and then again as it was.
    let mut between = peer
        .request(&sender, &ticket.secret, commitment(&other), None)
        .await;
    between.nonce().await;
    let mut line = peer
        .request(&sender, &ticket.secret, commitment(&NONCE), None)
        .await;
    assert_ne!(line.nonce().await, old);
    line.reveal(&NONCE).await;
    assert_eq!(line.reply().await, Some(PeerReply::Waiting));
    let seen = sender.request().await;

    late.reveal(&NONCE).await;
    assert_eq!(late.reply().await, None);
    assert_eq!(sender.requests().await, [seen]);
}

#[tokio::test]
async fn one_server_starts_a_request_over_only_so_often() {
    let sender = Harness::new().await;
    let mut told = sender.app.notifications.subscribe();
    let peer = Peer::new().await;
    let (_, ticket) = sender.share_of("hi").await;
    let mut cards = Vec::new();

    for turn in 0..16 {
        let (_, reply) = peer
            .asks_with(1, &ShareNonce([turn; 32]), &sender, &ticket.secret)
            .await;
        assert_eq!(reply, Some(PeerReply::Waiting));
        cards.push(sender.request().await.card);
    }

    // Each is the same request to the user, with one notice.
    cards.dedup();
    assert_eq!(cards.len(), 1);
    assert_eq!(notices(&mut told).len(), 1);
    let last = sender.request().await;

    // Nor does it help to name another user. Nothing is written or told.
    for asker in [1, 2] {
        let (_, reply) = peer
            .asks_with(asker, &ShareNonce([99; 32]), &sender, &ticket.secret)
            .await;
        assert_eq!(reply, Some(PeerReply::Unavailable));
    }

    assert_eq!(sender.requests().await, [last]);
    assert!(told.is_empty());
    // The last one still works, and so do other servers.
    let (_line, reply) = peer
        .asks_with(1, &ShareNonce([15; 32]), &sender, &ticket.secret)
        .await;
    assert_eq!(reply, Some(PeerReply::Waiting));
    let mut line = Peer::new().await.ask(&sender, &ticket.secret).await;
    assert_eq!(line.reply().await, Some(PeerReply::Waiting));
}

#[tokio::test]
async fn a_person_who_opens_a_link_a_few_times_gets_the_copy() {
    let (sender, recipient) = two_servers().await;
    let (_, ticket) = sender.share_of("hi").await;
    let mut opened = recipient.open(&ticket).await;
    let mut request = sender.request().await;

    for _ in 0..5 {
        let discard = AnswerIncomingShare {
            id: opened.id,
            add: false,
        };
        recipient.client().call(&discard).await.expect("discarded");
        opened = recipient.open(&ticket).await;
        let old = request.clone();
        request = sender
            .until(async || {
                let now = sender.requests().await.pop()?;
                (now.id != old.id).then_some(now)
            })
            .await;
        assert_eq!(request.card, old.card);
        assert_ne!(request.code, old.code);
    }

    assert_eq!(recipient.code(opened.id, None).await, request.code);
    sender.answer(request.id, true, None).await;
    recipient.incoming_in(IncomingState::Ready).await;
}

#[tokio::test]
async fn opening_a_link_twice_makes_one_incoming_share() {
    let (sender, recipient) = two_servers().await;
    let (_, ticket) = sender.share_of("hi").await;

    let (first, second) = tokio::join!(recipient.open(&ticket), recipient.open(&ticket));
    assert_eq!(first.id, second.id);
    let request = sender.request().await;
    assert_eq!(recipient.code(first.id, None).await, request.code);
    let third = OpenShare {
        link: SecretText::new(ticket.app_url()),
    };
    let third = recipient.client().call(&third).await.expect("it opens");
    assert_eq!(
        (third.id, third.code.as_ref()),
        (first.id, Some(&request.code))
    );
    assert_eq!(recipient.incoming().await, [third]);
    assert_eq!(sender.requests().await.len(), 1);

    sender.answer(request.id, true, None).await;
    let ready = recipient.incoming_in(IncomingState::Ready).await;
    assert_eq!(recipient.open(&ticket).await, ready);

    // Another server's link with the same secret is another share.
    let forged = ShareTicket {
        server: SecretKey::generate().public(),
        ..ticket
    };
    assert_ne!(recipient.open(&forged).await.id, ready.id);
}

#[tokio::test]
async fn opening_a_link_of_the_same_server_or_another_address_is_refused() {
    let sender = Harness::new().await;
    let (_, ticket) = sender.share_of("hi").await;
    let app = ticket.app_url();
    let on = |page: &str| app.replace("thingy://share", page);

    for (link, says) in [
        (on("https://chat.example.com/s"), "from this server"),
        (
            on("https://any.example.org:8443/thingy/s/"),
            "from this server",
        ),
        (on("http://chat.example.com/s"), "not a share link"),
        (on("https://ana@chat.example.com/s"), "not a share link"),
        (on("https://chat.example.com/x"), "not a share link"),
        ("https://example.com/s#abc".into(), "not a share link"),
        (app.clone(), "from this server"),
    ] {
        let open = OpenShare {
            link: SecretText::new(link),
        };
        let refusal = api_error(sender.client().call(&open).await);
        assert!(
            matches!(&refusal, ApiError::BadRequest { message } if message.contains(says)),
            "{refusal:?}"
        );
    }

    assert!(sender.incoming().await.is_empty());
    assert!(sender.requests().await.is_empty());
}

#[tokio::test]
async fn a_saved_person_needs_no_approval_and_others_cannot_use_their_link() {
    let (sender, recipient) = two_servers().await;
    let (_, ticket) = sender.share_of("first").await;
    recipient.open(&ticket).await;
    let request = sender.request().await;
    sender.answer(request.id, true, Some(" Ana ")).await;
    let first = recipient.incoming_in(IncomingState::Ready).await;
    let people = sender.people().await;
    assert_eq!(people[0].name, "Ana");

    let chat = sender.chat_of(vec![asked("second")]).await;
    let (made, ticket) = sender.share(chat, Some(people[0].id)).await;
    assert_eq!(made.state, ShareState::Bound);
    let mut line = Peer::new().await.ask(&sender, &ticket.secret).await;
    assert_eq!(line.reply().await, Some(PeerReply::Unavailable));
    let opened = recipient.open(&ticket).await;
    sender.share_in(made.id, ShareState::Delivered).await;
    assert!(sender.requests().await.is_empty());
    let second = recipient.incoming_share(opened.id).await;
    let copy = second.and_then(|share| share.copy).expect("a copy");
    assert_eq!(texts(&copy), [(Speaker::User, "second")]);
    assert_eq!(recipient.incoming_share(first.id).await, Some(first));

    // Their open link still asks, under the saved name.
    let (open, ticket) = sender.share_of("third").await;
    recipient.open(&ticket).await;
    assert_eq!(sender.request().await.person.as_deref(), Some("Ana"));

    // Forgetting them cancels what they have not fetched, and only that.
    let (undelivered, ticket) = sender.share(chat, Some(people[0].id)).await;
    let remove = RemoveSharePerson { id: people[0].id };
    sender.client().call(&remove).await.expect("removed");
    assert!(sender.people().await.is_empty());
    assert_eq!(sender.state(undelivered.id).await, ShareState::Cancelled);
    assert_eq!(sender.state(made.id).await, ShareState::Delivered);
    assert_eq!(sender.state(open.id).await, ShareState::Open);
    let late = recipient.open(&ticket).await;
    recipient
        .until(async || {
            let incoming = recipient.incoming().await;
            let late = incoming.into_iter().find(|share| share.id == late.id);
            late.filter(|share| share.state == IncomingState::Unavailable)
        })
        .await;
    let again = api_error(sender.client().call(&remove).await);
    assert_eq!(again, ApiError::NotFound {});
}

#[tokio::test]
async fn requests_and_people_of_another_account_are_not_found() {
    let sender = Harness::new().await;
    let (_, ticket) = sender.share_of("hi").await;
    let mut line = Peer::new().await.ask(&sender, &ticket.secret).await;
    assert_eq!(line.reply().await, Some(PeerReply::Waiting));
    let request = sender.request().await;
    let other = sender.other().await;
    let shares = sender.app.shares();

    assert!(shares.requests(&other).await.expect("theirs").is_empty());

    for approve in [true, false] {
        let answered = shares
            .answer_request(&other, request.id, approve, Some("Me".into()))
            .await;
        assert_eq!(answered, Err(ApiError::NotFound {}));
    }

    sender.answer(request.id, true, Some("Ana")).await;
    let person = sender.people().await[0].id;
    assert!(shares.people(&other).await.expect("theirs").is_empty());
    assert_eq!(
        shares.remove_person(&other, person).await,
        Err(ApiError::NotFound {})
    );
    assert_eq!(sender.people().await.len(), 1);
}

#[tokio::test]
async fn a_peer_key_cannot_call_the_app_requests() {
    let sender = Harness::new().await;
    let peer = Peer::new().await;
    let (_, ticket) = sender.share_of("hi").await;
    let mut line = peer.ask(&sender, &ticket.secret).await;
    assert_eq!(line.reply().await, Some(PeerReply::Waiting));
    let request = sender.request().await;
    sender.answer(request.id, true, Some("Ana")).await;
    line.copy().await;

    // Approved and saved, the key still opens nothing else.
    let server = sender.endpoint().addr();
    let app = Client::with_endpoint(peer.0.clone(), server, peer.0.secret_key().clone());
    let sessions = api_error(app.call(&ListSessions {}).await);
    assert_eq!(sessions, ApiError::Unauthorized {});
    let requests = api_error(app.call(&ListShareRequests {}).await);
    assert_eq!(requests, ApiError::Unauthorized {});

    // Nor does either protocol take what the other does.
    let http = b"POST /v1/ListSessions HTTP/1.1\r\ncontent-length: 0\r\n\r\n";
    let mut line = peer.dial(&sender, SHARE_ALPN).await;
    line.send.write_all(http).await.expect("sent");
    assert_eq!(line.reply().await, None);
    let mut line = peer.dial(&sender, IROH_ALPN).await;
    let asked = PeerRequest {
        secret: ticket.secret,
        commitment: ShareCommitment([0; 32]),
        asker: ShareAsker([1; 32]),
        name: None,
    };
    write_frame(&mut line.send, &asked).await.expect("sent");
    line.send.finish().expect("finished");
    assert_eq!(line.reply().await, None);
}

#[tokio::test]
async fn a_peer_that_breaks_the_rules_is_dropped() {
    let sender = Harness::new().await;
    let peer = Peer::new().await;
    let (_, ticket) = sender.share_of("hi").await;

    // One byte more than a request may take, of which nothing follows.
    let mut line = peer.dial(&sender, SHARE_ALPN).await;
    line.send.write_u32(4 * 1024 + 1).await.expect("sent");
    assert_eq!(line.reply().await, None);

    // A name that is too long goes with its whole request.
    let long = "a".repeat(4 * 1024);
    let mut line = peer.ask_as(&sender, &ticket.secret, Some(&long)).await;
    assert_eq!(line.reply().await, None);
    assert!(sender.requests().await.is_empty());

    // The same key asking again takes the place of its older connection.
    let mut older = peer.ask(&sender, &ticket.secret).await;
    assert_eq!(older.reply().await, Some(PeerReply::Waiting));
    let mut newer = peer.ask(&sender, &ticket.secret).await;
    assert_eq!(newer.reply().await, Some(PeerReply::Waiting));
    assert_eq!(older.reply().await, None);
    assert_eq!(sender.requests().await.len(), 1);

    // A second stream ends the connection.
    let (mut second, _recv) = newer.connection.open_bi().await.expect("a stream");
    second.write_all(b"x").await.expect("sent");
    assert_eq!(newer.reply().await, None);
}

// Many endpoints take a while to start on one thread.
#[tokio::test(flavor = "multi_thread")]
async fn one_link_holds_only_so_many_requests() {
    let sender = Harness::new().await;
    let mut told = sender.app.notifications.subscribe();
    let (_, ticket) = sender.share_of("hi").await;
    let asking = (0..34).map(async |_| {
        let mut line = Peer::new().await.ask(&sender, &ticket.secret).await;
        (line.reply().await, line)
    });

    let answered = join_all(asking).await;

    // The others get no answer.
    let waiting = answered
        .iter()
        .filter(|(reply, _)| *reply == Some(PeerReply::Waiting));
    assert_eq!(waiting.count(), 32);
    let silent = answered.iter().filter(|(reply, _)| reply.is_none());
    assert_eq!(silent.count(), 2);
    assert_eq!(sender.requests().await.len(), 32);
    // The user hears one time that the link is full.
    let notices = notices(&mut told);
    let full = notices
        .iter()
        .filter(|text| text.contains("make a new link"));
    assert_eq!((full.count(), notices.len()), (1, 33), "{notices:?}");
}

// Many endpoints take a while to start on one thread.
#[tokio::test(flavor = "multi_thread")]
async fn the_links_of_one_user_leave_room_for_the_others() {
    let sender = Harness::new().await;
    let peers = join_all((0..32).map(|_| Peer::new())).await;
    let mut held = Vec::new();

    // Each peer waits on both links, which is all that the user's links may hold.
    for text in ["one", "two"] {
        let (_, ticket) = sender.share_of(text).await;
        let asking = peers.iter().map(async |peer| {
            let mut line = peer.ask(&sender, &ticket.secret).await;
            assert_eq!(line.reply().await, Some(PeerReply::Waiting));
            line
        });
        held.extend(join_all(asking).await);
    }

    let (_, ticket) = sender.share_of("three").await;
    let mut line = peers[0].ask(&sender, &ticket.secret).await;
    assert_eq!(line.reply().await, None);

    // One of another user of the server.
    let (made, ticket) = sender.share_of("theirs").await;
    let mut db = sender.db.connection().await.expect("a connection");
    sqlx::query("UPDATE chat_shares SET user_id = 'bob' WHERE id = $1")
        .bind(made.id)
        .execute(&mut db)
        .await
        .expect("bob has it");
    let mut line = peers[0].ask(&sender, &ticket.secret).await;
    assert_eq!(line.reply().await, Some(PeerReply::Waiting));

    // One that leaves makes room.
    let (_, ticket) = sender.share_of("four").await;
    held.pop();
    let waits = async {
        while peers[1]
            .ask(&sender, &ticket.secret)
            .await
            .reply()
            .await
            .is_none()
        {}
    };
    timeout(WAIT, waits).await.expect("there is room again");
}

#[tokio::test]
async fn a_request_always_comes_with_its_notice() {
    let sender = Harness::new().await;
    let mut told = sender.app.notifications.subscribe();
    let (_, ticket) = sender.share_of("hi").await;
    let peers = join_all((0..24).map(|_| Peer::new())).await;
    let mut heard = 0;

    // Each leaves a little later, some while their request is saved.
    join_all(peers.iter().zip(0..).map(async |(peer, turn)| {
        let line = peer.ask(&sender, &ticket.secret).await;
        tokio::time::sleep(Duration::from_micros(500) * turn).await;
        line.connection.close(0u32.into(), b"");
    }))
    .await;
    // On a busy machine all of them can leave before any request is read.
    let mut stays = peers[0].ask(&sender, &ticket.secret).await;
    assert_eq!(stays.reply().await, Some(PeerReply::Waiting));

    sender
        .until(async || {
            let saved = sender.requests().await.len();
            heard += notices(&mut told).len();
            (saved == heard).then_some(())
        })
        .await;
}

#[tokio::test]
async fn one_key_holds_only_so_many_silent_connections() {
    let sender = Harness::new().await;
    let (_, ticket) = sender.share_of("hi").await;
    let peer = Peer::new().await;
    let silent = join_all((0..9).map(|_| peer.dial(&sender, SHARE_ALPN))).await;

    // One is closed at once, the others when their time is over.
    let closed = select_all(silent.iter().map(|line| Box::pin(line.connection.closed())));
    let soon = Duration::from_secs(5);
    timeout(soon, closed).await.expect("one too many is closed");
    let open = silent
        .iter()
        .filter(|line| line.connection.close_reason().is_none());
    assert_eq!(open.count(), 8);

    let mut line = Peer::new().await.ask(&sender, &ticket.secret).await;
    assert_eq!(line.reply().await, Some(PeerReply::Waiting));
}

// Many endpoints take a while to start on one thread.
#[tokio::test(flavor = "multi_thread")]
async fn silent_strangers_cannot_keep_others_out() {
    let sender = Harness::with(Setup {
        times: ShareTimes {
            // None of them goes by itself.
            request: Duration::from_secs(60),
            ..ShareTimes::default()
        },
        ..Setup::default()
    })
    .await;
    let (_, ticket) = sender.share_of("hi").await;
    let peers = join_all((0..8).map(|_| Peer::new())).await;
    let mut silent = Vec::new();

    // Every place there is, with as many as one key may have.
    for peer in &peers {
        silent.extend(join_all((0..8).map(|_| peer.dial(&sender, SHARE_ALPN))).await);
    }

    for gone in 1..=3 {
        let mut line = Peer::new().await.ask(&sender, &ticket.secret).await;
        assert_eq!(line.reply().await, Some(PeerReply::Waiting));

        // One of the first key's, the oldest, ends for each.
        let closed = silent
            .iter()
            .filter(|line| line.connection.close_reason().is_some());
        assert!(closed.count() <= gone);
    }

    let ended = select_all(silent.iter().map(|line| Box::pin(line.connection.closed())));
    let (_, which, _) = timeout(WAIT, ended).await.expect("an old one ends");
    assert!(which < 8, "a newer one ended first: {which}");
}

#[tokio::test]
async fn a_silent_stranger_loses_its_place() {
    let sender = Harness::with(Setup {
        times: ShareTimes {
            request: Duration::from_millis(300),
            ..ShareTimes::default()
        },
        ..Setup::default()
    })
    .await;
    let (_, ticket) = sender.share_of("hi").await;
    let peer = Peer::new().await;
    // As many as one key may have, half of them after their request.
    let commitment = ShareCommitment([0; 32]);
    let mut silent = join_all((0..4).map(|_| peer.dial(&sender, SHARE_ALPN))).await;
    let asked = (0..4).map(|_| peer.request(&sender, &ticket.secret, commitment.clone(), None));
    silent.extend(join_all(asked).await);

    let closed = join_all(silent.iter().map(|line| line.connection.closed()));
    timeout(Duration::from_secs(5), closed)
        .await
        .expect("silent connections are closed");
    assert!(sender.requests().await.is_empty());

    let mut line = peer.ask(&sender, &ticket.secret).await;
    assert_eq!(line.reply().await, Some(PeerReply::Waiting));
}

#[tokio::test]
async fn a_cancel_stops_a_copy_on_its_way_but_not_one_that_arrived() {
    let sender = Harness::new().await;
    let peer = Peer::new().await;
    // More than goes out before the peer reads any of it.
    let long = "a".repeat(3 * 1024 * 1024);
    let (first, ticket) = sender.share_of(&long).await;
    let mut line = peer.ask(&sender, &ticket.secret).await;
    assert_eq!(line.reply().await, Some(PeerReply::Waiting));
    let request = sender.request().await;
    sender.answer(request.id, true, None).await;
    // The copy is on its way once its first byte is here.
    line.recv.read_u8().await.expect("the copy starts");
    let cancel = CancelShare { id: first.id };
    sender.client().call(&cancel).await.expect("cancelled");
    let mut rest = Vec::new();
    let read = timeout(WAIT, AsyncReadExt::read_to_end(&mut line.recv, &mut rest)).await;
    let whole = read.expect("it ends in time").is_ok() && rest.len() > long.len();
    assert!(!whole, "the whole copy went out after the cancel");
    let cancelled = sender.made(first.id).await;
    assert_eq!(cancelled.state, ShareState::Cancelled);
    assert!(!cancelled.copy_sent);

    // The peer has this one before the cancel, so it is delivered.
    let (second, ticket) = sender.share_of("hi").await;
    let mut line = peer.ask(&sender, &ticket.secret).await;
    assert_eq!(line.reply().await, Some(PeerReply::Waiting));
    let request = sender.request().await;
    sender.answer(request.id, true, None).await;
    line.copy().await;
    let cancel = CancelShare { id: second.id };
    sender.client().call(&cancel).await.expect("cancelled");
    write_frame(&mut line.send, &PeerReceipt {})
        .await
        .expect("sent");
    sender.share_in(second.id, ShareState::Delivered).await;
}

#[tokio::test]
async fn a_cancel_after_the_copy_went_out_says_that_they_may_have_it() {
    let sender = Harness::new().await;
    let peer = Peer::new().await;
    let (made, ticket) = sender.share_of("hi").await;
    let mut line = peer.ask(&sender, &ticket.secret).await;
    assert_eq!(line.reply().await, Some(PeerReply::Waiting));
    let request = sender.request().await;
    sender.answer(request.id, true, None).await;
    line.copy().await;
    // It leaves with the copy and sends no receipt.
    drop(line);
    sender
        .until(async || sender.made(made.id).await.copy_sent.then_some(()))
        .await;
    let cancel = CancelShare { id: made.id };
    sender.client().call(&cancel).await.expect("cancelled");
    let cancelled = sender.made(made.id).await;
    assert_eq!(cancelled.state, ShareState::Cancelled);
    assert!(
        cancelled.copy_sent,
        "the app cannot say that they may have it"
    );
}

#[tokio::test]
async fn the_recipient_does_not_trust_the_copy() {
    let recipient = Harness::new().await;
    let sender = Peer::new().await;
    recipient.knows(sender.0.addr());
    let ticket = |byte| sender.ticket(byte);

    let opened = recipient.open(&ticket(1)).await;
    let (mut line, request) = sender.accept().await;
    // The default name of a server says nothing.
    assert_eq!(request.name, None);
    let title = format!("Trip\u{202E}\n{}", "x".repeat(1000));
    line.say(&PeerReply::Copy(copy_of(&title, CARD_REPLY)))
        .await;
    let ready = recipient.incoming_in(IncomingState::Ready).await;
    let copy = ready.copy.expect("a copy");
    let card = format!("Here:\n\n{NOTE}\n\nEnjoy.");
    assert_eq!(texts(&copy), [(Speaker::Assistant, card.as_str())]);
    assert!(copy.title.starts_with("Trip x"), "{:?}", copy.title);
    assert!(copy.title.chars().count() <= 200);

    // Text over the limit, a length over it, and bytes that are no reply.
    let long = "a".repeat(4 * 1024 * 1024);
    let long = PeerReply::Copy(copy_of("Trip", &long));

    for byte in 2..5 {
        let refused = recipient.open(&ticket(byte)).await;
        assert_ne!(refused.id, opened.id);
        let (mut line, _) = loop {
            // The first share may still send its receipt again.
            let (line, request) = sender.accept().await;
            if request.secret == ticket(byte).secret {
                break (line, request);
            }
        };
        match byte {
            // The recipient may close before it has all of it.
            2 => drop(write_frame(&mut line.send, &long).await),
            3 => line.send.write_u32(u32::MAX).await.expect("sent"),
            _ => line.send.write_all(b"\0\0\0\x01x").await.expect("sent"),
        }
        recipient
            .until(async || {
                let incoming = recipient.incoming().await;
                let share = incoming.into_iter().find(|share| share.id == refused.id);
                let share = share.expect("the share is listed");
                assert_eq!(share.copy, None);
                let why = match byte {
                    2 | 3 => IncomingRefusal::TooLong,
                    _ => IncomingRefusal::Unavailable,
                };
                (share.state == IncomingState::Unavailable)
                    .then(|| assert_eq!(share.refusal, Some(why)))
            })
            .await;
    }
}

/// Opens a link of `sender`'s on `recipient`.
async fn open_from(recipient: &Harness, sender: &Peer) -> ShareTicket {
    recipient.knows(sender.0.addr());
    let ticket = sender.ticket(7);
    recipient.open(&ticket).await;
    ticket
}

#[tokio::test]
async fn a_copy_that_is_slow_to_check_is_refused_once() {
    let recipient = Harness::new().await;
    let sender = Peer::new().await;
    open_from(&recipient, &sender).await;
    // The parser reads every open level again on each line.
    let nested = format!("{}a\n{}", "> ".repeat(100_000), "a\n".repeat(100_000));

    let (mut line, _) = sender.accept().await;
    line.say(&PeerReply::Waiting).await;
    line.say(&PeerReply::Copy(copy_of("Trip", &nested))).await;
    line.leave().await;

    let settled = select! {
        _ = recipient.incoming_in(IncomingState::Unavailable) => true,
        _ = sender.accept() => false,
    };
    assert!(settled, "the sender was dialed again");
}

#[tokio::test]
async fn a_diff_of_empty_lines_is_shared_and_a_nested_text_is_not() {
    let h = Harness::new().await;
    // A new file, half of whose lines are empty.
    let diff = "+text\n+\n+\n".repeat(20_000);
    let fenced = format!("```diff\n{diff}```");
    // The parser reads an indented quote mark as text of the open paragraph.
    let nested = format!("{}a\n{}", "> ".repeat(3_000), "    >\na\n".repeat(100_000));

    for (text, shared) in [
        (diff, true),
        (fenced, true),
        ("-\n".repeat(20_000), true),
        (nested, false),
    ] {
        let chat = h.chat_of(vec![asked(&text)]).await;

        if shared {
            let preview = h.preview(chat).await.copy;
            assert_eq!(texts(&preview), [(Speaker::User, text.as_str())]);
        } else {
            let refusal = h.refusal(chat).await;
            assert!(
                matches!(&refusal, ApiError::BadRequest { message } if message.contains("too complex to share")),
                "{refusal:?}"
            );
        }
    }
}

#[tokio::test]
async fn a_whole_copy_is_kept_when_its_sender_leaves() {
    let recipient = Harness::new().await;
    let sender = Peer::new().await;
    open_from(&recipient, &sender).await;
    // Long enough to still be checked when the sender leaves.
    let copy = PeerReply::Copy(copy_of("Trip", &"- *a* `b`\n".repeat(80_000)));

    let (mut line, _) = sender.accept().await;
    line.say(&copy).await;
    line.leave().await;

    // The next dial only has the receipt to bring.
    let _again = sender.accept().await;
    let incoming = recipient.incoming().await;
    assert_eq!(incoming[0].state, IncomingState::Ready);
}

#[tokio::test]
async fn an_ordinary_long_chat_is_shared() {
    let (sender, recipient) = two_servers().await;
    let part = "Some *text* with `code`, a [link](https://example.com) and $5.\n\n\
                - one\n  - two\n    - three\n      1. four\n\n> quoted\n> > twice\n\n\
                | a | b |\n|---|---|\n| 1 | 2 |\n\n- - -\n\n```yaml\na:\n  - b:\n      - c\n```\n\n";
    let chat = sender
        .chat_of((0..200).map(|_| replied(&part.repeat(40))).collect())
        .await;
    let (_, ticket) = sender.share(chat, None).await;

    recipient.open(&ticket).await;
    let request = sender.request().await;
    sender.answer(request.id, true, None).await;

    let ready = recipient.incoming_in(IncomingState::Ready).await;
    let copy = ready.copy.expect("a copy");
    assert_eq!(copy.messages.len(), 200);
    assert_eq!(copy.messages[0].text, part.repeat(40));
}

#[tokio::test]
async fn a_sender_that_only_says_waiting_is_dialed_less_and_less() {
    let recipient = Harness::with(Setup {
        times: ShareTimes {
            redial: Duration::from_millis(80),
            ..ShareTimes::default()
        },
        ..Setup::default()
    })
    .await;
    let sender = Peer::new().await;
    open_from(&recipient, &sender).await;
    let mut away = Duration::ZERO;

    for _ in 0..5 {
        let left = Instant::now();
        let (mut line, _) = sender.accept().await;
        away += left.elapsed();
        line.say(&PeerReply::Waiting).await;
        line.leave().await;
    }

    // 80, 160, 320 and 640 ms between the five, not 80 each time.
    assert!(away >= Duration::from_millis(1100), "{away:?}");
}

#[tokio::test]
async fn each_change_tells_the_users_other_devices() {
    let sender = Harness::new().await;
    let recipient = Harness::new().await;
    let peers = [Peer::new().await, Peer::new().await];
    let chat = sender.chat_of(vec![asked("hi")]).await;
    let mut told = sender.app.notifications.subscribe();
    let mut heard = |what: &str| {
        let changed = std::iter::from_fn(|| told.try_recv().ok()).any(|sent| sent.notice.changed);
        assert!(changed, "{what}");
    };

    let (made, ticket) = sender.share(chat, None).await;
    heard("a share is made");
    let mut lines = Vec::new();

    for peer in &peers {
        let mut line = peer.ask(&sender, &ticket.secret).await;
        assert_eq!(line.reply().await, Some(PeerReply::Waiting));
        lines.push(line);
    }

    let requests = sender.requests().await;
    sender.answer(requests[0].id, false, None).await;
    heard("a request is refused");
    sender.answer(requests[1].id, true, Some("Ana")).await;
    heard("a request is approved");
    let cancel = CancelShare { id: made.id };
    sender.client().call(&cancel).await.expect("cancelled");
    heard("a share is cancelled");
    let person = sender.people().await[0].id;
    let remove = RemoveSharePerson { id: person };
    sender.client().call(&remove).await.expect("removed");
    heard("a person is removed");

    let mut told = recipient.app.notifications.subscribe();
    recipient.open(&ticket).await;
    assert!(told.try_recv().is_ok_and(|sent| sent.notice.changed));
}
