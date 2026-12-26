//! The media tools over a fake service: nothing here asks a real one.

use super::{input::Picture, services::Making, *};
use crate::{
    account::user::{User, UserKey},
    agent::images,
    apps::permissions::ApprovalPayload,
    store::{PicturesOf, TestDb, test_chat, test_turn},
};
use async_trait::async_trait;
use base64::{Engine, engine::general_purpose::STANDARD};
use flashmind::types::{
    CompletionRequest, CompletionStream, FinishReason, ImageEditRequest, ImageGenRequest,
    LlmProvider, Provider, StreamEvent, TokenUsage, ToolRegistry, TtsRequest, VideoGenRequest,
    llm::{ModelCapabilities, ModelInfo},
    tool::{ToolContext, ToolResult},
};
use rust_decimal::Decimal;
use serde_json::{Value, json};
use std::sync::{Arc, Mutex};
use tokio_util::sync::CancellationToken;
use uuid::Uuid;

/// Two PNGs as far as anything here reads them, told apart by their size.
const ONE: &str = "iVBORw0KGgoAAAANSUhEUgAAAAEAAAABCAYAAAA=";
const TWO: &str = "iVBORw0KGgoAAAANSUhEUgAAAAIAAAACCAYAAAA=";
const MOVIE: &[u8] = b"\0\0\0\x18ftypmp42fake-video";

fn uri(data: &str) -> String {
    format!("data:image/png;base64,{data}")
}

/// What the fake service was asked.
enum Seen {
    Generate(ImageGenRequest),
    Edit(ImageEditRequest),
    Video(VideoGenRequest),
    Speech(TtsRequest),
}

#[derive(Default)]
struct Fake {
    seen: Mutex<Vec<Seen>>,
    /// Never answers, as a job that is still running.
    hangs: bool,
}

impl Fake {
    fn answer(&self, seen: Seen, media_type: &str, data: Vec<u8>) -> CompletionStream {
        self.seen.lock().unwrap().push(seen);

        if self.hangs {
            return Box::pin(futures::stream::pending());
        }

        Box::pin(futures::stream::iter([
            Ok(StreamEvent::ContentDelta("Working\n".into())),
            Ok(StreamEvent::Usage(TokenUsage {
                billed_usd: Some(Decimal::new(72, 2)),
                ..Default::default()
            })),
            Ok(StreamEvent::FileAttachment {
                filename: String::new(),
                media_type: media_type.into(),
                data,
            }),
        ]))
    }

    fn last(&self) -> Seen {
        self.seen
            .lock()
            .unwrap()
            .pop()
            .expect("the service was asked")
    }

    fn asked(&self) -> usize {
        self.seen.lock().unwrap().len()
    }
}

#[async_trait]
impl LlmProvider for Fake {
    fn name(&self) -> &str {
        "fake"
    }

    fn provider(&self) -> Provider {
        Provider::OpenRouter
    }

    fn complete(&self, _: CompletionRequest) -> CompletionStream {
        unreachable!("media tools never chat")
    }

    fn generate_image(&self, request: ImageGenRequest) -> CompletionStream {
        self.answer(
            Seen::Generate(request),
            "image/png",
            STANDARD.decode(ONE).unwrap(),
        )
    }

    fn edit_image(&self, request: ImageEditRequest) -> CompletionStream {
        self.answer(
            Seen::Edit(request),
            "image/png",
            STANDARD.decode(TWO).unwrap(),
        )
    }

    fn generate_video(&self, request: VideoGenRequest) -> CompletionStream {
        self.answer(Seen::Video(request), "video/mp4", MOVIE.to_vec())
    }

    fn text_to_speech(&self, request: TtsRequest) -> CompletionStream {
        self.seen.lock().unwrap().push(Seen::Speech(request));
        let piece = |data: &[u8]| {
            Ok(StreamEvent::AudioDelta {
                data: data.to_vec(),
                format: "mp3".into(),
            })
        };
        Box::pin(futures::stream::iter([
            piece(b"ID3-first"),
            piece(b"-second"),
            Ok(StreamEvent::Finished(FinishReason::Stop)),
        ]))
    }

    async fn list_models(&self) -> Option<Vec<ModelInfo>> {
        let model = |id: &str, video: bool| ModelInfo {
            id: id.into(),
            name: None,
            created_at: None,
            context_length: None,
            max_completion_tokens: None,
            capabilities: ModelCapabilities {
                video_generation: video,
                image_generation: !video,
                ..Default::default()
            },
            categories: Vec::new(),
            pricing: Default::default(),
            image: Default::default(),
        };
        Some(vec![
            model("maker/still", false),
            model("maker/motion", true),
        ])
    }
}

#[async_trait]
impl VoiceList for Fake {
    async fn voices(&self, model: &str) -> Vec<String> {
        match model {
            "elevenlabs/eleven-v4-turbo" => vec!["george".into(), "sarah".into()],
            _ => Vec::new(),
        }
    }
}

/// A chat of a user, with the tools over one fake OpenRouter.
struct Setup {
    _db: TestDb,
    user: Arc<User>,
    chat: Uuid,
    /// The chat's saved message.
    message: i64,
    fake: Arc<Fake>,
    sent: SentPictures,
}

impl Setup {
    async fn new(fake: Fake) -> Self {
        let db = TestDb::new().await.unwrap();
        let store = db.store().await.unwrap();
        let chat = test_chat("media");
        let message = test_turn(&store, &UserKey::for_test("alice"), chat, "hi", 1000)
            .await
            .unwrap();
        Self {
            user: User::for_test(store, "alice"),
            _db: db,
            chat,
            message,
            fake: Arc::new(fake),
            sent: SentPictures::default(),
        }
    }

    fn tools(&self, videos: bool, approved: Option<&str>) -> ToolRegistry {
        let mut registry = ToolRegistry::new();
        let media = Media {
            user: self.user.clone(),
            chat: self.chat,
            services: Services::of(vec![(Service::OpenRouter, self.fake.clone())]),
            sent: self.sent.clone(),
            voices: Arc::new(Fake::default()),
        };
        register(&mut registry, media, videos, approved.map(str::to_owned));
        registry
    }

    async fn call(&self, tool: &str, args: Value, approved: bool) -> ToolResult {
        let cancel = CancellationToken::new();
        self.tools(true, approved.then_some("call-1"))
            .get(tool)
            .unwrap()
            .execute(ToolContext::new("call-1", args, None, &cancel))
            .await
            .unwrap()
    }
}

fn output(result: &ToolResult) -> Value {
    assert!(result.is_success(), "{}", result.output());
    serde_json::from_str(&result.output()).unwrap()
}

#[tokio::test]
async fn a_picture_is_kept_and_can_be_changed_by_its_id() {
    let setup = Setup::new(Fake::default()).await;
    let made = output(
        &setup
            .call(IMAGE, json!({ "prompt": "A red fox!" }), false)
            .await,
    );
    let Seen::Generate(request) = setup.fake.last() else {
        panic!("not a new picture")
    };
    assert_eq!(request.model, "google/gemini-nano-banana-3");
    assert_eq!(request.prompt, "A red fox!");
    assert_eq!(made["action"], "send_image");
    assert_eq!(made["model"], "openrouter:google/gemini-nano-banana-3");
    let file = &made["images"][0]["file"];
    assert_eq!(file["name"], "a-red-fox.png");
    assert_eq!(file["mime"], "image/png");
    let id = file["id"].as_str().unwrap();
    let kept = setup.user.file_part(id, 0, 1000).await.unwrap().unwrap();
    assert_eq!(kept.data, STANDARD.decode(ONE).unwrap());

    let args = json!({ "prompt": "Now at night", "images": [{ "file_id": id }], "name": "night" });
    let changed = output(&setup.call(IMAGE, args, false).await);
    let Seen::Edit(request) = setup.fake.last() else {
        panic!("not a change")
    };
    assert_eq!(request.images, [uri(ONE)]);
    assert_eq!(changed["images"][0]["file"]["name"], "night.png");
}

#[tokio::test]
async fn an_attached_picture_is_the_newest_message_with_one() {
    let setup = Setup::new(Fake::default()).await;
    let edit = |place: usize| json!({ "prompt": "Tidy it", "images": [{ "attached": place }] });
    let none = setup.call(IMAGE, edit(1), false).await;
    assert!(
        none.output().contains("sent no picture"),
        "{}",
        none.output()
    );

    // From an earlier turn, as after the user allowed a card.
    let of = PicturesOf {
        chat: setup.chat,
        message: setup.message,
    };
    setup
        .user
        .save_pictures(of, &images::pictures(&[uri(ONE), uri(TWO)]))
        .await
        .unwrap();
    output(&setup.call(IMAGE, edit(2), false).await);
    let Seen::Edit(request) = setup.fake.last() else {
        panic!("not a change")
    };
    assert_eq!(request.images, [uri(TWO)]);

    // One sent now comes first, though the chat does not keep it yet; a message without
    // any changes nothing.
    setup.sent.sent(&[uri(ONE)]);
    setup.sent.sent(&[]);
    output(&setup.call(IMAGE, edit(1), false).await);
    let Seen::Edit(request) = setup.fake.last() else {
        panic!("not a change")
    };
    assert_eq!(request.images, [uri(ONE)]);
    let past = setup.call(IMAGE, edit(2), false).await;
    assert!(past.output().contains("has 1"), "{}", past.output());
    assert_eq!(setup.fake.asked(), 0);
}

#[tokio::test]
async fn a_video_asks_first_and_runs_once_allowed() {
    let setup = Setup::new(Fake::default()).await;
    setup.sent.sent(&[uri(ONE)]);
    let args = json!({
        "prompt": "It waves", "first_frame": { "attached": 1 }, "seconds": 6,
        "resolution": "720p", "sound": false
    });
    let asked = setup.call(VIDEO, args.clone(), false).await;
    assert!(asked.is_interrupt());
    assert_eq!(
        setup.fake.asked(),
        0,
        "nothing is spent before the user allows it"
    );
    let payload = asked.payload().unwrap();
    let card = &payload
        .as_any()
        .downcast_ref::<ApprovalPayload>()
        .unwrap()
        .approval;
    assert_eq!(card.action, "make a video");
    let shown: Vec<(&str, &str)> = card
        .fields
        .iter()
        .map(|field| (field.label.as_str(), field.value.as_str()))
        .collect();
    assert_eq!(
        shown,
        [
            ("Video", "It waves"),
            ("Model", "google/veo-3.1-fast on OpenRouter"),
            ("Length", "6 seconds"),
            ("Size", "720p"),
            ("Sound", "No"),
            ("Sends", "1 picture from this chat"),
            (
                "Cost",
                "Not known before it is made, on this server's OpenRouter account"
            ),
        ]
    );

    let made = output(&setup.call(VIDEO, args, true).await);
    let Seen::Video(request) = setup.fake.last() else {
        panic!("not a video")
    };
    assert_eq!(request.duration, Some(6));
    assert_eq!(request.generate_audio, Some(false));
    assert_eq!(request.frame_images[0].url, uri(ONE));
    assert_eq!(request.frame_images[0].frame_type, "first_frame");
    assert_eq!(made["action"], "send_file");
    assert_eq!(made["file"]["name"], "it-waves.mp4");
    assert_eq!(made["file"]["mime"], "video/mp4");
    assert_eq!(made["cost_usd"], "0.72");
}

#[tokio::test]
async fn a_call_that_cannot_run_never_shows_a_card() {
    let setup = Setup::new(Fake::default()).await;

    for args in [
        json!({ "prompt": "Waves", "first_frame": { "file_id": "nope" } }),
        json!({ "prompt": "Waves", "model": "fal:some/model" }),
        json!({ "prompt": "Waves", "model": "veo" }),
        json!({ "prompt": "Waves", "length": 6 }),
    ] {
        let refused = setup.call(VIDEO, args.clone(), false).await;
        assert!(!refused.is_interrupt() && !refused.is_success(), "{args}");
    }
}

#[tokio::test]
async fn stopping_the_turn_stops_the_wait() {
    let setup = Setup::new(Fake {
        hangs: true,
        ..Default::default()
    })
    .await;
    let cancel = CancellationToken::new();
    cancel.cancel();
    let tools = setup.tools(false, None);
    let ctx = ToolContext::new("call-1", json!({ "prompt": "A fox" }), None, &cancel);
    let stopped = tools.get(IMAGE).unwrap().execute(ctx).await.unwrap();
    assert!(stopped.output().contains("stopped"), "{}", stopped.output());
}

#[tokio::test]
async fn models_are_listed_by_what_they_make() {
    let setup = Setup::new(Fake::default()).await;
    let listed = output(
        &setup
            .call("media_models", json!({ "makes": "video" }), false)
            .await,
    );
    assert_eq!(
        listed["models"],
        json!([{ "model": "openrouter:maker/motion", "name": null }])
    );
    assert_eq!(listed["services_with_a_key"], "openrouter");
}

#[tokio::test]
async fn only_a_watched_turn_makes_videos_and_no_key_means_no_tools() {
    let setup = Setup::new(Fake::default()).await;
    let offered = setup.tools(false, None);
    let mut names = offered.list();
    names.sort();
    assert_eq!(names, ["audio_gen", "image_gen", "media_models", "voices"]);

    let mut registry = ToolRegistry::new();
    let media = Media {
        user: setup.user.clone(),
        chat: setup.chat,
        services: Services::new(|_| None),
        sent: SentPictures::default(),
        voices: Arc::new(Fake::default()),
    };
    register(&mut registry, media, true, None);
    assert!(registry.list().is_empty());
}

#[test]
fn every_service_starts_with_a_key_and_models_name_theirs() {
    let services = Services::new(|_| Some("test-key".to_owned().into()));
    assert_eq!(
        services.slugs(),
        "openrouter, openai, google, fal, venice, zai, elevenlabs, mistral"
    );
    let picked = services
        .pick(Some("venice:wan-2-7:fast"), Making::Video)
        .unwrap();
    assert_eq!(
        (picked.service, picked.model.as_str()),
        (Service::Venice, "wan-2-7:fast")
    );

    let only =
        |own| Services::new(move |service| (service == own).then(|| "key".to_owned().into()));
    let venice = only(Service::Venice);
    let from_picture = venice.pick(None, Making::VideoFromPicture).unwrap();
    assert_eq!(from_picture.model, "wan-3-0-image-to-video");
    // Without a usual model for it, the call has to name one.
    assert!(venice.pick(None, Making::VideoFromPictures).is_err());
}

#[tokio::test]
async fn a_video_its_service_would_refuse_never_shows_a_card() {
    let setup = Setup::new(Fake::default()).await;

    for (service, args, says) in [
        (
            Service::Google,
            json!({ "prompt": "Waves", "sound": false }),
            "sound",
        ),
        (Service::Venice, json!({ "prompt": "Waves" }), "seconds"),
    ] {
        let mut registry = ToolRegistry::new();
        let media = Media {
            user: setup.user.clone(),
            chat: setup.chat,
            services: Services::of(vec![(service, setup.fake.clone())]),
            sent: setup.sent.clone(),
            voices: Arc::new(Fake::default()),
        };
        register(&mut registry, media, true, None);
        let cancel = CancellationToken::new();
        let ctx = ToolContext::new("call-1", args, None, &cancel);
        let refused = registry.get(VIDEO).unwrap().execute(ctx).await.unwrap();
        assert!(!refused.is_interrupt() && !refused.is_success());
        assert!(refused.output().contains(says), "{}", refused.output());
    }
}

#[test]
fn a_picture_is_named_one_way() {
    let read = |value: Value| serde_json::from_value::<Picture>(value);
    assert_eq!(
        read(json!({ "attached": 1 })).unwrap(),
        Picture::Attached(1)
    );
    assert_eq!(
        read(json!({ "file_id": "f" })).unwrap(),
        Picture::FileId("f".into())
    );
    assert!(read(json!({ "attached": 1, "file_id": "f" })).is_err());
    assert!(read(json!({ "url": "https://example.com/a.png" })).is_err());
}

#[tokio::test]
async fn text_is_read_aloud_in_the_voice_asked_for() {
    let setup = Setup::new(Fake::default()).await;
    let made = output(
        &setup
            .call(AUDIO, json!({ "text": "Good evening" }), false)
            .await,
    );
    let Seen::Speech(request) = setup.fake.last() else {
        panic!("not speech")
    };
    assert_eq!(
        (&*request.model, &*request.voice),
        ("elevenlabs/eleven-v4-turbo", "george")
    );
    assert_eq!(made["action"], "send_file");
    assert_eq!(made["file"]["name"], "good-evening.mp3");
    assert_eq!(made["file"]["mime"], "audio/mpeg");
    let id = made["file"]["id"].as_str().unwrap();
    let kept = setup.user.file_part(id, 0, 1000).await.unwrap().unwrap();
    assert_eq!(kept.data, b"ID3-first-second");

    let other = json!({ "text": "Hi", "model": "openrouter:maker/speaks" });
    let refused = setup.call(AUDIO, other, false).await;
    assert!(refused.output().contains("voice"), "{}", refused.output());
    assert_eq!(setup.fake.asked(), 0, "nothing is spent without a voice");
}

#[tokio::test]
async fn voices_are_listed_for_a_model() {
    let setup = Setup::new(Fake::default()).await;
    let listed = output(&setup.call("voices", json!({ "query": "SAR" }), false).await);
    assert_eq!(listed["model"], "openrouter:elevenlabs/eleven-v4-turbo");
    assert_eq!(
        listed["voices"],
        json!([{ "voice": "sarah", "name": "sarah" }])
    );

    let unknown = json!({ "model": "openrouter:maker/unknown" });
    assert!(!setup.call("voices", unknown, false).await.is_success());
}

#[tokio::test]
async fn a_service_that_only_speaks_makes_no_pictures() {
    let setup = Setup::new(Fake::default()).await;
    let mut registry = ToolRegistry::new();
    let media = Media {
        user: setup.user.clone(),
        chat: setup.chat,
        services: Services::of(vec![(Service::ElevenLabs, setup.fake.clone())]),
        sent: setup.sent.clone(),
        voices: Arc::new(Fake::default()),
    };
    register(&mut registry, media, true, None);
    let mut names = registry.list();
    names.sort();
    assert_eq!(names, ["audio_gen", "media_models", "voices"]);
}
