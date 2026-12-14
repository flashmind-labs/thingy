//! Tests of the app protocol's root modules through the public API.

mod names {
    use iroh::SecretKey;
    use thingy_proto::names::*;

    #[test]
    fn names_are_stable() {
        let id = SecretKey::from_bytes(&[7; 32]).public();
        assert_eq!(username(&id), "sturdy-monkey-swim");
    }
}

mod link {
    use iroh::{EndpointId, SecretKey};
    use std::time::{Duration, SystemTime};
    use thingy_proto::link::*;

    fn keys() -> (SecretKey, EndpointId) {
        let device = SecretKey::from_bytes(&[3; 32]);
        let server = SecretKey::from_bytes(&[4; 32]).public();
        (device, server)
    }

    #[test]
    fn an_offer_survives_its_uri() {
        let (device, server) = keys();
        let now = SystemTime::now();
        let offer = LinkOffer::sign(&device, server, "MacBook", now).unwrap();
        let parsed = LinkOffer::parse(&offer.to_uri()).unwrap();
        assert_eq!(parsed, offer);
        assert_eq!(parsed.device, device.public());
        parsed.verify(server, now).unwrap();
        let code = parsed.code();
        assert_eq!(code.len(), 7);
        assert_eq!(code, offer.code());
    }

    #[test]
    fn a_changed_offer_is_refused() {
        let (device, server) = keys();
        let now = SystemTime::now();
        let mut offer = LinkOffer::sign(&device, server, "MacBook", now).unwrap();
        offer.name = "Evil".into();
        assert_eq!(offer.verify(server, now), Err(LinkError::BadSignature));

        let offer = LinkOffer::sign(&device, server, "MacBook", now).unwrap();
        let other = SecretKey::from_bytes(&[5; 32]).public();
        assert_eq!(offer.verify(other, now), Err(LinkError::BadSignature));

        let mut offer = LinkOffer::sign(&device, server, "MacBook", now).unwrap();
        offer.device = SecretKey::from_bytes(&[6; 32]).public();
        assert_eq!(offer.verify(server, now), Err(LinkError::BadSignature));
    }

    #[test]
    fn an_old_offer_expires() {
        let (device, server) = keys();
        let then = SystemTime::now();
        let offer = LinkOffer::sign(&device, server, "MacBook", then).unwrap();
        offer.verify(server, then + OFFER_TTL).unwrap();
        assert_eq!(
            offer.verify(server, then + OFFER_TTL + Duration::from_secs(1)),
            Err(LinkError::Expired)
        );
        assert_eq!(
            offer.verify(server, then - Duration::from_secs(120)),
            Err(LinkError::Expired)
        );
    }

    #[test]
    fn a_join_code_reads_from_its_uri_or_typed() {
        let uri = join_uri("K7QM4X9TRP");
        assert_eq!(join_code(&uri).as_deref(), Some("K7QM4X9TRP"));
        assert_eq!(join_code(" k7qm4-x9trp ").as_deref(), Some("K7QM4X9TRP"));
        assert_eq!(format_join_code("K7QM4X9TRP"), "K7QM4-X9TRP");
        assert_eq!(join_code("thingy-link:abc"), None);
        assert_eq!(join_code("short"), None);
    }

    #[test]
    fn a_server_offer_names_the_server() {
        let (device, server) = keys();
        let now = SystemTime::now();
        let own = LinkOffer::for_server(&device, "Thingy", now).unwrap();
        let parsed = LinkOffer::parse(&own.to_uri()).unwrap();
        assert_eq!(parsed.server(now), Some(device.public()));
        // A device's offer for another server is not a server's.
        let offer = LinkOffer::sign(&device, server, "MacBook", now).unwrap();
        assert_eq!(offer.server(now), None);
        assert_eq!(own.server(now + OFFER_TTL + Duration::from_secs(1)), None);
    }
}

mod urls {
    use thingy_proto::*;

    #[test]
    fn a_login_link_gives_its_token() {
        assert_eq!(
            login_token("thingy://login?token=abc.def").as_deref(),
            Some("abc.def")
        );
        assert_eq!(
            login_token("thingy://login/?x=1&token=a%2Db.c").as_deref(),
            Some("a-b.c")
        );
        assert_eq!(login_token("thingy://login"), None);
        assert_eq!(login_token("thingy://login?token="), None);
        assert_eq!(login_token("thingy://oauth?token=abc"), None);
    }

    #[test]
    fn share_token_reads_only_share_links() {
        assert_eq!(share_url("ab12"), "https://thingy.flashmind.com/s/ab12");
        assert_eq!(
            mcp_callback(
                "https://thingy.flashmind.com/oauth/callback?code=a%2Fb&state=s1&iss=https%3A%2F%2Fid.example"
            ),
            Some(McpCallback {
                code: "a/b".to_owned(),
                state: "s1".to_owned(),
                issuer: Some("https://id.example".to_owned()),
            })
        );
        assert_eq!(
            mcp_callback("thingy://oauth?state=s1&code=c"),
            Some(McpCallback {
                code: "c".to_owned(),
                state: "s1".to_owned(),
                issuer: None,
            })
        );
        assert_eq!(
            mcp_callback("https://thingy.flashmind.com/oauth/callback?code=c"),
            None
        );
        assert_eq!(
            mcp_callback("https://thingy.flashmind.com.evil/oauth/callback?code=c&state=s"),
            None
        );
        assert_eq!(mcp_callback("thingy://oauth?code=%zz&state=s"), None);
        assert_eq!(share_token(&share_url("ab12")), Some("ab12"));
        assert_eq!(
            share_token(" https://thingy.flashmind.com/s/ab12/\n"),
            Some("ab12")
        );
        assert_eq!(share_token(" thingy://share/ab12\n"), Some("ab12"));
        assert_eq!(share_token("thingy://share/"), None);
        assert_eq!(share_token("thingy://share/../x"), None);
        assert_eq!(share_token("https://thingy.flashmind.com/s/"), None);
        assert_eq!(
            share_token("https://thingy.flashmind.com.evil/s/ab12"),
            None
        );
        assert_eq!(share_token("http://thingy.flashmind.com/s/ab12"), None);
        assert_eq!(share_token("thingy://apps"), None);
        assert_eq!(group_token(&group_url("cd34")), Some("cd34"));
        assert_eq!(group_token("thingy://group/cd34"), Some("cd34"));
        assert_eq!(group_token(&share_url("cd34")), None);
    }

    #[test]
    fn group_code_reads_typed_codes_and_old_links() {
        assert_eq!(group_code("k7qm4-x9trp").as_deref(), Some("K7QM4X9TRP"));
        assert_eq!(group_code(" K7QM4 X9TRP\n").as_deref(), Some("K7QM4X9TRP"));
        assert_eq!(
            group_code(&group_url("7a2d5f90be13")).as_deref(),
            Some("7A2D5F90BE13")
        );
        assert_eq!(
            group_code("thingy://group/7a2d5f90be13").as_deref(),
            Some("7A2D5F90BE13")
        );
        assert_eq!(group_code("hey there!"), None);
        assert_eq!(group_code("ab"), None);
        assert_eq!(group_code(&share_url("cd34ef")), None);
        assert_eq!(format_group_code("K7QM4X9TRP"), "K7QM4-X9TRP");
        assert_eq!(format_group_code("7A2D5F90BE13"), "7A2D5F90BE13");
    }
}

mod secret {
    use thingy_proto::secret::*;

    #[test]
    fn debug_hides_the_secret() {
        let secret = SecretText::new("ghp_example1234");
        assert!(!format!("{secret:?}").contains("1234"));
        let body = rmp_serde::to_vec(&secret).unwrap();
        assert_eq!(
            rmp_serde::from_slice::<String>(&body).unwrap(),
            "ghp_example1234"
        );
    }
}

mod requests {
    use serde::Serialize;
    use thingy_proto::{
        http::{decode, encode},
        *,
    };
    use uuid::Uuid;

    #[test]
    fn chat_from_an_app_without_platform_decodes() {
        #[derive(Serialize)]
        struct Old {
            session_id: Uuid,
            request_id: Uuid,
            message: &'static str,
            images: Vec<String>,
            model: Option<String>,
            thinking: Option<ReasoningLevel>,
        }
        let old = Old {
            session_id: Uuid::nil(),
            request_id: Uuid::nil(),
            message: "hi",
            images: Vec::new(),
            model: None,
            thinking: None,
        };
        let buf = encode(&old).unwrap();
        assert_eq!(decode::<Chat>(&buf).unwrap().platform, None);
    }

    #[test]
    fn a_group_message_from_before_images_still_decodes() {
        #[derive(Serialize)]
        struct Old {
            group_id: String,
            request_id: Uuid,
            message: String,
        }
        let old = Old {
            group_id: "g1".into(),
            request_id: Uuid::new_v4(),
            message: "hi".into(),
        };
        let buf = encode(&old).unwrap();
        let decoded: SendToGroup = decode(&buf).unwrap();
        assert_eq!(decoded.message, "hi");
        assert!(decoded.images.is_empty());
    }

    #[test]
    fn a_request_skips_fields_a_newer_app_added() {
        #[derive(Serialize)]
        struct Newer {
            id: &'static str,
            extra: u8,
        }
        let buf = encode(&Newer { id: "r1", extra: 7 }).unwrap();
        assert_eq!(decode::<GetRun>(&buf).unwrap(), GetRun { id: "r1".into() });
        // A request with no fields yet, given one.
        #[derive(Serialize)]
        struct Given {
            extra: Option<u8>,
        }
        assert!(decode::<Health>(&encode(&Given { extra: None }).unwrap()).is_ok());
    }
}

mod chat {
    use thingy_proto::*;

    #[test]
    fn only_a_resolved_notice_names_a_question() {
        let question = PendingApproval {
            run_id: String::new(),
            query_id: "q1".into(),
            approval: Approval {
                app: "Gmail".into(),
                action: "Send email".into(),
                fields: Vec::new(),
            },
        };
        let resolved = Notice::resolved("chat".into(), question.clone());
        assert_eq!(resolved.resolved_question(), Some("q1"));
        assert!(resolved.title.is_empty());
        let asking = Notice {
            title: "Allow Gmail: Send email?".into(),
            changed: false,
            ..resolved.clone()
        };
        assert_eq!(asking.resolved_question(), None);
        let group = Notice {
            group: true,
            ..resolved
        };
        assert_eq!(group.resolved_question(), None);
    }
}

mod agents {
    mod flsh {
        use thingy_proto::*;

        #[test]
        fn sorts_and_quantizations_spell_as_flsh_does() {
            use strum::VariantArray;

            for q in FlshQuantization::VARIANTS {
                let text: &str = q.into();
                let wire = rmp_serde::to_vec(q).expect("encodes");
                assert_eq!(wire, rmp_serde::to_vec(text).expect("encodes"));
                assert_eq!(text.parse::<FlshQuantization>().ok(), Some(*q));
            }

            assert!("fp7".parse::<FlshQuantization>().is_err());
            // flsh's own enum reads what Thingy writes.
            for sort in FlshSort::VARIANTS {
                let text: &str = sort.into();
                let wire = rmp_serde::to_vec(sort).expect("encodes");
                assert_eq!(wire, rmp_serde::to_vec(text).expect("encodes"));
                let theirs: flashmind_types::ProviderSort =
                    rmp_serde::from_slice(&wire).expect("flsh reads it");
                assert_eq!(rmp_serde::to_vec(&theirs).expect("encodes"), wire);
            }
        }
    }

    mod sessions {
        use thingy_proto::*;

        fn image(name: &str, mime: &str, data: Vec<u8>) -> Upload {
            Upload {
                name: name.into(),
                mime: mime.into(),
                data,
            }
        }

        fn png(size: usize) -> Vec<u8> {
            let mut data = b"\x89PNG\r\n\x1a\n".to_vec();
            data.resize(size.max(data.len()), 0);
            data
        }

        #[test]
        fn agent_images_of_the_four_types_pass() {
            let mut webp = b"RIFF\0\0\0\0WEBPVP8 ".to_vec();
            webp.push(0);
            let images = [
                image("a.png", "image/png", png(100)),
                image("b.jpg", "image/jpeg", vec![0xff, 0xd8, 0xff, 0xe0]),
                image("c.gif", "image/gif", b"GIF89a..".to_vec()),
                image("d.webp", "image/webp", webp),
            ];
            assert_eq!(check_agent_images(&images), Ok(()));
            assert_eq!(check_agent_images(&[]), Ok(()));
        }

        #[test]
        fn agent_images_over_the_limits_are_refused() {
            let six: Vec<Upload> = (0..6)
                .map(|_| image("a.png", "image/png", png(10)))
                .collect();
            let error = check_agent_images(&six).unwrap_err().to_string();
            assert!(error.contains("At most 5 images"), "{error}");

            let big = [image("big.png", "image/png", png(MAX_AGENT_IMAGE + 1))];
            let error = check_agent_images(&big).unwrap_err().to_string();
            assert!(error.contains("big.png is over 5 MB"), "{error}");
            let at_limit = [image("ok.png", "image/png", png(MAX_AGENT_IMAGE))];
            assert_eq!(check_agent_images(&at_limit), Ok(()));

            let two = [
                image("a.png", "image/png", png(4 << 20)),
                image("b.png", "image/png", png(4 << 20)),
            ];
            let error = check_agent_images(&two).unwrap_err().to_string();
            assert!(error.contains("over 7 MB together"), "{error}");
        }

        #[test]
        fn agent_images_of_other_types_are_refused() {
            let svg = [image("a.svg", "image/svg+xml", b"<svg/>".to_vec())];
            let error = check_agent_images(&svg).unwrap_err().to_string();
            assert!(error.contains("a.svg is not a PNG"), "{error}");
            let lying = [image("a.png", "image/png", vec![0xff, 0xd8, 0xff])];
            let error = check_agent_images(&lying).unwrap_err().to_string();
            assert!(error.contains("not the image/png it says"), "{error}");
        }
    }
}

mod tool_details {
    use serde::{Deserialize, Serialize};
    use thingy_proto::{AgentEntry, AgentEntryKind, AgentToolCall};

    #[test]
    fn named_transcript_entries_work_with_released_readers_and_older_nodes() {
        #[derive(Serialize, Deserialize)]
        struct OldEntry {
            kind: AgentEntryKind,
            text: String,
        }
        let older = OldEntry {
            kind: AgentEntryKind::Tool {},
            text: "Wait [completed]".into(),
        };
        let bytes = rmp_serde::to_vec_named(&older).unwrap();
        let mut current: AgentEntry = rmp_serde::from_slice(&bytes).unwrap();
        assert!(current.tool.is_none());
        current.tool = Some(AgentToolCall {
            name: Some("Sleep".into()),
            ..AgentToolCall::default()
        });
        let bytes = rmp_serde::to_vec_named(&current).unwrap();
        let released: OldEntry = rmp_serde::from_slice(&bytes).unwrap();
        assert_eq!(released.kind, older.kind);
        assert_eq!(released.text, older.text);
    }
}
