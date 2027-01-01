#[test]
fn released_apps_keep_their_routes_and_stream_shapes() {
    {
        super::router().check().unwrap();
    }

    {
        use super::runs::Progress;
        use crate::protocol::{
            ChoiceAsk, ChoiceOption, CommandSession, DeviceQuery, RunEvent, SecretAsk, SessionHost,
        };

        let compacting = RunEvent::Compacting {};
        let compacted = RunEvent::Compacted {};
        let read_shared = RunEvent::ReadShared {};
        let arguments = RunEvent::ToolArguments {
            call_id: "c".into(),
            arguments: "{}".into(),
        };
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
        let choice = RunEvent::DeviceQuery {
            query_id: "c".into(),
            query: DeviceQuery::Choice {
                ask: ChoiceAsk {
                    question: "Which account?".into(),
                    options: vec![
                        ChoiceOption {
                            label: "Work".into(),
                            description: String::new(),
                        },
                        ChoiceOption {
                            label: "Personal".into(),
                            description: String::new(),
                        },
                    ],
                    multi_select: false,
                },
            },
        };
        let all = Progress {
            compacting: true,
            secrets: true,
            choices: true,
            agents: true,
            read_shared: true,
            tool_arguments: true,
        };
        let none = Progress::default();

        assert!(all.sends(&compacting));
        assert!(all.sends(&compacted));
        assert!(all.sends(&secret));
        assert!(all.sends(&choice));
        assert!(all.sends(&read_shared));
        assert!(all.sends(&arguments));
        assert!(!none.sends(&compacting));
        assert!(!none.sends(&compacted));
        assert!(!none.sends(&secret));
        assert!(!none.sends(&choice));
        assert!(!none.sends(&read_shared));
        assert!(!none.sends(&arguments));
        assert!(none.sends(&text));
    }
}
