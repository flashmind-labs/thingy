//! Tests of chat share links, codes and peer messages through the public API.

use base64::{Engine, engine::general_purpose::URL_SAFE_NO_PAD};
use iroh::{EndpointId, SecretKey};
use serde::Serialize;
use thingy_proto::*;

const WEB: &str = "https://chat.example.com/s#";
const APP: &str = "thingy://share#";

fn id(seed: u8) -> EndpointId {
    SecretKey::from_bytes(&[seed; 32]).public()
}

fn secret() -> ShareSecret {
    ShareSecret(std::array::from_fn(|i| 100 + i as u8))
}

fn ticket() -> ShareTicket {
    ShareTicket {
        server: id(4),
        secret: secret(),
    }
}

fn web_url(ticket: &ShareTicket) -> String {
    ticket.web_url(&"https://chat.example.com".parse().unwrap())
}

fn body(ticket: &ShareTicket) -> String {
    web_url(ticket).strip_prefix(WEB).unwrap().to_owned()
}

#[test]
fn a_share_link_holds_the_version_the_server_and_the_secret() {
    let ticket = ticket();
    let bytes = URL_SAFE_NO_PAD.decode(body(&ticket)).unwrap();
    assert_eq!(bytes.len(), 65);
    assert_eq!(bytes[0], 1);
    assert_eq!(&bytes[1..33], ticket.server.as_bytes());
    assert_eq!(bytes[33..], ticket.secret.0);
    assert_eq!(ticket.app_url(), format!("{APP}{}", body(&ticket)));
}

#[test]
fn every_share_link_form_reads_as_the_same_ticket() {
    let ticket = ticket();
    let body = body(&ticket);
    let pasted = format!("  {}\n", web_url(&ticket));

    for link in [
        web_url(&ticket),
        ticket.app_url(),
        pasted,
        format!("https://192.0.2.1/s/#{body}"),
        format!("https://example.com:8443/a/b/s?x=1#{body}"),
        body,
    ] {
        assert_eq!(link.parse::<ShareTicket>(), Ok(ticket.clone()), "{link}");
    }
}

#[test]
fn a_share_link_is_on_the_public_address_of_its_server() {
    let ticket = ticket();
    let body = body(&ticket);

    for (address, link) in [
        ("https://chat.example.com", "https://chat.example.com/s"),
        ("https://chat.example.com/", "https://chat.example.com/s"),
        ("HTTPS://Chat.example.com:443", "https://chat.example.com/s"),
        (
            "https://example.com:8443/a%20b/thingy/",
            "https://example.com:8443/a%20b/thingy/s",
        ),
    ] {
        let url = ticket.web_url(&address.parse().unwrap());
        assert_eq!(url, format!("{link}#{body}"));
        assert_eq!(url.parse::<ShareTicket>(), Ok(ticket.clone()), "{url}");
    }

    for address in [
        "http://chat.example.com",
        "https://user@chat.example.com",
        "https://user:word@chat.example.com",
        "https://chat.example.com?x=1",
        "https://chat.example.com#x",
        "chat.example.com",
        "",
    ] {
        assert_eq!(
            address.parse::<ShareAddress>(),
            Err(NotShareAddress),
            "{address}"
        );
    }
}

#[test]
fn a_share_link_of_another_version_length_or_place_is_refused() {
    let good = URL_SAFE_NO_PAD.decode(body(&ticket())).unwrap();
    let read = |bytes: &[u8]| URL_SAFE_NO_PAD.encode(bytes).parse::<ShareTicket>();

    let mut newer = good.clone();
    newer[0] = 2;
    assert_eq!(read(&newer), Err(TicketError::Version));
    assert_eq!(read(&good[..64]), Err(TicketError::Malformed));
    assert_eq!(
        read(&[&good[..], &[0]].concat()),
        Err(TicketError::Malformed)
    );
    assert_eq!(read(&[]), Err(TicketError::Malformed));
    assert_eq!(read(&newer[..33]), Err(TicketError::Version));
    assert_eq!(read(&newer[..32]), Err(TicketError::Malformed));

    let body = body(&ticket());
    for link in [
        format!("http://chat.example.com/s#{body}"),
        format!("https://user@chat.example.com/s#{body}"),
        format!("https://:word@chat.example.com/s#{body}"),
        format!("https://chat.example.com/x#{body}"),
        format!("https://chat.example.com/xs#{body}"),
        format!("https://chat.example.com/s/x#{body}"),
        format!("https://chat.example.com/#{body}"),
        format!("https://chat.example.com/s?{body}"),
        format!("thingy://other#{body}"),
        "not a link".to_owned(),
        // Valid base64 of another first byte, too short to be a ticket.
        "test".to_owned(),
    ] {
        assert_eq!(
            link.parse::<ShareTicket>(),
            Err(TicketError::Malformed),
            "{link}"
        );
    }
}

#[test]
fn printing_a_ticket_does_not_show_its_secret() {
    let ticket = ticket();
    let printed = format!("{ticket:?} {ticket:#?}");
    let list = format!("{:?}", ticket.secret.0);

    assert!(!printed.contains(&list[1..list.len() - 1]));
    assert!(!printed.contains("100,"));
    assert!(!printed.contains(&body(&ticket)));
    assert!(printed.contains("ShareSecret(hidden)"));
}

#[test]
fn both_servers_get_the_same_share_code() {
    let (sender, requester, secret) = (id(4), id(5), secret());
    let (theirs, ours) = (ShareNonce([1; 32]), ShareNonce([2; 32]));
    let handshake = ShareHandshake {
        sender: &sender,
        requester: &requester,
        secret: &secret,
        requester_nonce: &theirs,
        sender_nonce: &ours,
    };
    let code = handshake.code();

    let input = [
        sender.as_bytes(),
        requester.as_bytes(),
        &secret.0,
        &theirs.0,
        &ours.0,
    ]
    .map(|part| &part[..])
    .concat();
    let hash = blake3::derive_key("thingy-share-code/1", &input);
    let bits = u64::from_be_bytes(hash[..8].try_into().unwrap());
    let chars: String = (0..12)
        .map(|i| {
            char::from(b"0123456789ABCDEFGHJKMNPQRSTVWXYZ"[(bits >> (59 - 5 * i)) as usize & 31])
        })
        .collect();
    assert_eq!(
        code,
        format!("{}-{}-{}", &chars[..4], &chars[4..8], &chars[8..])
    );
    let commitment = theirs.commitment(&requester, &sender);
    let input = [&theirs.0, requester.as_bytes(), sender.as_bytes()].map(|part| &part[..]);
    let hash = blake3::derive_key("thingy-share-commitment/1", &input.concat());
    assert_eq!(commitment.0, hash);
}

#[test]
fn a_share_request_sends_its_secret_as_bytes_and_hides_it_in_logs() {
    let request = PeerRequest {
        secret: ShareSecret([7; 32]),
        commitment: ShareCommitment([8; 32]),
        asker: ShareAsker([9; 32]),
        name: None,
    };
    let bytes = http::encode(&request).unwrap();

    // A map of four: "name" is nil, and the others are 32-byte binaries.
    let mut expected = b"\x84\xa6secret\xc4\x20".to_vec();
    expected.extend([7; 32]);
    expected.extend(b"\xaacommitment\xc4\x20");
    expected.extend([8; 32]);
    expected.extend(b"\xa5asker\xc4\x20");
    expected.extend([9; 32]);
    expected.extend(b"\xa4name\xc0");
    assert_eq!(bytes, expected);

    assert_eq!(http::decode::<PeerRequest>(&bytes).unwrap(), request);
    assert!(!format!("{request:?}").contains("7, 7"));
}

#[test]
fn replies_and_receipts_keep_their_bytes() {
    let copy = SharedCopy {
        title: "Trip".to_owned(),
        messages: vec![SharedText {
            from: Speaker::User,
            text: "hi".to_owned(),
            sent_at: 1,
        }],
    };

    // A variant without data is its name alone.
    assert_eq!(
        http::encode(&PeerReply::Unavailable).unwrap(),
        b"\xabUnavailable"
    );

    // A map of one: the variant's name, then the copy's fields by name.
    let expected = [
        &b"\x81\xa4Copy"[..],
        b"\x82\xa5title\xa4Trip",
        b"\xa8messages\x91",
        b"\x83\xa4from\xa4user\xa4text\xa2hi\xa7sent_at\x01",
    ]
    .concat();
    assert_eq!(http::encode(&PeerReply::Copy(copy)).unwrap(), expected);

    // A nonce on its way to either server, which no log shows.
    let nonce = ShareNonce([7; 32]);
    let expected = [&b"\x81\xa5Nonce\xc4\x20"[..], &[7; 32]].concat();
    let reply = PeerReply::Nonce(nonce.clone());
    assert_eq!(http::encode(&reply).unwrap(), expected);
    let reveal = PeerReveal { nonce };
    let expected = [&b"\x81\xa5nonce\xc4\x20"[..], &[7; 32]].concat();
    assert_eq!(http::encode(&reveal).unwrap(), expected);
    assert!(!format!("{reply:?} {reveal:?}").contains("7, 7"));

    // An empty map.
    assert_eq!(http::encode(&PeerReceipt {}).unwrap(), b"\x80");
}

#[test]
fn a_reply_from_a_newer_server_is_an_error() {
    #[derive(Serialize)]
    enum Newer {
        Later,
        Partial(u32),
    }

    let copy = SharedCopy {
        title: "Trip".to_owned(),
        messages: vec![SharedText {
            from: Speaker::User,
            text: "hi".to_owned(),
            sent_at: 1,
        }],
    };
    for known in [
        PeerReply::Nonce(ShareNonce([7; 32])),
        PeerReply::Waiting,
        PeerReply::Copy(copy),
        PeerReply::Unavailable,
    ] {
        let bytes = http::encode(&known).unwrap();
        assert_eq!(http::decode::<PeerReply>(&bytes).unwrap(), known);
    }

    for newer in [Newer::Later, Newer::Partial(1)] {
        let bytes = http::encode(&newer).unwrap();
        assert!(http::decode::<PeerReply>(&bytes).is_err());
    }
}

#[test]
fn printing_a_made_share_does_not_show_its_link() {
    let made = MadeShare {
        id: uuid::Uuid::nil(),
        session_id: uuid::Uuid::nil(),
        title: "Trip".to_owned(),
        url: Some(SecretText::new(web_url(&ticket()))),
        state: ShareState::Open,
        copy_sent: false,
        expires_at: 1,
    };
    let printed = format!("{made:?}");

    assert!(!printed.contains(&body(&ticket())));
    assert!(printed.contains("SecretText(hidden)"));
}

#[test]
fn released_apps_read_messages_and_turns_that_say_they_are_copied() {
    /// `ChatMessage` as released apps have it.
    #[derive(Debug, PartialEq, serde::Deserialize)]
    struct ReleasedMessage {
        id: i64,
        turn_id: Option<i64>,
        timestamp: i64,
        body: MessageBody,
    }

    /// `SyncedTurn` as released apps have it.
    #[derive(Debug, PartialEq, serde::Deserialize)]
    struct ReleasedTurn {
        revision: TurnRevision,
        entries: Option<Vec<HistoryEntry>>,
    }

    let message = ChatMessage {
        id: 1,
        turn_id: Some(1),
        timestamp: 2,
        body: MessageBody::Assistant {
            content: "hi".to_owned(),
        },
        copied: true,
        posted: false,
        mentions: Vec::new(),
    };
    let read: ReleasedMessage = http::decode(&http::encode(&message).unwrap()).unwrap();
    assert_eq!((read.id, read.body), (1, message.body));

    let turn = SyncedTurn {
        revision: TurnRevision {
            id: 1,
            update_id: 2,
            count: 1,
        },
        entries: Some(vec![HistoryEntry::User {
            content: "hi".to_owned(),
            timestamp: 2,
            auto: None,
        }]),
        copied: true,
        read_shared: true,
    };
    let read: ReleasedTurn = http::decode(&http::encode(&turn).unwrap()).unwrap();
    assert_eq!((read.revision, read.entries), (turn.revision, turn.entries));
}

#[test]
fn released_apps_read_turns_that_say_they_read_a_shared_chat() {
    /// `TurnInfo` as released apps have it.
    #[derive(Debug, PartialEq, serde::Deserialize)]
    struct ReleasedInfo {
        model: String,
        reasoning: String,
        #[serde(default)]
        thoughts: Vec<TurnThought>,
    }

    let info = TurnInfo {
        model: "model".to_owned(),
        auto: None,
        reasoning: "because".to_owned(),
        memory_score: None,
        thoughts: vec![TurnThought {
            before: 2,
            text: "because".to_owned(),
        }],
        read_shared: true,
    };
    let bytes = http::encode(&info).unwrap();
    let read: ReleasedInfo = http::decode(&bytes).unwrap();
    assert_eq!((read.model, read.reasoning), (info.model, info.reasoning));
    assert_eq!(read.thoughts, info.thoughts);

    // Where it goes, in the body of a message, which is its fields in order.
    #[derive(serde::Deserialize)]
    struct ReleasedMessage {
        body: (u8, String, Vec<ImageRef>, ReleasedInfo),
    }
    let turn = http::decode::<TurnInfo>(&bytes).unwrap();
    assert!(turn.read_shared);
    let message = ChatMessage {
        id: 1,
        turn_id: Some(1),
        timestamp: 2,
        body: MessageBody::User {
            content: "hi".to_owned(),
            images: Vec::new(),
            turn,
        },
        copied: false,
        posted: false,
        mentions: Vec::new(),
    };
    let read: ReleasedMessage = http::decode(&http::encode(&message).unwrap()).unwrap();
    let (_, content, _, turn) = read.body;
    assert_eq!((content.as_str(), turn.model.as_str()), ("hi", "model"));

    // An older server says nothing.
    #[derive(serde::Serialize)]
    struct OldInfo {
        model: String,
        auto: Option<AutoPick>,
        reasoning: String,
        memory_score: Option<f64>,
    }
    let old = OldInfo {
        model: String::new(),
        auto: None,
        reasoning: String::new(),
        memory_score: None,
    };
    let read: TurnInfo = http::decode(&http::encode(&old).unwrap()).unwrap();
    assert!(!read.read_shared);
}

#[test]
fn released_apps_read_chats_that_say_what_the_assistant_started_with() {
    /// `Session` as released apps have it.
    #[derive(Debug, serde::Deserialize)]
    struct ReleasedSession {
        id: String,
        updated_at: i64,
        #[serde(default)]
        shared_from: Option<String>,
    }

    /// `ChatInfo` as released apps have it.
    #[derive(Debug, serde::Deserialize)]
    struct ReleasedChat {
        id: uuid::Uuid,
        title: String,
        #[serde(default)]
        shared_from: Option<String>,
    }

    let session = Session {
        id: "a".to_owned(),
        title: "Trip".to_owned(),
        pinned: false,
        updated_at: 5,
        bot_id: None,
        archived: false,
        unread: false,
        shared_from: Some("Ana".to_owned()),
        newest_only: true,
        pin_order: None,
    };
    let bytes = http::encode(&session).unwrap();
    let read: ReleasedSession = http::decode(&bytes).unwrap();
    assert_eq!((read.id, read.updated_at), (session.id, 5));
    assert_eq!(read.shared_from, session.shared_from);

    let chat = ChatInfo {
        id: uuid::Uuid::nil(),
        kind: ChatKind::Session {},
        title: "Trip".to_owned(),
        pinned: false,
        members: Vec::new(),
        apps_shared: false,
        bot_id: None,
        archived: false,
        unread: false,
        shared_from: Some("Ana".to_owned()),
        newest_only: true,
        pin_order: None,
    };
    let bytes = http::encode(&chat).unwrap();
    let read: ReleasedChat = http::decode(&bytes).unwrap();
    assert_eq!((read.id, read.title), (chat.id, chat.title));
    assert_eq!(read.shared_from, chat.shared_from);

    // A chat from a server before the field.
    #[derive(serde::Serialize)]
    struct OlderSession {
        id: &'static str,
        title: &'static str,
        pinned: bool,
        updated_at: i64,
    }

    let older = OlderSession {
        id: "a",
        title: "Trip",
        pinned: false,
        updated_at: 5,
    };
    let read: Session = http::decode(&http::encode(&older).unwrap()).unwrap();
    assert!(!read.newest_only);
    assert_eq!(read.pin_order, None);
}

/// A `HistoryEntry` is its fields in order, and a reader refuses one more. So
/// `copied` is on the structs around it.
#[test]
fn a_history_entry_cannot_gain_a_field() {
    let longer = (0u8, "hi", 2i64, None::<AutoPick>, true);
    let bytes = http::encode(&longer).unwrap();
    assert!(http::decode::<HistoryEntry>(&bytes).is_err());
}

#[test]
fn an_unknown_refusal_is_read_as_unknown() {
    let bytes = http::encode(&"later").unwrap();
    let refusal: IncomingRefusal = http::decode(&bytes).unwrap();
    assert_eq!(refusal, IncomingRefusal::Unknown);
}

/// `report_id` shares its base32 with `share_code`, and stored reports are
/// named by it, so it may not change.
#[test]
fn a_report_keeps_its_id() {
    assert_eq!(
        thingy_proto::report::report_id(b"a report"),
        "gplqeva7kfblfezj"
    );
}
