//! Tests of the app protocol's root modules through the public API.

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
    fn mcp_callbacks_read_only_their_own_links() {
        assert_eq!(
            mcp_callback("thingy://oauth?code=a%2Fb&state=s1&iss=https%3A%2F%2Fid.example"),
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
        assert_eq!(mcp_callback("thingy://oauth?code=c"), None);
        assert_eq!(
            mcp_callback("https://example.com/oauth/callback?code=c&state=s"),
            None
        );
        assert_eq!(mcp_callback("thingy://oauth?code=%zz&state=s"), None);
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
    fn a_notice_without_waiting_decodes_false() {
        #[derive(serde::Serialize)]
        struct OlderNotice<'a> {
            title: &'a str,
            body: &'a str,
            session_id: &'a str,
            app: Option<&'a str>,
            approval: Option<PendingApproval>,
            changed: bool,
            group: bool,
        }
        let wire = http::encode(&OlderNotice {
            title: "Done",
            body: "Ready",
            session_id: "s1",
            app: None,
            approval: None,
            changed: false,
            group: false,
        })
        .expect("encodes");
        let decoded: Notice = http::decode(&wire).expect("decodes");
        assert!(!decoded.waiting);
        assert_eq!(decoded.title, "Done");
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

mod model_choices {
    use serde::{Deserialize, Serialize};
    use thingy_proto::{
        ListedMediaModel, MediaModelKind, MediaModelPrice, MediaPriceUnit, ModelChoiceInfo,
        OwnerModelChoices,
        http::{decode, encode},
    };

    #[test]
    fn owner_model_choices_stay_compatible_across_media_prices_and_new_units() {
        #[derive(Serialize, Deserialize)]
        struct ReleasedChoices {
            models: Vec<ModelChoiceInfo>,
            #[serde(default)]
            decision_models: Vec<ModelChoiceInfo>,
        }

        let older = ReleasedChoices {
            models: Vec::new(),
            decision_models: Vec::new(),
        };
        let decoded: OwnerModelChoices = decode(&encode(&older).unwrap()).unwrap();
        assert!(decoded.media_prices.is_empty());
        assert!(decoded.media_models.is_empty());

        let current = OwnerModelChoices {
            models: Vec::new(),
            decision_models: Vec::new(),
            media_prices: vec![
                MediaModelPrice {
                    id: "openrouter:google/veo-3.1-fast".to_owned(),
                    usd: 0.1,
                    unit: MediaPriceUnit::Second,
                },
                MediaModelPrice {
                    id: "openrouter:google/gemini-nano-banana-3".to_owned(),
                    usd: 30.0,
                    unit: MediaPriceUnit::MillionTokens,
                },
            ],
            media_models: vec![ListedMediaModel {
                id: "openrouter:google/gemini-nano-banana-3".to_owned(),
                label: "Nano Banana 3".to_owned(),
                service: "OpenRouter".to_owned(),
                kind: MediaModelKind::Image,
                created: Some(1_796_749_366),
                from_text: true,
                from_image_id: Some("openrouter:google/gemini-nano-banana-3".to_owned()),
                reference_id: None,
                max_images: 14,
                uses_first_frame: false,
                max_input_pixels: Some(16_777_216),
                min_input_edge: None,
                input_divisor: None,
                resolutions: vec!["1K".to_owned(), "2K".to_owned(), "4K".to_owned()],
                aspect_ratios: vec!["auto".to_owned(), "1:1".to_owned()],
                crop_tiers: vec![1024, 2048, 4096],
            }],
        };
        let released: ReleasedChoices = decode(&encode(&current).unwrap()).unwrap();
        assert!(released.models.is_empty());

        #[derive(Serialize)]
        struct FuturePrice<'a> {
            id: &'a str,
            usd: f64,
            unit: &'a str,
        }
        #[derive(Serialize)]
        struct FutureChoices<'a> {
            models: Vec<ModelChoiceInfo>,
            decision_models: Vec<ModelChoiceInfo>,
            media_prices: Vec<FuturePrice<'a>>,
        }
        let future = FutureChoices {
            models: Vec::new(),
            decision_models: Vec::new(),
            media_prices: vec![FuturePrice {
                id: "fal:example/model",
                usd: 0.25,
                unit: "frame",
            }],
        };
        let fallback: OwnerModelChoices = decode(&encode(&future).unwrap()).unwrap();
        assert_eq!(fallback.media_prices[0].unit, MediaPriceUnit::Unknown);
    }
}

mod edit_image {
    use serde::{Deserialize, Serialize};
    use thingy_proto::{
        EditImageReply, FileRef, ImageEditFailure,
        http::{decode, encode},
    };
    use uuid::Uuid;

    #[test]
    fn edit_image_reply_stays_compatible_across_extra_files() {
        #[derive(Serialize, Deserialize)]
        struct ReleasedReply {
            session_id: Uuid,
            file: Option<FileRef>,
            model: Option<String>,
            cost_usd: Option<String>,
            failure: Option<ImageEditFailure>,
        }

        let session_id = Uuid::nil();
        let older = ReleasedReply {
            session_id,
            file: Some(FileRef {
                id: "f1".to_owned(),
                name: "edit-1.png".to_owned(),
                mime: "image/png".to_owned(),
                size: 128,
            }),
            model: Some("fal:alibaba/qwen-image-3.5/edit".to_owned()),
            cost_usd: Some("0.02".to_owned()),
            failure: None,
        };
        let decoded: EditImageReply = decode(&encode(&older).unwrap()).unwrap();
        assert!(decoded.extra_files.is_empty());

        let multi = EditImageReply {
            session_id,
            file: older.file,
            extra_files: vec![FileRef {
                id: "f2".to_owned(),
                name: "edit-2.png".to_owned(),
                mime: "image/png".to_owned(),
                size: 256,
            }],
            model: older.model,
            cost_usd: older.cost_usd,
            failure: None,
            input_tokens: Some(100),
            output_tokens: Some(200),
            total_tokens: Some(300),
            edits: Vec::new(),
        };
        let released: ReleasedReply = decode(&encode(&multi).unwrap()).unwrap();
        assert_eq!(released.file.unwrap().id, "f1");
    }
}
