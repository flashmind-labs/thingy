//! Sharing on a server with more people: a member shares as the owner does, neither reaches
//! what is the other's, only the owner changes the server's address, and nothing of a member
//! who was removed goes out.

use super::{
    Harness, Setup, Then, api_error, asked,
    cards::within,
    peers::{Peer, WAIT, two_servers},
    phone,
};
use iroh::SecretKey;
use serde_json::json;
use std::{fmt::Debug, future::Future};
use thingy_server::protocol::{
    AnswerIncomingShare, AnswerShareRequest, ApiError, CancelShare, GetServerPeople, IncomingState,
    InviteMember, JoinAccount, ListIncomingShares, ListSharePeople, ListShareRequests, ListShares,
    MakeShare, NoShareAddress, OpenShare, PeerReply, PreviewShare, PublishOnCloudflare,
    RemoveCloudflare, RemoveMember, RemoveSharePerson, RestartCloudflare, SecretText,
    SetCloudflareAssistant, SetPublicUrl, ShareTicket, SignOutCloudflare, StartCloudflareSignIn,
    StopCloudflare, client::Client,
};
use tokio::time::timeout;
use uuid::Uuid;

impl Harness {
    fn owner(&self) -> Client {
        Client::new(self.apps.url(), phone()).expect("a client")
    }

    /// Has a person join, and signs the app in to their account.
    async fn becomes_a_member(&mut self) {
        let invite = InviteMember { name: "Sam".into() };
        let invite = self.owner().call(&invite).await.expect("an invitation");
        self.key = SecretKey::generate();
        let join = JoinAccount { code: invite.code };
        self.client().call(&join).await.expect("they join");
        let signed_in = self.app.sign_in(&self.key.public()).await;
        self.user = signed_in.expect("signing in").expect("a member").user;
    }

    /// How many shares, requests, opened shares and saved people the server has.
    async fn rows(&self) -> i64 {
        let mut db = self.db.connection().await.expect("a connection");
        sqlx::query_scalar(
            "SELECT (SELECT count(*) FROM chat_shares) + (SELECT count(*) FROM incoming_shares)
                 + (SELECT count(*) FROM chat_share_requests) + (SELECT count(*) FROM share_people)",
        )
        .fetch_one(&mut db)
        .await
        .expect("the rows")
    }
}

#[tokio::test]
async fn nothing_of_a_removed_member_goes_out() {
    let mut h = Harness::new().await;
    h.becomes_a_member().await;
    let peer = Peer::new().await;

    // One that is approved while its peer is away, with the peer saved.
    let (_, approved) = h.share_of("approved").await;
    let line = peer.ask(&h, &approved.secret).await;
    let request = h.request().await;
    line.connection.close(0u32.into(), b"");
    h.answer(request.id, true, Some("Ana")).await;
    let people = h.client().call(&ListSharePeople {}).await;
    let ana = people.expect("the people")[0].id;

    // One for that person alone, one that a peer waits on, and one they opened.
    let chat = h.chat_of(vec![asked("for Ana")]).await;
    let (_, saved) = h.share(chat, Some(ana)).await;
    let (_, open) = h.share_of("open").await;
    let mut waiting = peer.ask(&h, &open.secret).await;
    assert_eq!(waiting.reply().await, Some(PeerReply::Waiting));
    h.knows(peer.0.addr());
    h.open(&peer.ticket(7)).await;
    let (mut asking, _) = peer.accept().await;
    asking.say(&PeerReply::Waiting).await;

    let people = h.owner().call(&GetServerPeople {}).await;
    let id = people.expect("the people").members[0].id.clone();
    h.owner().call(&RemoveMember { id }).await.expect("removed");

    assert_eq!(waiting.reply().await, Some(PeerReply::Unavailable));
    let closed = timeout(WAIT, asking.connection.closed()).await;
    closed.expect("the server asks no more");
    assert_eq!(h.rows().await, 0);
    assert!(h.client().call(&ListShares {}).await.is_err());

    let refused = async |h: &Harness| {
        for ticket in [&approved, &saved, &open] {
            let mut line = peer.ask(h, &ticket.secret).await;
            assert_eq!(line.reply().await, Some(PeerReply::Unavailable));
        }
    };
    refused(&h).await;
    refused(&h.stop().await.start().await).await;
}

#[tokio::test]
async fn a_share_that_a_removed_member_was_making_or_opening_does_nothing() {
    let mut h = Harness::new().await;
    h.becomes_a_member().await;
    let peer = Peer::new().await;
    let (_, ticket) = h.share_of("hi").await;
    h.open(&peer.ticket(7)).await;
    let owners = OpenShare {
        link: SecretText::new(peer.ticket(8).app_url()),
    };
    h.owner().call(&owners).await.expect("the link opens");

    // As when both were saved right after the removal looked for them.
    let mut db = h.db.connection().await.expect("a connection");
    sqlx::query("UPDATE server_members SET removed_at = now()")
        .execute(&mut db)
        .await
        .expect("removed");
    drop(db);
    let h = h.stop().await.start().await;
    h.knows(peer.0.addr());

    let mut line = peer.ask(&h, &ticket.secret).await;
    assert_eq!(line.reply().await, Some(PeerReply::Unavailable));

    // It dials again and again, and only for the owner.
    for _ in 0..5 {
        let (line, request) = peer.accept().await;
        assert_eq!(request.secret, peer.ticket(8).secret);
        line.connection.close(0u32.into(), b"");
    }
}

/// The refusal of what `reply` asked for.
async fn not_found<T: Debug>(reply: impl Future<Output = anyhow::Result<T>>) {
    assert_eq!(api_error(reply.await), ApiError::NotFound {});
}

#[tokio::test]
async fn the_owner_and_a_member_do_not_reach_each_others_shares() {
    for is_member in [true, false] {
        let mut h = Harness::new().await;
        h.becomes_a_member().await;
        let member = h.client();

        if !is_member {
            h.key = phone();
            let owner = h.app.sign_in(&phone().public()).await;
            h.user = owner.expect("signing in").expect("the owner").user;
        }

        let other = match is_member {
            true => h.owner(),
            false => member,
        };
        let peer = Peer::new().await;
        let (_, ticket) = h.share_of("first").await;
        let _line = peer.ask(&h, &ticket.secret).await;
        let request = h.request().await;
        h.answer(request.id, true, Some("Ana")).await;
        let chat = h.chat_of(vec![asked("second")]).await;
        let (made, ticket) = h.share(chat, None).await;
        let mut line = peer.ask(&h, &ticket.secret).await;
        assert_eq!(line.reply().await, Some(PeerReply::Waiting));
        let id = h.request().await.id;
        h.knows(peer.0.addr());
        let opened = h.open(&peer.ticket(7)).await.id;
        let digest = h.preview(chat).await.digest;
        let people = h.client().call(&ListSharePeople {}).await;
        let ana = people.expect("the people")[0].id;

        not_found(other.call(&PreviewShare { session_id: chat })).await;
        let make = MakeShare {
            session_id: chat,
            person: None,
            digest,
        };
        not_found(other.call(&make)).await;
        // Their own chat, for somebody else's person.
        let theirs = Uuid::new_v4();
        let sent = super::message(theirs, "hi", Vec::new());
        let mut replies = other.stream(&sent).await.expect("the chat starts");
        while replies.next().await.expect("the stream reads").is_some() {}
        let preview = other.call(&PreviewShare { session_id: theirs }).await;
        let make = MakeShare {
            session_id: theirs,
            person: Some(ana),
            digest: preview.expect("a preview").digest,
        };
        not_found(other.call(&make)).await;

        assert_eq!(other.call(&ListShares {}).await.expect("none"), []);
        assert_eq!(other.call(&ListShareRequests {}).await.expect("none"), []);
        assert_eq!(other.call(&ListSharePeople {}).await.expect("none"), []);
        let list = ListIncomingShares {
            copy_of: Some(opened),
        };
        assert_eq!(other.call(&list).await.expect("none"), []);
        not_found(other.call(&CancelShare { id: made.id })).await;
        not_found(other.call(&RemoveSharePerson { id: ana })).await;

        for yes in [true, false] {
            let answer = AnswerShareRequest {
                id,
                approve: yes,
                save_as: Some("Me".into()),
            };
            not_found(other.call(&answer)).await;
            let answer = AnswerIncomingShare {
                id: opened,
                add: yes,
            };
            not_found(other.call(&answer)).await;
        }

        // All of it is as it was.
        assert_eq!(h.request().await.id, id);
        assert_eq!(h.incoming().await.len(), 1);
    }
}

#[tokio::test]
async fn a_member_shares_and_receives_as_the_owner_does() {
    let (mut sender, mut recipient) = two_servers().await;
    sender.becomes_a_member().await;
    recipient.becomes_a_member().await;
    let (_, ticket) = sender.share_of("hi").await;

    recipient.open(&ticket).await;
    let request = sender.request().await;
    sender.answer(request.id, true, None).await;
    let share = recipient.incoming_in(IncomingState::Ready).await;
    recipient.add_share(share.id).await;

    // A link stays within no server, whoever on it made it.
    let open = OpenShare {
        link: SecretText::new(ticket.app_url()),
    };
    let refusal = api_error(sender.owner().call(&open).await);
    assert!(
        matches!(&refusal, ApiError::BadRequest { message } if message.contains("from this server")),
        "{refusal:?}"
    );
}

#[tokio::test]
async fn only_the_owner_changes_the_address_of_links() {
    let mut h = Harness::with(Setup {
        public_url: None,
        ..Setup::default()
    })
    .await;
    h.becomes_a_member().await;
    let client = h.client();
    let url = || "https://new.example.com".to_owned();
    let redirect_uri = "http://127.0.0.1:4000/auth/callback".to_owned();
    let publish = PublishOnCloudflare {
        zone: "example.com".into(),
        name: "new".into(),
        replace: true,
    };

    for refused in [
        client
            .call(&SetPublicUrl { url: Some(url()) })
            .await
            .map(drop),
        client.call(&SetPublicUrl { url: None }).await.map(drop),
        client
            .call(&StartCloudflareSignIn { redirect_uri })
            .await
            .map(drop),
        client.call(&publish).await.map(drop),
        client.call(&StopCloudflare {}).await.map(drop),
        client.call(&RestartCloudflare {}).await.map(drop),
        client
            .call(&RemoveCloudflare { forget: true })
            .await
            .map(drop),
        client.call(&SignOutCloudflare {}).await.map(drop),
        client
            .call(&SetCloudflareAssistant { on: true })
            .await
            .map(drop),
    ] {
        assert_eq!(api_error(refused), ApiError::Unauthorized {});
    }

    // Nor does their assistant, which gets no such tool.
    let chat = h.chat_of(vec![asked("hi")]).await;
    let set = within("webhook_set_public_url", json!({ "url": url() }));
    h.model.script(&[&set], Then::Reply);
    h.say(chat, "do it").await;
    assert_eq!(h.card(chat).await, None);
    assert_eq!(h.app.public_url(), None);

    // The dialog and the refusal say who can.
    let told = h.preview(chat).await.no_address;
    assert!(matches!(told, Some(NoShareAddress { can_set: false, .. })));
    let make = h.make(chat, None).await;
    let refusal = api_error(client.call(&make).await);
    assert!(
        matches!(&refusal, ApiError::BadRequest { message } if message.contains("its admin")),
        "{refusal:?}"
    );

    // With the owner's address they share too.
    let set = SetPublicUrl { url: Some(url()) };
    h.owner().call(&set).await.expect("the address");
    let (made, _): (_, ShareTicket) = h.share(chat, None).await;
    let link = made.url.expect("a link");
    assert!(link.expose().starts_with("https://new.example.com/s#"));
}
