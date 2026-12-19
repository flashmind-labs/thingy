#[test]
fn every_op_is_routed_once() {
    super::router().check().unwrap();
}

#[test]
fn only_a_stream_that_asked_carries_what_older_apps_cannot_read() {
    use super::runs::Progress;
    use crate::protocol::{CommandSession, DeviceQuery, RunEvent, SecretAsk, SessionHost};

    let compacting = RunEvent::Compacting {};
    let compacted = RunEvent::Compacted {};
    let text = RunEvent::TextDelta { delta: "Hi".into() };
    let secret = RunEvent::DeviceQuery {
        query_id: "q".into(),
        query: DeviceQuery::Secret {
            ask: SecretAsk {
                prompt: "Password".into(),
                session: CommandSession {
                    host: SessionHost::Server,
                    number: 1,
                },
                command: "login".into(),
                cwd: String::new(),
            },
        },
    };
    let all = Progress {
        compacting: true,
        secrets: true,
    };
    let none = Progress::default();

    assert!(all.sends(&compacting));
    assert!(all.sends(&compacted));
    assert!(all.sends(&secret));
    assert!(!none.sends(&compacting));
    assert!(!none.sends(&compacted));
    assert!(!none.sends(&secret));
    assert!(none.sends(&text));
}
