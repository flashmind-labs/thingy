//! Two servers over local iroh endpoints: one asks for a share, the other's
//! user approves, and the copy arrives once. A bare endpoint stands in for a
//! server that breaks the rules.

use super::{CARD_REPLY, Harness, NOTE, Setup, api_error, asked, replied, texts};
use iroh::{
    Endpoint, EndpointAddr, SecretKey,
    endpoint::{Connection, RecvStream, SendStream},
};
use std::{ops::AsyncFnMut, time::Duration};
use thingy_server::{
    api::peer,
    app::{ShareTimes, UserNotice},
    protocol::{
        AnswerShareRequest, ApiError, CancelShare, IncomingRefusal, IncomingShare, IncomingState,
        ListIncomingShares, ListSessions, ListSharePeople, ListShareRequests, ListShares,
        MadeShare, OpenShare, PeerReceipt, PeerReply, PeerRequest, PeerReveal, SHARE_ALPN,
        SecretText, ShareAsker, ShareCommitment, ShareNonce, SharePerson, ShareRequest,
        ShareSecret, ShareState, ShareTicket, SharedCopy, SharedText, Speaker,
        client::Client,
        desktop::{read_frame, write_frame},
        http::IROH_ALPN,
    },
};
use tokio::{io::AsyncWriteExt, sync::broadcast, time::timeout};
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
async fn a_copy_goes_only_to_the_one_approved_key() {
    {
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

    {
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
