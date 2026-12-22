use super::*;

#[test]
fn concurrent_failures_replace_the_client_only_once() -> anyhow::Result<()> {
    let phone = Phone {
        key: SecretKey::generate(),
        client: Mutex::new(None),
    };
    let old = phone.connect(SecretKey::generate().public())?;
    *phone
        .client
        .lock()
        .map_err(|_| anyhow::anyhow!("Unavailable"))? = Some(old.clone());

    let fresh = phone.reconnect(&old)?;
    let late = phone.reconnect(&old)?;

    assert!(!Arc::ptr_eq(&old, &fresh));
    assert!(Arc::ptr_eq(&fresh, &late));
    assert_eq!(fresh.id(), old.id());
    assert_eq!(fresh.base(), old.base());
    Ok(())
}

#[test]
fn server_refusals_are_not_retried() {
    assert!(!retryable(&ApiError::Unauthorized {}.into()));
    assert!(retryable(
        &std::io::Error::from(std::io::ErrorKind::TimedOut).into()
    ));
}

#[test]
fn attachments_decode_without_changing_bytes() -> anyhow::Result<()> {
    let file = |data: String| Attachment {
        name: "sample.bin".into(),
        mime: "application/octet-stream".into(),
        data,
    };
    let sent = uploads(vec![file(STANDARD.encode([0, 255, 42]))])?;
    assert_eq!(sent[0].data, [0, 255, 42]);
    assert!(uploads(vec![file("invalid?".into())]).is_err());
    let large = STANDARD.encode(vec![0; MAX_UPLOAD / 2 + 1]);
    assert!(uploads(vec![file(large.clone()), file(large)]).is_err());
    Ok(())
}

#[test]
fn approval_scopes_match_desktop() {
    use actions::Decision;
    use thingy_proto::ApprovalDecision;
    for (choice, expected, session) in [
        (Decision::Allow, ApprovalDecision::Allow {}, false),
        (Decision::Session, ApprovalDecision::Allow {}, true),
        (Decision::Always, ApprovalDecision::Always {}, false),
        (Decision::Deny, ApprovalDecision::Deny {}, false),
    ] {
        let request = choice.answer(Uuid::nil(), "query".into());
        assert_eq!(request.decision, expected);
        assert_eq!(request.for_session, session);
    }
}

#[test]
fn history_keeps_waiting_approval_separate_from_messages() {
    let history = chat_history(vec![HistoryEntry::Approval {
        query_id: "review".into(),
        approval: Approval {
            app: "Example".into(),
            action: "install a program".into(),
            fields: vec![],
            arguments: String::new(),
        },
    }]);
    assert!(history.messages.is_empty());
    assert_eq!(
        history.pending.map(|q| q.query_id).as_deref(),
        Some("review")
    );
}
