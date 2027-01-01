//! `image_gen` crop editing and pixel-lock invariants over a local HTTP image endpoint.

use super::*;
use crate::{
    account::user::UserKey,
    store::{TestDb, test_chat, test_turn},
    tools::media::services::Service,
};
use axum::{
    Json, Router,
    extract::State,
    routing::{get, post},
};
use base64::{Engine, engine::general_purpose::STANDARD};
use flashmind::{
    llm::OpenRouterProvider,
    types::{
        CompletionRequest, CompletionStream, FinishReason, LlmProvider, Provider, StreamEvent,
    },
};
use image::{ImageFormat, Rgba, RgbaImage};
use std::{io::Cursor, sync::Mutex};
use tokio_util::sync::CancellationToken;

struct NoVoices;

#[async_trait]
impl VoiceList for NoVoices {
    async fn voices(&self, _model: &str) -> Vec<String> {
        Vec::new()
    }
}

struct FakeState {
    requests: Mutex<Vec<Value>>,
    reply_patch: Mutex<RgbaImage>,
}

/// Minimal `fal` provider (`supports_resolution == false`) recording `ImageEditRequest`s.
#[derive(Default)]
struct FakeFal {
    edits: Mutex<Vec<ImageEditRequest>>,
}

#[async_trait]
impl LlmProvider for FakeFal {
    fn name(&self) -> &str {
        "fal"
    }

    fn provider(&self) -> Provider {
        Provider::Custom("fal".into())
    }

    fn complete(&self, _request: CompletionRequest) -> CompletionStream {
        unreachable!("chat completions are not used in media tool tests")
    }

    fn edit_image(&self, request: ImageEditRequest) -> CompletionStream {
        self.edits.lock().unwrap().push(request);
        let patch = solid_image(64, 64, Rgba([220, 40, 180, 255]));
        let data = encode_png(&patch);
        Box::pin(futures::stream::iter([
            Ok(StreamEvent::FileAttachment {
                filename: String::new(),
                media_type: "image/png".into(),
                data,
            }),
            Ok(StreamEvent::Finished(FinishReason::Stop)),
        ]))
    }
}

struct Setup {
    _db: TestDb,
    user: Arc<User>,
    chat: Uuid,
    sent: SentPictures,
    state: Arc<FakeState>,
    fal: Arc<FakeFal>,
    tools: ToolRegistry,
}

impl Setup {
    async fn new(reply_patch: RgbaImage) -> Self {
        let db = TestDb::new().await.unwrap();
        let store = db.store().await.unwrap();
        let chat = test_chat("media-crop");
        test_turn(&store, &UserKey::for_test("alice"), chat, "hi", 1000)
            .await
            .unwrap();
        let user = User::for_test(store, "alice");

        let state = Arc::new(FakeState {
            requests: Mutex::new(Vec::new()),
            reply_patch: Mutex::new(reply_patch),
        });
        let app = Router::new()
            .route("/images/models", get(|| async { Json(json!({"data": [
                {
                    "id": "google/gemini-nano-banana-3",
                    "supported_parameters": {"resolution": {"type": "enum", "values": ["2K", "512", "1K"]}}
                },
                {
                    "id": "recraft/square-one-ref",
                    "supported_parameters": {
                        "input_references": {"type": "range", "min": 1, "max": 1, "min_edge": 256, "max_pixels": 4194304},
                        "aspect_ratio": {"type": "enum", "values": ["1:1"]}
                    }
                },
                {
                    "id": "black-forest-labs/flux-3-1-image",
                    "supported_parameters": {
                        "input_references": {"type": "range", "min": 0, "max": 10, "max_pixels": 262144},
                        "resolution": {"type": "enum", "values": ["1K", "2K", "4K"]}
                    }
                }
            ]})) }))
            .route(
                "/images",
                post(
                    |State(state): State<Arc<FakeState>>, Json(body): Json<Value>| async move {
                        state.requests.lock().unwrap().push(body);
                        let png = encode_png(&state.reply_patch.lock().unwrap());
                        Json(json!({
                            "data": [{
                                "b64_json": STANDARD.encode(png),
                                "media_type": "image/png"
                            }]
                        }))
                    },
                ),
            )
            .with_state(state.clone());
        let listener = tokio::net::TcpListener::bind(("127.0.0.1", 0))
            .await
            .unwrap();
        let url = format!("http://{}", listener.local_addr().unwrap());
        tokio::spawn(async move { axum::serve(listener, app).await });

        let openrouter = Arc::new(
            OpenRouterProvider::new("test-key".into()).with_base_url(url.parse().unwrap()),
        );
        let fal = Arc::new(FakeFal::default());
        let services = Services::for_test(
            vec![
                (Service::OpenRouter, openrouter.clone()),
                (Service::Fal, fal.clone()),
            ],
            openrouter,
        );
        let sent = SentPictures::default();
        let media = Media {
            user: user.clone(),
            chat,
            services,
            sent: sent.clone(),
            voices: Arc::new(NoVoices),
            vision: None,
        };
        let mut tools = ToolRegistry::new();
        register(&mut tools, media, false, Approved::default());

        Self {
            _db: db,
            user,
            chat,
            sent,
            state,
            fal,
            tools,
        }
    }

    async fn call(&self, args: Value) -> ToolResult {
        let cancel = CancellationToken::new();
        let ctx = ToolContext::new("call-img", args, None, &cancel);
        self.tools.get(IMAGE).unwrap().execute(ctx).await.unwrap()
    }

    async fn call_edit(&self, args: Value) -> ToolResult {
        let cancel = CancellationToken::new();
        let ctx = ToolContext::new("call-edit", args, None, &cancel);
        self.tools.get(EDIT).unwrap().execute(ctx).await.unwrap()
    }

    async fn keep_png(&self, name: &str, image: &RgbaImage) -> String {
        let bytes = encode_png(image);
        self.user
            .save_file(self.chat, name, "image/png", &bytes)
            .await
            .unwrap()
    }

    async fn read_kept_png(&self, file_id: &str) -> RgbaImage {
        let bytes = self
            .user
            .file_part(file_id, 0, files::MAX_FILE)
            .await
            .unwrap()
            .expect("saved image exists")
            .data;
        image::load_from_memory(&bytes).unwrap().into_rgba8()
    }
}

fn pattern_image(width: u32, height: u32) -> RgbaImage {
    RgbaImage::from_fn(width, height, |x, y| {
        Rgba([
            ((x * 3 + 17) & 0xff) as u8,
            ((y * 5 + 29) & 0xff) as u8,
            (((x + y) * 7 + 43) & 0xff) as u8,
            (140 + ((x ^ y) % 115)) as u8,
        ])
    })
}

fn solid_image(width: u32, height: u32, color: Rgba<u8>) -> RgbaImage {
    RgbaImage::from_pixel(width, height, color)
}

fn encode_png(image: &RgbaImage) -> Vec<u8> {
    let mut out = Cursor::new(Vec::new());
    image.write_to(&mut out, ImageFormat::Png).unwrap();
    out.into_inner()
}

fn data_url(image: &RgbaImage) -> String {
    format!(
        "data:image/png;base64,{}",
        STANDARD.encode(encode_png(image))
    )
}

fn decode_data_url(url: &str) -> RgbaImage {
    let encoded = url
        .strip_prefix("data:image/png;base64,")
        .expect("PNG data URL");
    let bytes = STANDARD.decode(encoded).unwrap();
    image::load_from_memory(&bytes).unwrap().into_rgba8()
}

#[tokio::test]
async fn crop_edit_sends_aligned_square_crops_and_preserves_unmarked_rgba_pixels() {
    let edited_color = Rgba([12, 240, 34, 255]);
    // Return an upscaled 108x108 patch (2x the 54x54 crop frame) painted entirely green,
    // including the context border and the gap between the two edit boxes.
    let setup = Setup::new(solid_image(108, 108, edited_color)).await;

    let base = pattern_image(120, 80);
    let base_id = setup.keep_png("photo.png", &base).await;

    // Simulate a 2-stage rounded guide (77x52 for 120x80: |77*80 - 52*120|*2 = 160 > 120)
    // with a bright red marker inside the first box.
    let mut guide = solid_image(77, 52, Rgba([20, 20, 20, 255]));
    for y in 14..25 {
        for x in 20..26 {
            guide.put_pixel(x, y, Rgba([255, 0, 0, 255]));
        }
    }
    setup.sent.sent(&[data_url(&guide)]);

    let result = setup
        .call(json!({
            "prompt": "Use image 1 as the base image and image 2 to locate the marked signs; inside the red box, paint the two marked signs green. Keep everything else identical to image 1.",
            "images": [{"file_id": base_id}, {"attached": 1}],
            "crop_edit": true,
            "size": "2K",
            "edit_boxes": [
                {"ymin": 250, "xmin": 250, "ymax": 500, "xmax": 350},
                {"ymin": 250, "xmin": 450, "ymax": 500, "xmax": 550}
            ]
        }))
        .await;
    assert!(result.is_success(), "{}", result.output());

    // Inspect the actual OpenRouter `/images` HTTP payload.
    let requests = setup.state.requests.lock().unwrap().clone();
    assert_eq!(requests.len(), 1);
    let sent = &requests[0];
    assert_eq!(sent["model"], "google/gemini-nano-banana-3");
    assert_eq!(sent["resolution"], "2K");
    assert!(sent.get("size").is_none());

    let refs = sent["input_references"].as_array().unwrap();
    assert_eq!(refs.len(), 2);
    let crop_base = decode_data_url(refs[0]["image_url"]["url"].as_str().unwrap());
    let crop_guide = decode_data_url(refs[1]["image_url"]["url"].as_str().unwrap());

    // Union of boxes [30..42, 20..40] and [54..66, 20..40] is [30..66, 20..40] (36x20).
    // Quarter-span padding adds 9 px on each side -> 54x54 square at (21, 3).
    assert_eq!(crop_base.dimensions(), (54, 54));
    assert_eq!(crop_guide.dimensions(), (54, 54));
    for cy in 0..54 {
        for cx in 0..54 {
            assert_eq!(crop_base.get_pixel(cx, cy), base.get_pixel(21 + cx, 3 + cy));
        }
    }
    // Center of the red marker (base x=36, y=30 -> crop x=15, y=27) stays red in the aligned guide crop.
    let marker = crop_guide.get_pixel(15, 27);
    assert!(marker[0] > 200 && marker[1] < 50 && marker[2] < 50);

    // Inspect tool result metadata & saved PNG pixels.
    let output: Value = serde_json::from_str(&result.output()).unwrap();
    assert_eq!(output["file"]["mime"], "image/png");
    assert_eq!(
        output["file"]["name"],
        "paint-the-two-marked-signs-green.png"
    );
    assert_eq!(output["locked_pixels"], true);
    assert_eq!(
        output["sources"],
        json!([{"file_id": base_id}, {"attached": 1}])
    );

    let saved = setup
        .read_kept_png(output["file"]["id"].as_str().unwrap())
        .await;
    assert_eq!(saved.dimensions(), (120, 80));

    for y in 0..80 {
        for x in 0..120 {
            let in_box_a = (30..42).contains(&x) && (20..40).contains(&y);
            let in_box_b = (54..66).contains(&x) && (20..40).contains(&y);
            if in_box_a || in_box_b {
                assert_eq!(
                    *saved.get_pixel(x, y),
                    edited_color,
                    "selected pixel ({x}, {y}) was not updated"
                );
            } else {
                assert_eq!(
                    saved.get_pixel(x, y),
                    base.get_pixel(x, y),
                    "outside pixel ({x}, {y}) changed (must stay lossless, with no feathering bleed)"
                );
            }
        }
    }
}

#[tokio::test]
async fn crop_edit_clamps_non_square_span_and_defaults_to_full_image_when_off() {
    let setup = Setup::new(solid_image(120, 48, Rgba([200, 100, 50, 255]))).await;
    let base = pattern_image(120, 48);
    setup.sent.sent(&[data_url(&base)]);

    // Wide box (96 px wide on a 120x48 banner) exceeds short side 48, so crop clamps to 120x48;
    // fal ignores `size` because its profile has `supports_resolution == false`.
    let result = setup
        .call(json!({
            "prompt": "Recolor the banner stripe.",
            "model": "fal:fal-ai/flux-2/edit",
            "images": [{"attached": 1}],
            "crop_edit": true,
            "size": "2K",
            "edit_boxes": [{"ymin": 250, "xmin": 100, "ymax": 750, "xmax": 900}]
        }))
        .await;
    assert!(result.is_success(), "{}", result.output());

    {
        let fal_edits = setup.fal.edits.lock().unwrap();
        assert_eq!(fal_edits.len(), 1);
        assert_eq!(fal_edits[0].resolution, None);
        assert!(fal_edits[0].edit_boxes.is_empty());
        let sent_crop = decode_data_url(&fal_edits[0].images[0]);
        assert_eq!(sent_crop.dimensions(), (120, 48));
    }

    let output: Value = serde_json::from_str(&result.output()).unwrap();
    let saved = setup
        .read_kept_png(output["file"]["id"].as_str().unwrap())
        .await;
    for y in 0..48 {
        for x in 0..120 {
            let inside = (12..108).contains(&x) && (12..36).contains(&y);
            if inside {
                assert_eq!(*saved.get_pixel(x, y), Rgba([220, 40, 180, 255]));
            } else {
                assert_eq!(saved.get_pixel(x, y), base.get_pixel(x, y));
            }
        }
    }

    // Without `crop_edit` (defaults to false), full uncropped image and explicit pixel `size` are sent.
    let full = setup
        .call(json!({
            "prompt": "Add warm evening light across the banner.",
            "images": [{"attached": 1}],
            "size": "1024x1024"
        }))
        .await;
    assert!(full.is_success(), "{}", full.output());
    let requests = setup.state.requests.lock().unwrap();
    assert_eq!(requests.len(), 1);
    assert_eq!(requests[0]["size"], "1024x1024");
    let full_sent = decode_data_url(
        requests[0]["input_references"][0]["image_url"]["url"]
            .as_str()
            .unwrap(),
    );
    assert_eq!(full_sent.dimensions(), (120, 48));
}

#[tokio::test]
async fn crop_edit_rejects_incompatible_options_and_unsafe_inputs() {
    let setup = Setup::new(solid_image(32, 32, Rgba([0, 0, 0, 255]))).await;
    let base = pattern_image(40, 20);
    let square = pattern_image(20, 20);
    setup
        .sent
        .sent(&[data_url(&base), data_url(&square), data_url(&base)]);

    let box_ok = json!([{"ymin": 100, "xmin": 100, "ymax": 600, "xmax": 600}]);
    let cases = [
        (
            json!({"prompt": "edit", "images": [{"attached": 1}], "crop_edit": true}),
            "crop_edit requires edit_boxes",
        ),
        (
            json!({"prompt": "edit", "crop_edit": true, "edit_boxes": box_ok}),
            "clean base and at most one aligned guide",
        ),
        (
            json!({
                "prompt": "edit",
                "images": [{"attached": 1}, {"attached": 2}, {"attached": 3}],
                "crop_edit": true,
                "edit_boxes": box_ok
            }),
            "clean base and at most one aligned guide",
        ),
        (
            json!({
                "prompt": "edit",
                "images": [{"attached": 1}],
                "crop_edit": true,
                "edit_boxes": box_ok,
                "aspect_ratio": "16:9"
            }),
            "Omit mask, markup, aspect_ratio and style",
        ),
        (
            json!({
                "prompt": "edit",
                "images": [{"attached": 1}],
                "crop_edit": true,
                "edit_boxes": box_ok,
                "size": "9000x1024"
            }),
            "at most 8192 per side",
        ),
        (
            json!({
                "prompt": "edit",
                "images": [{"attached": 1}],
                "crop_edit": true,
                "edit_boxes": box_ok,
                "size": "4097x4096"
            }),
            "16777216 pixels",
        ),
        (
            json!({
                "prompt": "edit",
                "images": [{"attached": 1}, {"attached": 2}],
                "crop_edit": true,
                "edit_boxes": box_ok
            }),
            "same aspect ratio as image 1",
        ),
        (
            json!({
                "prompt": "edit",
                "images": [{"attached": 2}],
                "crop_edit": true,
                "edit_boxes": [{"ymin": 100, "xmin": 1, "ymax": 600, "xmax": 2}]
            }),
            "contains no pixels",
        ),
    ];

    for (args, expected) in cases {
        let res = setup.call(args).await;
        assert!(!res.is_success(), "expected failure containing {expected}");
        assert!(
            res.output().contains(expected),
            "expected {expected:?} in {:?}",
            res.output()
        );
    }

    assert!(setup.state.requests.lock().unwrap().is_empty());
}

#[tokio::test]
async fn crop_edit_keeps_a_native_photo_larger_than_the_tile_limit() {
    let green = Rgba([0, 180, 0, 255]);
    let setup = Setup::new(solid_image(512, 512, green)).await;
    let mut bytes = Cursor::new(Vec::new());
    image::GrayImage::new(4006, 5333)
        .write_to(&mut bytes, ImageFormat::Png)
        .unwrap();
    let original = format!(
        "data:image/png;base64,{}",
        STANDARD.encode(bytes.into_inner())
    );
    let guide = solid_image(769, 1024, Rgba([235, 0, 0, 255]));
    setup.sent.sent(&[original, data_url(&guide)]);

    let result = setup
        .call(json!({
            "prompt": "Make the marked area green.",
            "images": [{"attached": 1}, {"attached": 2}],
            "crop_edit": true,
            "edit_boxes": [{"xmin": 0, "ymin": 0, "xmax": 10, "ymax": 5}]
        }))
        .await;
    assert!(result.is_success(), "{}", result.output());
    {
        let requests = setup.state.requests.lock().unwrap();
        let refs = requests[0]["input_references"].as_array().unwrap();
        assert_eq!(refs.len(), 2);
        for picture in refs {
            let tile = decode_data_url(picture["image_url"]["url"].as_str().unwrap());
            // The catalog offers 512 below this model's default 1K tier.
            assert_eq!(tile.dimensions(), (512, 512));
        }
    }

    let output: Value = serde_json::from_str(&result.output()).unwrap();
    let saved = setup
        .read_kept_png(output["file"]["id"].as_str().unwrap())
        .await;
    assert_eq!(saved.dimensions(), (4006, 5333));
    assert_eq!(*saved.get_pixel(39, 26), green);
    let unchanged = Rgba([0, 0, 0, 255]);
    assert_eq!(*saved.get_pixel(40, 26), unchanged);
    assert_eq!(*saved.get_pixel(39, 27), unchanged);
    assert_eq!(*saved.get_pixel(4005, 5332), unchanged);
}

#[tokio::test]
async fn jpeg_base_photos_save_compact_jpeg_edits_while_transparent_pngs_stay_png() {
    let edited_color = Rgba([240, 40, 30, 255]);
    let setup = Setup::new(solid_image(128, 128, edited_color)).await;

    // Pseudo-noisy camera photo encoded as JPEG: must save back as `image/jpeg` (.jpg) in both
    // `crop_edit` and pixel-locked full-image edits rather than bloating into 32-bit RGBA PNG.
    let noisy_rgb = image::RgbImage::from_fn(320, 240, |x, y| {
        let h = x
            .wrapping_mul(2_654_435_761)
            .wrapping_add(y.wrapping_mul(2_246_822_519));
        image::Rgb([
            ((h >> 16) & 0xff) as u8,
            ((h >> 8) & 0xff) as u8,
            (h & 0xff) as u8,
        ])
    });
    let mut jpeg_bytes = Vec::new();
    image::codecs::jpeg::JpegEncoder::new_with_quality(&mut jpeg_bytes, 90)
        .encode_image(&noisy_rgb)
        .unwrap();
    let jpeg_id = setup
        .user
        .save_file(self_chat(&setup), "camera.jpg", "image/jpeg", &jpeg_bytes)
        .await
        .unwrap();

    let crop_res = setup
        .call(json!({
            "prompt": "Use image 1 as the clean base image; inside the red box: brighten the jacket.",
            "images": [{"file_id": jpeg_id}],
            "crop_edit": true,
            "edit_boxes": [{"ymin": 250, "xmin": 250, "ymax": 750, "xmax": 750}]
        }))
        .await;
    assert!(crop_res.is_success(), "{}", crop_res.output());
    let crop_out: Value = serde_json::from_str(&crop_res.output()).unwrap();
    assert_eq!(crop_out["file"]["mime"], "image/jpeg");
    assert_eq!(crop_out["file"]["name"], "brighten-the-jacket.jpg");
    let crop_size = crop_out["file"]["size"].as_u64().unwrap() as usize;
    assert!(
        crop_size < jpeg_bytes.len() * 2,
        "edited JPEG ({crop_size} B) should stay near base JPEG size ({} B)",
        jpeg_bytes.len()
    );

    let lock_res = setup
        .call(json!({
            "prompt": "Inside the red box: add sunglasses.",
            "images": [{"file_id": jpeg_id}],
            "edit_boxes": [{"ymin": 200, "xmin": 200, "ymax": 600, "xmax": 600}]
        }))
        .await;
    assert!(lock_res.is_success(), "{}", lock_res.output());
    let lock_out: Value = serde_json::from_str(&lock_res.output()).unwrap();
    assert_eq!(lock_out["file"]["mime"], "image/jpeg");
    assert_eq!(lock_out["file"]["name"], "add-sunglasses.jpg");

    // Transparent and opaque PNG bases must stay lossless PNG.
    let transparent = pattern_image(80, 60);
    let png_id = setup.keep_png("sticker.png", &transparent).await;
    let png_res = setup
        .call(json!({
            "prompt": "Recolor the center.",
            "images": [{"file_id": png_id}],
            "crop_edit": true,
            "edit_boxes": [{"ymin": 250, "xmin": 250, "ymax": 750, "xmax": 750}]
        }))
        .await;
    assert!(png_res.is_success(), "{}", png_res.output());
    let png_out: Value = serde_json::from_str(&png_res.output()).unwrap();
    assert_eq!(png_out["file"]["mime"], "image/png");

    // WebP base must stay WebP.
    let mut webp_bytes = std::io::Cursor::new(Vec::new());
    noisy_rgb
        .write_to(&mut webp_bytes, image::ImageFormat::WebP)
        .unwrap();
    let webp_id = setup
        .user
        .save_file(
            self_chat(&setup),
            "photo.webp",
            "image/webp",
            webp_bytes.get_ref(),
        )
        .await
        .unwrap();
    let webp_res = setup
        .call(json!({
            "prompt": "Inside the red box: warm the colors.",
            "images": [{"file_id": webp_id}],
            "edit_boxes": [{"ymin": 200, "xmin": 200, "ymax": 600, "xmax": 600}]
        }))
        .await;
    assert!(webp_res.is_success(), "{}", webp_res.output());
    let webp_out: Value = serde_json::from_str(&webp_res.output()).unwrap();
    assert_eq!(webp_out["file"]["mime"], "image/webp");
    assert_eq!(webp_out["file"]["name"], "warm-the-colors.webp");
}

fn self_chat(setup: &Setup) -> Uuid {
    setup.chat
}

#[tokio::test]
async fn direct_edit_reports_safety_refusals_without_saving_files() {
    struct RefusingGoogle {
        mode: &'static str,
    }

    #[async_trait]
    impl LlmProvider for RefusingGoogle {
        fn name(&self) -> &str {
            "google"
        }

        fn provider(&self) -> Provider {
            Provider::Custom("google".into())
        }

        fn complete(&self, _request: CompletionRequest) -> CompletionStream {
            unreachable!()
        }

        fn edit_image(&self, _request: ImageEditRequest) -> CompletionStream {
            match self.mode {
                "no_image" => Box::pin(futures::stream::iter([Err(anyhow::anyhow!(
                    "Google returned no image"
                ))])),
                _ => Box::pin(futures::stream::iter([
                    Ok(StreamEvent::ContentDelta(
                        "I cannot modify faces in that way.".into(),
                    )),
                    Ok(StreamEvent::Finished(FinishReason::ContentFilter)),
                ])),
            }
        }
    }

    let setup = Setup::new(solid_image(64, 64, Rgba([0, 0, 0, 255]))).await;
    let base = solid_image(64, 64, Rgba([20, 40, 60, 255]));
    let base_id = setup.keep_png("portrait.png", &base).await;

    for (mode, needle) in [
        ("no_image", "Google returned no image"),
        ("content_filter", "I cannot modify faces in that way"),
    ] {
        let google: Arc<dyn LlmProvider> = Arc::new(RefusingGoogle { mode });
        let services = Services::for_test(
            vec![(Service::Google, google.clone())],
            Arc::new(OpenRouterProvider::new("unused".into())),
        );
        let media = Media {
            user: setup.user.clone(),
            chat: setup.chat,
            services,
            sent: SentPictures::default(),
            voices: Arc::new(NoVoices),
            vision: None,
        };
        let cancel = CancellationToken::new();
        let outcome = run_direct_edit(
            &media,
            DirectImageEdit {
                base_file_id: Some(base_id.clone()),
                guide_attached: false,
                reference_file_id: None,
                reference_sent_place: None,
                reference_user_place: None,
                prompt: "Replace face".into(),
                model: Some("google:gemini-nano-banana-3".into()),
                size: None,
                edit_boxes: Vec::new(),
                edit_polygons: Vec::new(),
                crop_edit: false,
                expand_padding: None,
                name: None,
            },
            &cancel,
        )
        .await
        .expect("refusal classifies into DirectEditOutcome::Failed");

        match outcome {
            DirectEditOutcome::Failed(failure) => {
                assert!(failure.refusal, "expected refusal=true for {mode}");
                assert_eq!(failure.service, "Google AI");
                assert_eq!(failure.model, "google:gemini-nano-banana-3");
                assert!(
                    failure.message.contains(needle),
                    "expected {needle:?} in {:?}",
                    failure.message
                );
            }
            _ => panic!("expected DirectEditOutcome::Failed"),
        }
    }
}

#[tokio::test]
async fn media_prices_merge_openrouter_fal_and_venice_rates() {
    use crate::protocol::{MediaModelPrice, MediaPriceUnit};
    use axum::{extract::Path, routing::get};
    use flashmind::types::{ModelCapabilities, ModelInfo, ModelPricing, llm::ImagePriceUnit};

    struct CatalogProvider {
        name: &'static str,
        models: Vec<ModelInfo>,
    }

    #[async_trait]
    impl LlmProvider for CatalogProvider {
        fn name(&self) -> &str {
            self.name
        }

        fn provider(&self) -> Provider {
            Provider::Custom(self.name.into())
        }

        fn complete(&self, _request: CompletionRequest) -> CompletionStream {
            unreachable!()
        }

        async fn list_models(&self) -> Option<Vec<ModelInfo>> {
            Some(self.models.clone())
        }
    }

    let app = Router::new()
        .route(
            "/videos/models",
            get(|| async {
                Json(json!({
                    "data": [
                        {
                            "id": "google/veo-3.1-fast",
                            "name": "Google: Veo 3.1 Fast",
                            "created": 1_795_000_000,
                            "generate_audio": true,
                            "supported_durations": [4, 8],
                            "supported_frame_images": ["first_frame", "last_frame"],
                            "supported_resolutions": ["720p", "1080p", "4K"],
                            "pricing_skus": {
                                "duration_seconds_with_audio_720p": "0.10",
                                "duration_seconds_with_audio": "0.12",
                                "duration_seconds_with_audio_4k": "0.30"
                            }
                        },
                        {
                            "id": "black-forest-labs/flux-video-upscale",
                            "name": "Black Forest Labs: FLUX Video Upscale V2",
                            "created": 1_799_000_000,
                            "pricing_skus": {}
                        }
                    ]
                }))
            }),
        )
        .route(
            "/images/models",
            get(|| async {
                Json(json!({
                    "data": [
                        {
                            "id": "qwen/qwen-image-3",
                            "name": "Qwen: Qwen-Image-3",
                            "created": 1_785_000_000,
                            "supported_parameters": {
                                "input_references": {"type": "range", "min": 0, "max": 3},
                                "resolution": {"type": "enum", "values": ["1K", "2K"]}
                            }
                        },
                        {
                            "id": "qwen/qwen-image-3-pro",
                            "name": "Qwen: Qwen-Image-3 Pro",
                            "created": 1_786_000_000,
                            "supported_parameters": {
                                "input_references": {"type": "range", "min": 0, "max": 3}
                            }
                        },
                        {
                            "id": "black-forest-labs/flux-3-1-image",
                            "name": "Black Forest Labs: FLUX 3.1",
                            "created": 1_796_000_000,
                            "supported_parameters": {
                                "input_references": {"type": "range", "min": 0, "max": 10, "min_edge": 256, "max_pixels": 16777216},
                                "resolution": {"type": "enum", "values": ["1K", "2K", "4K"]}
                            }
                        },
                        {
                            "id": "google/gemini-nano-banana-3",
                            "name": "Google: Nano Banana 3",
                            "created": 1_797_000_000,
                            "supported_parameters": {
                                "input_references": {"type": "range", "min": 0, "max": 14}
                            }
                        },
                        {
                            "id": "recraft/remove-background",
                            "name": "Recraft: Remove Background",
                            "created": 1_796_500_000,
                            "supported_parameters": {
                                "input_references": {"type": "range", "min": 1, "max": 1}
                            }
                        }
                    ]
                }))
            }),
        )
        .route(
            "/images/models/{author}/{slug}/endpoints",
            get(|Path((author, slug)): Path<(String, String)>| async move {
                let id = format!("{author}/{slug}");
                let pricing = match id.as_str() {
                    "qwen/qwen-image-3" => json!([
                        {"billable": "output_image", "unit": "image", "cost_usd": 0.03, "variant": "1k"},
                        {"billable": "output_image", "unit": "image", "cost_usd": 0.03, "variant": "2k"}
                    ]),
                    "qwen/qwen-image-3-pro" => json!([
                        {"billable": "output_image", "unit": "image", "cost_usd": 0.04, "variant": "1k"},
                        {"billable": "output_image", "unit": "image", "cost_usd": 0.075, "variant": "2k"}
                    ]),
                    "black-forest-labs/flux-3-1-image" => json!([
                        {"billable": "output_image", "unit": "image", "cost_usd": 0.01125, "variant": "low_1k"},
                        {"billable": "output_image", "unit": "image", "cost_usd": 0.0225, "variant": "high_1k"}
                    ]),
                    "recraft/remove-background" => json!([
                        {"billable": "output_image", "unit": "image", "cost_usd": 0.01}
                    ]),
                    _ => json!([
                        {"billable": "output_image", "unit": "token", "cost_usd": 0.00003}
                    ]),
                };
                Json(json!({
                    "id": id,
                    "endpoints": [{"pricing": pricing}]
                }))
            }),
        )
        .route(
            "/api/v1/models",
            get(|axum::extract::Query(query): axum::extract::Query<std::collections::HashMap<String, String>>| async move {
                let all = vec![
                    json!({
                        "id": "flux-3-1-image-fast",
                        "type": "image",
                        "created": 1_780_000_000,
                        "model_spec": {
                            "name": "FLUX 3.1 Fast",
                            "pricing": { "generation": { "usd": 0.01 } },
                            "constraints": {
                                "resolutions": ["1K", "2K"],
                                "widthHeightDivisor": 16
                            }
                        }
                    }),
                    json!({
                        "id": "old-offline-image",
                        "type": "image",
                        "created": 1_779_000_000,
                        "model_spec": {
                            "name": "Old Offline Image",
                            "offline": true,
                            "pricing": { "generation": { "usd": 0.01 } }
                        }
                    }),
                    json!({
                        "id": "wan-3-0-text-to-video",
                        "type": "video",
                        "created": 1_778_000_000,
                        "model_spec": {
                            "name": "Wan 3.0 Text to Video"
                        }
                    }),
                    json!({
                        "id": "wan-3-0-image-to-video",
                        "type": "video",
                        "created": 1_777_000_000,
                        "model_spec": {
                            "name": "Wan 3.0 Image to Video"
                        }
                    }),
                ];
                let kind = query.get("type").map(String::as_str).unwrap_or("text");
                let data: Vec<Value> = all
                    .into_iter()
                    .filter(|item| kind == "all" || item["type"].as_str() == Some(kind))
                    .collect();
                Json(json!({ "data": data }))
            }),
        );

    let listener = tokio::net::TcpListener::bind(("127.0.0.1", 0))
        .await
        .unwrap();
    let url = format!("http://{}", listener.local_addr().unwrap());
    tokio::spawn(async move { axum::serve(listener, app).await });

    let openrouter =
        Arc::new(OpenRouterProvider::new("test-key".into()).with_base_url(url.parse().unwrap()));
    let priced_model =
        |id: &str, categories: Vec<flashmind::types::ModelCategory>, pricing: ModelPricing| {
            ModelInfo {
                id: id.into(),
                name: None,
                context_length: None,
                max_completion_tokens: None,
                capabilities: ModelCapabilities::default(),
                pricing,
                categories,
                created_at: None,
                image: Default::default(),
            }
        };
    let fal = Arc::new(CatalogProvider {
        name: "fal",
        models: vec![
            priced_model(
                "fal-ai/flux-2",
                vec![flashmind::types::ModelCategory::ImageGeneration],
                ModelPricing {
                    image: Some("0.012".parse().unwrap()),
                    image_unit: ImagePriceUnit::Megapixel,
                    ..ModelPricing::default()
                },
            ),
            priced_model(
                "fal-ai/veo3.1/lite",
                vec![flashmind::types::ModelCategory::VideoGeneration],
                ModelPricing {
                    video_second: Some("0.05".parse().unwrap()),
                    ..ModelPricing::default()
                },
            ),
        ],
    });
    let venice_url = format!("{url}/api/v1");
    let venice_inner = flashmind::llm::OpenAiProvider::builder(&venice_url)
        .profile(flashmind::llm::OpenAiCompatProfile::Venice)
        .provider(Provider::Custom("venice".into()))
        .api_key("test-venice-key")
        .build()
        .unwrap();
    let venice: Arc<dyn LlmProvider> = Arc::new(
        crate::tools::media::providers::VeniceMediaProvider::new(
            venice_inner,
            &venice_url,
            "test-venice-key",
        )
        .unwrap(),
    );

    let services = Services::for_test(
        vec![
            (Service::Fal, fal.clone()),
            (Service::Venice, venice.clone()),
        ],
        openrouter.clone(),
    );
    // A video's estimate is its rate for each second asked for.
    let picked = services
        .pick(Some("fal:fal-ai/veo3.1/lite"), Making::Video)
        .unwrap();
    let request = flashmind::types::VideoGenRequest {
        model: picked.model.clone(),
        description: "A lantern".into(),
        resolution: None,
        aspect_ratio: None,
        duration: Some(5),
        generate_audio: None,
        frame_images: Vec::new(),
        input_references: Vec::new(),
        video_references: Vec::new(),
    };
    assert_eq!(
        services.price(&picked, &request).await,
        Some("0.25".parse().unwrap())
    );

    let catalog = services.media_catalog().await.expect("media catalog loads");
    let model_ids: Vec<&str> = catalog.models.iter().map(|m| m.id.as_str()).collect();
    assert_eq!(
        model_ids,
        vec![
            "openrouter:google/gemini-nano-banana-3",
            "openrouter:recraft/remove-background",
            "openrouter:black-forest-labs/flux-3-1-image",
            "openrouter:google/veo-3.1-fast",
            "openrouter:qwen/qwen-image-3-pro",
            "openrouter:qwen/qwen-image-3",
            "venice:flux-3-1-image-fast",
            "venice:wan-3-0-text-to-video",
            "venice:wan-3-0-image-to-video",
            "fal:fal-ai/flux-2",
            "fal:fal-ai/veo3.1/lite",
        ]
    );
    let venice_flux = catalog
        .models
        .iter()
        .find(|m| m.id == "venice:flux-3-1-image-fast")
        .unwrap();
    assert_eq!(venice_flux.label, "FLUX 3.1 Fast");
    let venice_t2v = catalog
        .models
        .iter()
        .find(|m| m.id == "venice:wan-3-0-text-to-video")
        .unwrap();
    assert_eq!(venice_t2v.label, "Wan 3.0 Text to Video");
    assert!(venice_t2v.from_text);
    assert_eq!(
        venice_t2v.from_image_id.as_deref(),
        Some("venice:wan-3-0-image-to-video")
    );
    let venice_i2v = catalog
        .models
        .iter()
        .find(|m| m.id == "venice:wan-3-0-image-to-video")
        .unwrap();
    assert!(!venice_i2v.from_text);
    let remove_bg = catalog
        .models
        .iter()
        .find(|m| m.id == "openrouter:recraft/remove-background")
        .unwrap();
    assert!(!remove_bg.from_text);
    assert_eq!(
        remove_bg.from_image_id.as_deref(),
        Some("openrouter:recraft/remove-background")
    );
    assert_eq!(remove_bg.max_images, 1);
    assert!(remove_bg.resolutions.is_empty());

    let qwen3 = catalog
        .models
        .iter()
        .find(|m| m.id == "openrouter:qwen/qwen-image-3")
        .unwrap();
    assert_eq!(qwen3.resolutions, vec!["1K", "2K"]);
    assert_eq!(qwen3.crop_tiers, vec![1024, 2048]);

    let or_flux = catalog
        .models
        .iter()
        .find(|m| m.id == "openrouter:black-forest-labs/flux-3-1-image")
        .unwrap();
    assert_eq!(or_flux.min_input_edge, Some(256));
    assert_eq!(or_flux.max_input_pixels, Some(16_777_216));
    assert_eq!(or_flux.resolutions, vec!["1K", "2K", "4K"]);

    let venice_fast = catalog
        .models
        .iter()
        .find(|m| m.id == "venice:flux-3-1-image-fast")
        .unwrap();
    assert_eq!(venice_fast.from_image_id, None);

    assert_eq!(
        catalog.prices.as_ref(),
        &[
            MediaModelPrice {
                id: "fal:fal-ai/flux-2".into(),
                usd: 0.012,
                unit: MediaPriceUnit::Megapixel,
            },
            MediaModelPrice {
                id: "fal:fal-ai/veo3.1/lite".into(),
                usd: 0.05,
                unit: MediaPriceUnit::Second,
            },
            MediaModelPrice {
                id: "openrouter:black-forest-labs/flux-3-1-image".into(),
                usd: 0.0225,
                unit: MediaPriceUnit::Image,
            },
            MediaModelPrice {
                id: "openrouter:google/gemini-nano-banana-3".into(),
                usd: 30.0,
                unit: MediaPriceUnit::MillionTokens,
            },
            MediaModelPrice {
                id: "openrouter:google/veo-3.1-fast".into(),
                usd: 0.1,
                unit: MediaPriceUnit::Second,
            },
            MediaModelPrice {
                id: "openrouter:qwen/qwen-image-3".into(),
                usd: 0.03,
                unit: MediaPriceUnit::Image,
            },
            MediaModelPrice {
                id: "openrouter:qwen/qwen-image-3-pro".into(),
                usd: 0.04,
                unit: MediaPriceUnit::Image,
            },
            MediaModelPrice {
                id: "openrouter:recraft/remove-background".into(),
                usd: 0.01,
                unit: MediaPriceUnit::Image,
            },
            MediaModelPrice {
                id: "venice:flux-3-1-image-fast".into(),
                usd: 0.01,
                unit: MediaPriceUnit::Image,
            },
        ]
    );

    // Disabling Venice for images and OpenRouter for video removes only those provider+kind models
    // from both the picker catalog and direct model picking.
    let disabled_services = Services::for_test(
        vec![(Service::Fal, fal), (Service::Venice, venice)],
        openrouter,
    )
    .with_disabled(std::collections::HashSet::from([
        (Service::Venice, crate::protocol::MediaModelKind::Image),
        (Service::OpenRouter, crate::protocol::MediaModelKind::Video),
    ]));
    let filtered = disabled_services
        .media_catalog()
        .await
        .expect("filtered media catalog loads");
    let filtered_ids: Vec<&str> = filtered.models.iter().map(|m| m.id.as_str()).collect();
    assert!(!filtered_ids.contains(&"venice:flux-3-1-image-fast"));
    assert!(filtered_ids.contains(&"venice:wan-3-0-text-to-video"));
    assert!(!filtered_ids.contains(&"openrouter:google/veo-3.1-fast"));
    assert!(filtered_ids.contains(&"openrouter:black-forest-labs/flux-3-1-image"));
    assert!(
        disabled_services
            .pick(Some("venice:flux-3-1-image-fast"), Making::Picture)
            .is_err()
    );
    assert!(
        disabled_services
            .pick(Some("venice:wan-3-0-text-to-video"), Making::Video)
            .is_ok()
    );
}

#[tokio::test]
async fn locked_boxes_downscales_oversized_21mp_reference_while_keeping_full_resolution_output() {
    use jpeg_encoder::{ColorType as JpegColor, Encoder as JpegEnc, SamplingFactor};

    let flux_spec = crate::tools::media::crop::ModelInputSpec::from_model(
        &Provider::OpenRouter,
        "black-forest-labs/flux-3-1-image",
        Some(10),
        None,
    );
    assert_eq!(flux_spec.max_input_pixels, Some(16_777_216));
    let geom_21mp = crate::tools::media::crop::compute_adapted_geometry(4000, 5333, &flux_spec);
    assert!(
        u64::from(geom_21mp.canvas_width) * u64::from(geom_21mp.canvas_height) <= 16_777_216,
        "4000x5333 (21.33 MP) adapts to {}x{} <= 16,777_216 px",
        geom_21mp.canvas_width,
        geom_21mp.canvas_height
    );

    let setup = Setup::new(solid_image(128, 128, Rgba([20, 210, 90, 255]))).await;

    // 640x800 = 512,000 pixels (> 262,144 mock max_pixels limit) exercises full LockedBoxes
    // downscale + native JPEG resolution preservation in < 0.5s.
    let width = 640u32;
    let height = 800u32;
    let rgb = vec![120u8; (width * height * 3) as usize];
    let mut orig_jpeg = Vec::new();
    let mut enc = JpegEnc::new(&mut orig_jpeg, 80);
    enc.set_sampling_factor(SamplingFactor::R_4_2_0);
    enc.encode(&rgb, width as u16, height as u16, JpegColor::Rgb)
        .unwrap();

    let base_id = setup
        .user
        .save_file(setup.chat, "portrait-21mp.jpg", "image/jpeg", &orig_jpeg)
        .await
        .unwrap();

    let result = setup
        .call(json!({
            "prompt": "Remove eye bags inside the marked box",
            "model": "openrouter:black-forest-labs/flux-3-1-image",
            "images": [{"file_id": base_id}],
            "edit_boxes": [{"ymin": 450, "xmin": 450, "ymax": 550, "xmax": 550}]
        }))
        .await;
    assert!(result.is_success(), "{}", result.output());

    let output: Value = serde_json::from_str(&result.output()).unwrap();
    assert_eq!(output["locked_pixels"], true);
    assert_eq!(
        output["edit_boxes"],
        json!([{"ymin": 450, "xmin": 450, "ymax": 550, "xmax": 550}])
    );

    let requests = setup.state.requests.lock().unwrap().clone();
    assert_eq!(requests.len(), 1);
    let sent_ref = requests[0]["input_references"][0]["image_url"]["url"]
        .as_str()
        .expect("input_references[0] data URL");
    let (_, b64) = sent_ref.split_once(";base64,").unwrap();
    let ref_bytes = STANDARD.decode(b64).unwrap();
    let (ref_w, ref_h) = crate::tools::media::crop::dimensions(&ref_bytes).unwrap();
    assert!(
        u64::from(ref_w) * u64::from(ref_h) <= 262_144,
        "expected downscaled reference <= 262,144 px, got {ref_w}x{ref_h}"
    );

    let saved_id = output["file"]["id"].as_str().unwrap();
    let saved_bytes = setup
        .user
        .file_part(saved_id, 0, files::MAX_FILE)
        .await
        .unwrap()
        .unwrap()
        .data;
    let (saved_w, saved_h) = crate::tools::media::crop::dimensions(&saved_bytes).unwrap();
    assert_eq!(
        (saved_w, saved_h),
        (width, height),
        "saved output keeps full native 4000x5333 dimensions"
    );

    // 1-ref square-only model (`max: 1`, `min_edge: 256`, `aspect_ratio: ["1:1"]`, no `resolution`)
    // drops the 2nd guide copy, rewrites `in image 2` -> `in image 1`, upscales + pads `120x80` to a
    // `384x384` square input reference, strips unsupported `size: "4K"`, and unpads back to `120x80`.
    let small_png = encode_png(&solid_image(120, 80, Rgba([40, 60, 90, 255])));
    let guide_png = encode_png(&solid_image(120, 80, Rgba([255, 0, 0, 255])));
    let small_id = setup
        .user
        .save_file(setup.chat, "small-wide.png", "image/png", &small_png)
        .await
        .unwrap();
    let guide_id = setup
        .user
        .save_file(setup.chat, "small-guide.png", "image/png", &guide_png)
        .await
        .unwrap();

    let one_ref_res = setup
        .call(json!({
            "prompt": "Use image 1 as the clean base image and image 2 only as a visual location guide showing colored boxes or highlights.\n- Inside the red box in image 2 [250, 250, 750, 750]: brighten emblem\nKeep everything outside the marked regions identical to image 1.",
            "model": "openrouter:recraft/square-one-ref",
            "size": "4K",
            "images": [{"file_id": small_id}, {"file_id": guide_id}],
            "edit_boxes": [{"ymin": 250, "xmin": 250, "ymax": 750, "xmax": 750}]
        }))
        .await;
    assert!(one_ref_res.is_success(), "{}", one_ref_res.output());

    let one_ref_out: Value = serde_json::from_str(&one_ref_res.output()).unwrap();
    assert!(
        one_ref_out["prompt"]
            .as_str()
            .unwrap()
            .contains("in image 2"),
        "saved transcript prompt preserves original dual-image prompt for future model retries"
    );

    let requests = setup.state.requests.lock().unwrap().clone();
    assert_eq!(requests.len(), 2);
    let second_req = &requests[1];
    assert_eq!(
        second_req["input_references"].as_array().unwrap().len(),
        1,
        "1-reference model receives only 1 adapted input reference"
    );
    assert!(
        second_req.get("resolution").is_none() || second_req["resolution"].is_null(),
        "unsupported resolution parameter is omitted"
    );
    assert_eq!(second_req["aspect_ratio"], "1:1");
    let sent_prompt = second_req["prompt"].as_str().unwrap();
    assert!(
        !sent_prompt.contains("image 2"),
        "sent prompt adapted to 1 image: {sent_prompt}"
    );
    assert!(sent_prompt.contains("in image 1 [250, 250, 750, 750]"));

    let sq_url = second_req["input_references"][0]["image_url"]["url"]
        .as_str()
        .unwrap();
    let (_, sq_b64) = sq_url.split_once(";base64,").unwrap();
    let sq_bytes = STANDARD.decode(sq_b64).unwrap();
    let (sq_w, sq_h) = crate::tools::media::crop::dimensions(&sq_bytes).unwrap();
    assert_eq!(
        (sq_w, sq_h),
        (384, 384),
        "120x80 upscaled to min_edge 256 -> 384x256 -> padded to 384x384 1:1 square"
    );

    let out_id = one_ref_out["file"]["id"].as_str().unwrap();
    let out_bytes = setup
        .user
        .file_part(out_id, 0, files::MAX_FILE)
        .await
        .unwrap()
        .unwrap()
        .data;
    let (out_w, out_h) = crate::tools::media::crop::dimensions(&out_bytes).unwrap();
    assert_eq!(
        (out_w, out_h),
        (120, 80),
        "unpadded and composited back to exact 120x80 base dimensions"
    );
}

#[tokio::test]
async fn direct_edit_captures_google_tokens_and_cost_and_preserves_jpeg_profile() {
    use crate::tools::media::{crop::parse_jpeg_profile, providers::GoogleMediaProvider};
    use jpeg_encoder::{ColorType as JpegColor, Encoder as JpegEnc, SamplingFactor};

    let setup = Setup::new(solid_image(128, 128, Rgba([0, 0, 0, 255]))).await;

    // Build an original 4:2:0 Q74 JPEG with an embedded ICC color profile and EXIF header.
    let mut rgb = Vec::with_capacity(128 * 128 * 3);
    for y in 0..128u32 {
        for x in 0..128u32 {
            rgb.push(((x * 2 + 15) & 0xff) as u8);
            rgb.push(((y * 2 + 35) & 0xff) as u8);
            rgb.push((((x + y) + 60) & 0xff) as u8);
        }
    }
    let icc_bytes = b"DisplayP3-Test-ICC-Profile-Payload";
    let exif_tiff: [u8; 26] = [
        b'I', b'I', 0x2A, 0x00, 0x08, 0x00, 0x00,
        0x00, // Little-endian TIFF header -> IFD0 at 8
        0x01, 0x00, // 1 entry
        0x12, 0x01, 0x03, 0x00, 0x01, 0x00, 0x00, 0x00, 0x01, 0x00, 0x00,
        0x00, // Orientation = 1
        0x00, 0x00, 0x00, 0x00, // Next IFD = 0
    ];
    let mut orig_jpeg = Vec::new();
    let mut enc = JpegEnc::new(&mut orig_jpeg, 74);
    enc.set_sampling_factor(SamplingFactor::R_4_2_0);
    enc.add_icc_profile(icc_bytes).unwrap();
    enc.add_exif_metadata(&exif_tiff).unwrap();
    enc.encode(&rgb, 128, 128, JpegColor::Rgb).unwrap();

    let orig_profile = parse_jpeg_profile(&orig_jpeg).expect("valid original JPEG profile");
    let orig_decoded = image::load_from_memory(&orig_jpeg).unwrap().into_rgba8();
    let base_id = setup
        .user
        .save_file(setup.chat, "wedding.jpg", "image/jpeg", &orig_jpeg)
        .await
        .unwrap();

    // Local Google Gemini `:generateContent` server returning a 128x128 PNG + usageMetadata.
    let edited_png = encode_png(&solid_image(128, 128, Rgba([245, 200, 80, 255])));
    let app = Router::new().route(
        "/v1beta/models/{model_and_action}",
        post(move || {
            let png_b64 = STANDARD.encode(&edited_png);
            async move {
                Json(json!({
                    "candidates": [{
                        "finishReason": "STOP",
                        "content": {
                            "parts": [{
                                "inlineData": {
                                    "mimeType": "image/png",
                                    "data": png_b64,
                                }
                            }]
                        }
                    }],
                    "usageMetadata": {
                        "promptTokenCount": 548,
                        "candidatesTokenCount": 1290,
                        "thoughtsTokenCount": 120,
                        "totalTokenCount": 1958,
                        "candidatesTokensDetails": [
                            { "modality": "IMAGE", "tokenCount": 1290 }
                        ]
                    }
                }))
            }
        }),
    );
    let listener = tokio::net::TcpListener::bind(("127.0.0.1", 0))
        .await
        .unwrap();
    let google_url = format!("http://{}/", listener.local_addr().unwrap());
    tokio::spawn(async move { axum::serve(listener, app).await });

    let google: Arc<dyn LlmProvider> = Arc::new(
        GoogleMediaProvider::new("test-google-key", Some(google_url.parse().unwrap())).unwrap(),
    );
    let services = Services::for_test(
        vec![(Service::Google, google)],
        Arc::new(OpenRouterProvider::new("unused".into())),
    );
    let media = Media {
        user: setup.user.clone(),
        chat: setup.chat,
        services,
        sent: SentPictures::default(),
        voices: Arc::new(NoVoices),
        vision: None,
    };

    let cancel = CancellationToken::new();
    let outcome = run_direct_edit(
        &media,
        DirectImageEdit {
            base_file_id: Some(base_id),
            guide_attached: false,
            reference_file_id: None,
            reference_sent_place: None,
            reference_user_place: None,
            prompt: "Add gold embroidery in center".into(),
            model: Some("google:gemini-nano-banana-3".into()),
            size: None,
            edit_boxes: vec![EditBox {
                ymin: 400,
                xmin: 400,
                ymax: 600,
                xmax: 600,
            }],
            edit_polygons: Vec::new(),
            crop_edit: false,
            expand_padding: None,
            name: None,
        },
        &cancel,
    )
    .await
    .expect("direct edit succeeds");

    let (file, cost_usd, input_tokens, output_tokens, total_tokens, tool_output) = match outcome {
        DirectEditOutcome::Saved {
            file,
            cost_usd,
            input_tokens,
            output_tokens,
            total_tokens,
            tool_output,
            ..
        } => (
            file,
            cost_usd,
            input_tokens,
            output_tokens,
            total_tokens,
            tool_output,
        ),
        _ => panic!("expected DirectEditOutcome::Saved"),
    };

    assert_eq!(file.mime, "image/jpeg");
    assert_eq!(input_tokens, Some(548));
    assert_eq!(output_tokens, Some(1410));
    assert_eq!(total_tokens, Some(1958));
    // 548 * $1.50/M + 120 * $7.50/M + 1290 * $30.00/M = $0.040422
    assert_eq!(cost_usd.as_deref(), Some("0.040422"));
    assert_eq!(tool_output["cost_usd"], "0.040422");
    assert_eq!(tool_output["input_tokens"], 548);
    assert_eq!(tool_output["output_tokens"], 1410);
    assert_eq!(tool_output["total_tokens"], 1958);

    let saved_bytes = setup
        .user
        .file_part(&file.id, 0, files::MAX_FILE)
        .await
        .unwrap()
        .expect("saved JPEG exists")
        .data;
    let saved_profile = parse_jpeg_profile(&saved_bytes).expect("valid saved JPEG profile");

    // Exact quantization tables, 4:2:0 subsampling, and ICC/EXIF metadata segments are preserved!
    assert_eq!(saved_profile.sampling, orig_profile.sampling);
    assert_eq!(saved_profile.luma_qtable, orig_profile.luma_qtable);
    assert_eq!(saved_profile.chroma_qtable, orig_profile.chroma_qtable);
    assert!(
        saved_profile.app_segments.iter().any(|(nr, seg)| *nr == 2
            && seg.starts_with(b"ICC_PROFILE\0")
            && seg.ends_with(icc_bytes)),
        "expected ICC_PROFILE APP2 segment to be preserved"
    );
    assert!(
        saved_profile
            .app_segments
            .iter()
            .any(|(nr, seg)| *nr == 1 && seg.starts_with(b"Exif\0\0")),
        "expected Exif APP1 segment to be preserved"
    );

    let saved_decoded = image::load_from_memory(&saved_bytes).unwrap().into_rgba8();
    let corner_orig = orig_decoded.get_pixel(6, 6).0;
    let corner_saved = saved_decoded.get_pixel(6, 6).0;
    for c in 0..3 {
        assert!(
            corner_orig[c].abs_diff(corner_saved[c]) <= 1,
            "untouched corner channel {c} drifted: {} vs {}",
            corner_orig[c],
            corner_saved[c]
        );
    }
    let center_saved = saved_decoded.get_pixel(64, 64).0;
    assert!(
        center_saved[0] > 220 && center_saved[1] > 180,
        "center box received edit"
    );
}

#[tokio::test]
async fn expand_padding_outpaints_margins_and_preserves_locked_interior_pixels() {
    use crate::tools::media::crop::{ExpandPadding, parse_jpeg_profile};
    use jpeg_encoder::{ColorType as JpegColor, Encoder as JpegEnc, SamplingFactor};

    let outpaint_color = Rgba([30, 190, 240, 255]);
    // Model returns a 120x60 outpainted frame painted cyan across the entire canvas.
    let setup = Setup::new(solid_image(120, 60, outpaint_color)).await;
    let media = Media {
        user: setup.user.clone(),
        chat: setup.chat,
        services: Services::for_test(
            vec![(
                Service::OpenRouter,
                Arc::new(OpenRouterProvider::new("unused".into())),
            )],
            Arc::new(OpenRouterProvider::new("unused".into())),
        ),
        sent: SentPictures::default(),
        voices: Arc::new(NoVoices),
        vision: None,
    };

    let base_png = pattern_image(80, 60);
    let base_png_id = setup.keep_png("landscape.png", &base_png).await;
    let cancel = CancellationToken::new();

    // Validation rejects crop_edit + expand_padding, all-zero margins, and margins > 2000.
    for (bad_padding, bad_crop, expected) in [
        (
            ExpandPadding {
                top: 0,
                right: 250,
                bottom: 0,
                left: 250,
            },
            true,
            "cannot be combined with crop_edit",
        ),
        (
            ExpandPadding {
                top: 0,
                right: 0,
                bottom: 0,
                left: 0,
            },
            false,
            "at least one margin greater than 0",
        ),
        (
            ExpandPadding {
                top: 2001,
                right: 0,
                bottom: 0,
                left: 0,
            },
            false,
            "at most 2000",
        ),
    ] {
        let err = match run_direct_edit(
            &media,
            DirectImageEdit {
                base_file_id: Some(base_png_id.clone()),
                guide_attached: false,
                reference_file_id: None,
                reference_sent_place: None,
                reference_user_place: None,
                prompt: "Extend scene".into(),
                model: None,
                size: None,
                edit_boxes: if bad_crop {
                    vec![EditBox {
                        ymin: 100,
                        xmin: 100,
                        ymax: 500,
                        xmax: 500,
                    }]
                } else {
                    Vec::new()
                },
                edit_polygons: Vec::new(),
                crop_edit: bad_crop,
                expand_padding: Some(bad_padding),
                name: None,
            },
            &cancel,
        )
        .await
        {
            Err(reason) => reason,
            Ok(_) => panic!("expected validation error containing {expected}"),
        };
        assert!(err.contains(expected), "expected {expected:?} in {err:?}");
    }

    // Run end-to-end against Setup's local HTTP OpenRouter `/images` endpoint.
    let live_res = setup
        .call(json!({
            "prompt": "Extend the mountain horizon naturally.",
            "images": [{"file_id": base_png_id}],
            "expand_padding": { "top": 0, "right": 250, "bottom": 0, "left": 250 }
        }))
        .await;
    assert!(live_res.is_success(), "{}", live_res.output());
    let live_out: Value = serde_json::from_str(&live_res.output()).unwrap();
    assert_eq!(live_out["locked_pixels"], true);
    assert_eq!(
        live_out["expand_padding"],
        json!({ "top": 0, "right": 250, "bottom": 0, "left": 250 })
    );

    // Inspect the seeded input canvas sent to the model: 80 + 20 + 20 = 120x60 with non-uniform
    // mirror-reflected blurred edge continuation rather than solid black/white bars.
    {
        let requests = setup.state.requests.lock().unwrap();
        assert_eq!(requests.len(), 1);
        let sent_prompt = requests[0]["prompt"].as_str().unwrap();
        assert!(sent_prompt.contains("Outpaint image 1"));
        assert!(sent_prompt.contains("right, left"));
        let seeded = decode_data_url(
            requests[0]["input_references"][0]["image_url"]["url"]
                .as_str()
                .unwrap(),
        );
        assert_eq!(seeded.dimensions(), (120, 60));
        // Interior of the seeded canvas keeps exact sharp base pixels.
        assert_eq!(seeded.get_pixel(20 + 40, 30), base_png.get_pixel(40, 30));
        // Outer seeded margin reflects/blurs non-black, non-white scene colors.
        let margin_px = seeded.get_pixel(5, 30).0;
        assert!(margin_px != [0, 0, 0, 255] && margin_px != [255, 255, 255, 255]);
    }

    let saved_png = setup
        .read_kept_png(live_out["file"]["id"].as_str().unwrap())
        .await;
    assert_eq!(saved_png.dimensions(), (120, 60));

    // Outer margins (0..20 and 100..120) contain the outpainted cyan pixels.
    for y in 0..60 {
        assert_eq!(*saved_png.get_pixel(4, y), outpaint_color);
        assert_eq!(*saved_png.get_pixel(115, y), outpaint_color);
    }

    // Interior pixels (outside the 2px left/right expanded-edge feather, including y=0 and y=59
    // along the unexpanded top and bottom edges!) stay byte-for-byte identical to `base_png`.
    for y in 0..60 {
        for ix in 2..78 {
            assert_eq!(
                saved_png.get_pixel(20 + ix, y),
                base_png.get_pixel(ix, y),
                "locked interior pixel ({ix}, {y}) changed"
            );
        }
    }

    // Also verify `run_direct_edit` records `locked_pixels` and `expand_padding` in both
    // `tool_arguments` and `tool_output`, and preserves JPEG quantization tables + EXIF/ICC.
    let mut rgb = Vec::with_capacity(64 * 64 * 3);
    for y in 0..64u32 {
        for x in 0..64u32 {
            rgb.push(((x * 3 + 20) & 0xff) as u8);
            rgb.push(((y * 3 + 40) & 0xff) as u8);
            rgb.push((((x + y) * 2 + 50) & 0xff) as u8);
        }
    }
    let icc_tag = b"sRGB-Expand-Test-Profile";
    let mut orig_jpeg = Vec::new();
    let mut enc = JpegEnc::new(&mut orig_jpeg, 78);
    enc.set_sampling_factor(SamplingFactor::R_4_2_0);
    enc.add_icc_profile(icc_tag).unwrap();
    enc.encode(&rgb, 64, 64, JpegColor::Rgb).unwrap();
    let orig_profile = parse_jpeg_profile(&orig_jpeg).unwrap();
    let jpeg_id = setup
        .user
        .save_file(setup.chat, "square.jpg", "image/jpeg", &orig_jpeg)
        .await
        .unwrap();

    *setup.state.reply_patch.lock().unwrap() = solid_image(96, 80, outpaint_color);
    let direct_media = Media {
        user: setup.user.clone(),
        chat: setup.chat,
        services: Services::for_test(
            vec![(
                Service::OpenRouter,
                Arc::new(OpenRouterProvider::new("test-key".into()).with_base_url({
                    // Reuse a tiny inline endpoint returning the 96x80 patch.
                    let patch_png = encode_png(&solid_image(96, 80, outpaint_color));
                    let app = Router::new().route(
                        "/images",
                        post(move || {
                            let b64 = STANDARD.encode(&patch_png);
                            async move {
                                Json(json!({
                                    "data": [{ "b64_json": b64, "media_type": "image/png" }]
                                }))
                            }
                        }),
                    );
                    let listener = tokio::net::TcpListener::bind(("127.0.0.1", 0))
                        .await
                        .unwrap();
                    let u = format!("http://{}", listener.local_addr().unwrap());
                    tokio::spawn(async move { axum::serve(listener, app).await });
                    u.parse().unwrap()
                })),
            )],
            Arc::new(OpenRouterProvider::new("unused".into())),
        ),
        sent: SentPictures::default(),
        voices: Arc::new(NoVoices),
        vision: None,
    };

    let padding = ExpandPadding {
        top: 125,
        right: 250,
        bottom: 125,
        left: 250,
    };
    let outcome = run_direct_edit(
        &direct_media,
        DirectImageEdit {
            base_file_id: Some(jpeg_id),
            guide_attached: false,
            reference_file_id: None,
            reference_sent_place: None,
            reference_user_place: None,
            prompt: "Extend studio backdrop.".into(),
            model: Some("openrouter:google/gemini-nano-banana-3".into()),
            size: None,
            edit_boxes: Vec::new(),
            edit_polygons: Vec::new(),
            crop_edit: false,
            expand_padding: Some(padding),
            name: None,
        },
        &cancel,
    )
    .await
    .expect("direct expand edit succeeds");

    let (file, tool_arguments, tool_output) = match outcome {
        DirectEditOutcome::Saved {
            file,
            tool_arguments,
            tool_output,
            ..
        } => (file, tool_arguments, tool_output),
        _ => panic!("expected DirectEditOutcome::Saved"),
    };
    assert_eq!(file.mime, "image/jpeg");
    assert_eq!(tool_arguments["locked_pixels"], true);
    assert_eq!(tool_arguments["expand_padding"], json!(padding));
    assert_eq!(tool_output["locked_pixels"], true);
    assert_eq!(tool_output["expand_padding"], json!(padding));

    let saved_jpeg = setup
        .user
        .file_part(&file.id, 0, files::MAX_FILE)
        .await
        .unwrap()
        .unwrap()
        .data;
    let saved_profile = parse_jpeg_profile(&saved_jpeg).unwrap();
    assert_eq!((saved_profile.width, saved_profile.height), (96, 80));
    assert_eq!(saved_profile.luma_qtable, orig_profile.luma_qtable);
    assert!(
        saved_profile
            .app_segments
            .iter()
            .any(|(nr, seg)| *nr == 2 && seg.ends_with(icc_tag))
    );
}

#[tokio::test]
async fn polygon_pixel_lock_edits_diamond_interior_and_keeps_bounding_box_corners_untouched() {
    use crate::tools::media::crop::{EditPoint, EditPolygon, validate_edit_polygons};
    use jpeg_encoder::{ColorType as JpegColor, Encoder as JpegEnc, SamplingFactor};

    // Validation bounds: 3..=256 points, <= 16 polygons, 0..=1000 coords, non-zero width & height.
    assert!(
        validate_edit_polygons(&[EditPolygon {
            points: vec![EditPoint { x: 100, y: 100 }, EditPoint { x: 500, y: 500 }]
        }])
        .is_err()
    );
    assert!(
        validate_edit_polygons(&[EditPolygon {
            points: (0..257)
                .map(|i| EditPoint {
                    x: (i % 900) as u16,
                    y: ((i * 7) % 900) as u16
                })
                .collect()
        }])
        .is_err()
    );
    assert!(
        validate_edit_polygons(&[EditPolygon {
            points: vec![
                EditPoint { x: 100, y: 100 },
                EditPoint { x: 1001, y: 500 },
                EditPoint { x: 500, y: 800 },
            ]
        }])
        .is_err()
    );
    assert!(
        validate_edit_polygons(&[EditPolygon {
            points: vec![
                EditPoint { x: 300, y: 100 },
                EditPoint { x: 300, y: 500 },
                EditPoint { x: 300, y: 800 },
            ]
        }])
        .is_err()
    );
    let valid_poly = EditPolygon {
        points: vec![
            EditPoint { x: 500, y: 150 },
            EditPoint { x: 850, y: 500 },
            EditPoint { x: 500, y: 850 },
            EditPoint { x: 150, y: 500 },
        ],
    };
    assert!(validate_edit_polygons(&vec![valid_poly.clone(); 17]).is_err());
    assert!(validate_edit_polygons(std::slice::from_ref(&valid_poly)).is_ok());

    let edited_color = Rgba([10, 230, 180, 255]);
    let setup = Setup::new(solid_image(200, 200, edited_color)).await;
    let base = pattern_image(200, 200);
    let base_id = setup.keep_png("diamond-base.png", &base).await;

    let openrouter = Arc::new(OpenRouterProvider::new("test-key".into()).with_base_url({
        let state = setup.state.clone();
        let app = Router::new()
            .route(
                "/images/models",
                get(|| async { Json(json!({"data": []})) }),
            )
            .route(
                "/images",
                post(
                    |State(state): State<Arc<FakeState>>, Json(body): Json<Value>| async move {
                        state.requests.lock().unwrap().push(body);
                        let png = encode_png(&state.reply_patch.lock().unwrap());
                        Json(json!({
                            "data": [{
                                "b64_json": STANDARD.encode(png),
                                "media_type": "image/png"
                            }]
                        }))
                    },
                ),
            )
            .with_state(state);
        let listener = tokio::net::TcpListener::bind(("127.0.0.1", 0))
            .await
            .unwrap();
        let url = format!("http://{}", listener.local_addr().unwrap());
        tokio::spawn(async move { axum::serve(listener, app).await });
        url.parse().unwrap()
    }));
    let media = Media {
        user: setup.user.clone(),
        chat: setup.chat,
        services: Services::for_test(vec![(Service::OpenRouter, openrouter.clone())], openrouter),
        sent: SentPictures::default(),
        voices: Arc::new(NoVoices),
        vision: None,
    };

    let cancel = CancellationToken::new();
    let outcome = run_direct_edit(
        &media,
        DirectImageEdit {
            base_file_id: Some(base_id),
            guide_attached: false,
            reference_file_id: None,
            reference_sent_place: None,
            reference_user_place: None,
            prompt: "Inside the red lasso: turn the diamond emerald".into(),
            model: Some("openrouter:google/gemini-nano-banana-3".into()),
            size: None,
            edit_boxes: Vec::new(),
            edit_polygons: vec![valid_poly.clone()],
            crop_edit: false,
            expand_padding: None,
            name: None,
        },
        &cancel,
    )
    .await
    .expect("polygon direct edit succeeds");

    let (file, tool_arguments, tool_output) = match outcome {
        DirectEditOutcome::Saved {
            file,
            tool_arguments,
            tool_output,
            ..
        } => (file, tool_arguments, tool_output),
        _ => panic!("expected DirectEditOutcome::Saved"),
    };

    let expected_polys = json!([{
        "points": [
            { "x": 500, "y": 150 },
            { "x": 850, "y": 500 },
            { "x": 500, "y": 850 },
            { "x": 150, "y": 500 }
        ]
    }]);
    assert_eq!(tool_output["locked_pixels"], json!(true));
    assert_eq!(tool_output["edit_polygons"], expected_polys);
    assert_eq!(tool_arguments["edit_polygons"], expected_polys);

    let saved = setup.read_kept_png(&file.id).await;
    assert_eq!(saved.dimensions(), (200, 200));

    // Interior diamond pixels are 100% replaced by edited_color.
    for (ix, iy) in [(100, 100), (100, 55), (145, 100), (100, 145), (55, 100)] {
        assert_eq!(
            *saved.get_pixel(ix, iy),
            edited_color,
            "interior diamond pixel ({ix}, {iy}) must receive the edit"
        );
    }

    // All 4 corners INSIDE the [30..170] x [30..170] bounding box but OUTSIDE the diamond
    // (distance ~41.7 px > pad 8 px + feather 12 px = 20 px) remain 100% untouched!
    for (cx, cy) in [(38, 38), (162, 38), (38, 162), (162, 162)] {
        assert_eq!(
            saved.get_pixel(cx, cy),
            base.get_pixel(cx, cy),
            "bounding-box corner ({cx}, {cy}) outside diamond polygon must stay 100% untouched"
        );
    }

    // Native YCbCr JPEG splicing with polygon pixel-lock also leaves bounding-box corners untouched.
    let mut rgb = Vec::with_capacity(200 * 200 * 3);
    for y in 0..200u32 {
        for x in 0..200u32 {
            rgb.extend_from_slice(&[((x + 20) & 0xff) as u8, ((y + 40) & 0xff) as u8, 80]);
        }
    }
    let mut orig_jpeg = Vec::new();
    let mut enc = JpegEnc::new(&mut orig_jpeg, 88);
    enc.set_sampling_factor(SamplingFactor::R_4_2_0);
    enc.encode(&rgb, 200, 200, JpegColor::Rgb).unwrap();
    let orig_jpeg_decoded = image::load_from_memory(&orig_jpeg).unwrap().into_rgba8();
    let jpeg_id = setup
        .user
        .save_file(setup.chat, "diamond.jpg", "image/jpeg", &orig_jpeg)
        .await
        .unwrap();

    let jpeg_outcome = run_direct_edit(
        &media,
        DirectImageEdit {
            base_file_id: Some(jpeg_id),
            guide_attached: false,
            reference_file_id: None,
            reference_sent_place: None,
            reference_user_place: None,
            prompt: "Turn diamond emerald".into(),
            model: Some("openrouter:google/gemini-nano-banana-3".into()),
            size: None,
            edit_boxes: Vec::new(),
            edit_polygons: vec![valid_poly],
            crop_edit: false,
            expand_padding: None,
            name: None,
        },
        &cancel,
    )
    .await
    .expect("JPEG polygon direct edit succeeds");

    let jpeg_file = match jpeg_outcome {
        DirectEditOutcome::Saved { file, .. } => file,
        _ => panic!("expected saved JPEG"),
    };
    assert_eq!(jpeg_file.mime, "image/jpeg");
    let saved_jpeg_bytes = setup
        .user
        .file_part(&jpeg_file.id, 0, files::MAX_FILE)
        .await
        .unwrap()
        .unwrap()
        .data;
    let saved_jpeg_decoded = image::load_from_memory(&saved_jpeg_bytes)
        .unwrap()
        .into_rgba8();
    assert!(saved_jpeg_decoded.get_pixel(100, 100).0[1] > 200);
    for (cx, cy) in [(36, 36), (164, 36), (36, 164), (164, 164)] {
        assert_eq!(
            saved_jpeg_decoded.get_pixel(cx, cy),
            orig_jpeg_decoded.get_pixel(cx, cy),
            "JPEG bounding-box corner ({cx}, {cy}) outside diamond polygon must stay untouched"
        );
    }
}

#[derive(Clone)]
enum MockVisionReply {
    ToolCall(Value),
    Prose(String),
}

struct MockVisionProvider {
    seen_models: Mutex<Vec<String>>,
    seen_tool_names: Mutex<Vec<Vec<String>>>,
    seen_images: Mutex<usize>,
    reply: Mutex<MockVisionReply>,
}

impl MockVisionProvider {
    fn new(reply: MockVisionReply) -> Self {
        Self {
            seen_models: Mutex::new(Vec::new()),
            seen_tool_names: Mutex::new(Vec::new()),
            seen_images: Mutex::new(0),
            reply: Mutex::new(reply),
        }
    }

    fn set_reply(&self, reply: MockVisionReply) {
        *self.reply.lock().unwrap() = reply;
    }
}

#[async_trait]
impl LlmProvider for MockVisionProvider {
    fn name(&self) -> &str {
        "openrouter"
    }

    fn provider(&self) -> Provider {
        Provider::OpenRouter
    }

    async fn capabilities(
        &self,
        model: &flashmind::types::Model,
    ) -> flashmind::types::ModelCapabilities {
        let is_vision = !model.name().contains("blind");
        flashmind::types::ModelCapabilities {
            tool_calling: true,
            images: is_vision,
            ..Default::default()
        }
    }

    fn complete(&self, request: CompletionRequest) -> CompletionStream {
        self.seen_models
            .lock()
            .unwrap()
            .push(request.model.to_string());
        self.seen_tool_names
            .lock()
            .unwrap()
            .push(request.tools.iter().map(|tool| tool.name.clone()).collect());
        let image_parts = request
            .messages
            .iter()
            .flat_map(|msg| msg.parts.iter().flatten())
            .filter(|part| matches!(part, flashmind::types::ContentPart::Image { .. }))
            .count();
        *self.seen_images.lock().unwrap() += image_parts;

        assert_eq!(request.tools.len(), 1);
        assert_eq!(request.tools[0].name, "report_regions");
        assert_eq!(
            request.tools[0].parameters["additionalProperties"],
            json!(false)
        );

        let reply = self.reply.lock().unwrap().clone();
        match reply {
            MockVisionReply::ToolCall(payload) => Box::pin(futures::stream::iter([
                Ok(StreamEvent::ToolCallStart {
                    index: 0,
                    id: "call-regions".into(),
                    name: "report_regions".into(),
                }),
                Ok(StreamEvent::ToolCallDelta {
                    index: 0,
                    arguments: payload.to_string(),
                }),
                Ok(StreamEvent::Finished(FinishReason::ToolCalls)),
            ])),
            MockVisionReply::Prose(text) => Box::pin(futures::stream::iter([
                Ok(StreamEvent::ContentDelta(text)),
                Ok(StreamEvent::Finished(FinishReason::Stop)),
            ])),
        }
    }
}

#[tokio::test]
async fn shelf_defers_picture_editing_group_while_keeping_image_gen_eager_and_focused() {
    use crate::{
        apps::shelf::{self, Shelf},
        tools::media::{LOCATE, VisionContext},
    };
    use flashmind::{
        core::Conversation,
        types::{ContentPart, Model},
    };

    let setup = Setup::new(solid_image(64, 64, Rgba([0, 0, 0, 255]))).await;
    let vision_provider = Arc::new(MockVisionProvider::new(MockVisionReply::ToolCall(json!({
        "found": false,
        "regions": []
    }))));
    let default_vision: Model = "openrouter:google/gemini-2.5-flash".parse().unwrap();
    let media = Media {
        user: setup.user.clone(),
        chat: setup.chat,
        services: Services::for_test(
            vec![(
                Service::OpenRouter,
                Arc::new(OpenRouterProvider::new("test-key".into())),
            )],
            Arc::new(OpenRouterProvider::new("test-key".into())),
        ),
        sent: SentPictures::default(),
        voices: Arc::new(NoVoices),
        vision: Some(VisionContext {
            provider: vision_provider,
            app: None,
            vision_model: Some(default_vision),
            turn_model: None,
            fallback_models: Vec::new(),
        }),
    };
    let mut registry = ToolRegistry::new();
    register(&mut registry, media, false, Approved::default());

    let gen_tool = registry.get(IMAGE).expect("image_gen registered");
    assert!(
        gen_tool.description().contains("image_edit")
            && gen_tool.description().contains("image_locate"),
        "image_gen description directs editing to image_edit and image_locate"
    );
    let gen_props = gen_tool.parameters()["properties"]
        .as_object()
        .expect("image_gen properties object")
        .clone();
    for kept in [
        "prompt",
        "images",
        "model",
        "aspect_ratio",
        "size",
        "quality",
        "style",
        "output_format",
        "name",
    ] {
        assert!(gen_props.contains_key(kept), "missing {kept} on image_gen");
    }
    for removed in [
        "edit_boxes",
        "edit_polygons",
        "crop_edit",
        "expand_padding",
        "mask",
        "markup",
    ] {
        assert!(
            !gen_props.contains_key(removed),
            "{removed} should be removed from eager image_gen schema"
        );
    }

    let shelf = Shelf::take(
        &mut registry,
        shelf::built_in_groups().collect(),
        &Conversation::new(),
    );
    assert!(
        !registry.get(IMAGE).unwrap().deferred(),
        "image_gen stays eager"
    );
    let locate_tool = registry.get(LOCATE).expect("image_locate registered");
    let edit_tool = registry.get(EDIT).expect("image_edit registered");
    assert!(locate_tool.deferred(), "image_locate is deferred");
    assert!(locate_tool.concurrent(), "image_locate runs concurrently");
    assert!(edit_tool.deferred(), "image_edit is deferred");
    assert_eq!(
        locate_tool.namespace().map(|ns| ns.name.as_str()),
        Some("picture_editing")
    );
    assert_eq!(
        edit_tool.namespace().map(|ns| ns.name.as_str()),
        Some("picture_editing")
    );

    let context = shelf.shelved_context().expect("shelved context exists");
    assert!(
        context.contains("Picture editing (`image_`, 2 tools)"),
        "expected Picture editing group line in: {context}"
    );

    let cancel = CancellationToken::new();
    let search_res = registry
        .get(shelf::NAME)
        .expect("tool_search registered")
        .execute(ToolContext::new(
            "call-search",
            json!({ "query": "select:image_locate,image_edit" }),
            None,
            &cancel,
        ))
        .await
        .unwrap();
    assert!(search_res.is_success());
    let loaded_refs: Vec<&str> = search_res
        .content()
        .iter()
        .filter_map(|part| match part {
            ContentPart::ToolReference { tool_name } => Some(tool_name.as_str()),
            _ => None,
        })
        .collect();
    assert_eq!(loaded_refs, vec!["image_locate", "image_edit"]);
}

#[tokio::test]
async fn image_locate_validates_report_regions_models_and_runs_concurrently() {
    use crate::tools::media::{LOCATE, VisionContext};
    use flashmind::types::Model;

    let setup = Setup::new(solid_image(64, 64, Rgba([0, 0, 0, 255]))).await;
    let base = pattern_image(160, 120);
    let base_id = setup.keep_png("wrist.png", &base).await;

    let mock = Arc::new(MockVisionProvider::new(MockVisionReply::ToolCall(json!({
        "found": true,
        "regions": [{
            "label": "wrist tattoo",
            "ymin": 300,
            "xmin": 400,
            "ymax": 600,
            "xmax": 700,
            "padding_recommended": 20
        }]
    }))));
    let blind_default: Model = "openrouter:vendor/blind-text-only".parse().unwrap();
    let turn_vision: Model = "openrouter:google/gemini-2.5-flash".parse().unwrap();
    let media = Media {
        user: setup.user.clone(),
        chat: setup.chat,
        services: Services::for_test(
            vec![(
                Service::OpenRouter,
                Arc::new(OpenRouterProvider::new("test-key".into())),
            )],
            Arc::new(OpenRouterProvider::new("test-key".into())),
        ),
        sent: setup.sent.clone(),
        voices: Arc::new(NoVoices),
        vision: Some(VisionContext {
            provider: mock.clone(),
            app: None,
            // Non-vision configured model falls back to vision-capable turn_model.
            vision_model: Some(blind_default),
            turn_model: Some(turn_vision),
            fallback_models: Vec::new(),
        }),
    };
    let mut tools = ToolRegistry::new();
    register(&mut tools, media, false, Approved::default());
    let locate = tools.get(LOCATE).expect("image_locate registered").clone();
    let cancel = CancellationToken::new();

    // 1. Default model fallback + valid structured report_regions tool call.
    let ok = locate
        .execute(ToolContext::new(
            "loc-1",
            json!({
                "image": { "file_id": base_id },
                "target": "tattoo on wrist"
            }),
            None,
            &cancel,
        ))
        .await
        .unwrap();
    assert!(ok.is_success(), "{}", ok.output());
    let parsed: Value = serde_json::from_str(&ok.output()).unwrap();
    assert_eq!(parsed["found"], true);
    assert_eq!(parsed["file_id"], base_id);
    assert_eq!(parsed["image"], json!({ "file_id": base_id }));
    assert_eq!(parsed["model"], "google/gemini-2.5-flash");
    assert_eq!(
        parsed["edit_boxes"],
        json!([{ "ymin": 300, "xmin": 400, "ymax": 600, "xmax": 700 }])
    );
    assert_eq!(parsed["regions"][0]["label"], "wrist tattoo");
    assert_eq!(parsed["regions"][0]["padding_recommended"], 20);

    // 2. Concurrent execution across 10 photos in parallel with an explicit model slug.
    let batch = futures::future::join_all((0..10).map(|idx| {
        let locate = locate.clone();
        let base_id = base_id.clone();
        let cancel = cancel.clone();
        async move {
            locate
                .execute(ToolContext::new(
                    &format!("loc-batch-{idx}"),
                    json!({
                        "image": { "file_id": base_id },
                        "target": "tattoo on wrist",
                        "model": "anthropic/claude-sonnet-4.5"
                    }),
                    None,
                    &cancel,
                ))
                .await
                .unwrap()
        }
    }))
    .await;
    assert!(batch.iter().all(ToolResult::is_success));
    assert_eq!(*mock.seen_images.lock().unwrap(), 11);

    // 3. Target absent -> found: false, empty edit_boxes and regions.
    mock.set_reply(MockVisionReply::ToolCall(json!({
        "found": false,
        "regions": []
    })));
    let absent = locate
        .execute(ToolContext::new(
            "loc-absent",
            json!({
                "image": { "file_id": base_id },
                "target": "sunglasses"
            }),
            None,
            &cancel,
        ))
        .await
        .unwrap();
    assert!(absent.is_success(), "{}", absent.output());
    let absent_json: Value = serde_json::from_str(&absent.output()).unwrap();
    assert_eq!(absent_json["found"], false);
    assert_eq!(absent_json["file_id"], base_id);
    assert_eq!(absent_json["edit_boxes"], json!([]));
    assert_eq!(absent_json["regions"], json!([]));

    // 4. Rejects non-vision models, unconfigured providers, prose-only answers, and invalid boxes.
    let non_vision = locate
        .execute(ToolContext::new(
            "loc-blind",
            json!({
                "image": { "file_id": base_id },
                "target": "tattoo",
                "model": "vendor/blind-llm"
            }),
            None,
            &cancel,
        ))
        .await
        .unwrap();
    assert!(!non_vision.is_success());
    assert!(non_vision.output().contains("no vision support"));

    let bad_provider = locate
        .execute(ToolContext::new(
            "loc-unconfigured",
            json!({
                "image": { "file_id": base_id },
                "target": "tattoo",
                "model": "ollama:llava"
            }),
            None,
            &cancel,
        ))
        .await
        .unwrap();
    assert!(!bad_provider.is_success());
    assert!(bad_provider.output().contains("not configured"));

    mock.set_reply(MockVisionReply::Prose(
        r#"{"found":true,"regions":[{"label":"x","ymin":10,"xmin":10,"ymax":50,"xmax":50}]}"#
            .into(),
    ));
    let prose_only = locate
        .execute(ToolContext::new(
            "loc-prose",
            json!({
                "image": { "file_id": base_id },
                "target": "tattoo"
            }),
            None,
            &cancel,
        ))
        .await
        .unwrap();
    assert!(
        !prose_only.is_success(),
        "prose JSON must never be parsed when report_regions was not called"
    );
    assert!(prose_only.output().contains("did not call report_regions"));

    mock.set_reply(MockVisionReply::ToolCall(json!({
        "found": true,
        "regions": [{
            "label": "inverted",
            "ymin": 700,
            "xmin": 200,
            "ymax": 300,
            "xmax": 500
        }]
    })));
    let bad_boxes = locate
        .execute(ToolContext::new(
            "loc-bad-box",
            json!({
                "image": { "file_id": base_id },
                "target": "tattoo"
            }),
            None,
            &cancel,
        ))
        .await
        .unwrap();
    assert!(!bad_boxes.is_success());
    assert!(bad_boxes.output().contains("invalid box coordinates"));
}

#[tokio::test]
async fn image_locate_feeds_image_edit_with_server_guide_overlay_source_files_and_step_projection()
{
    use crate::{
        agent::{
            live::LiveRun,
            steps::{self, CallNotes, Scripted, TurnsByTime},
        },
        protocol::RunEvent,
        store::StepBody,
        tools::{
            media::{LOCATE, VisionContext},
            renamed::for_apps,
        },
    };
    use flashmind::{
        core::{Conversation, ConversationEntry},
        types::{Model, ToolCall},
    };

    let edited_color = Rgba([235, 195, 165, 255]);
    let setup = Setup::new(solid_image(54, 54, edited_color)).await;

    // Keep a photo read from disk (never attached in a user message) with low red values so the
    // server-rendered `#ff3b30` red guide outline stands out unmistakably.
    let base = RgbaImage::from_fn(120, 80, |x, y| {
        Rgba([
            (20 + (x % 40)) as u8,
            (80 + (y % 60)) as u8,
            (130 + ((x + y) % 50)) as u8,
            255,
        ])
    });
    let base_bytes = encode_png(&base);
    let base_size = base_bytes.len() as u64;
    let base_id = setup
        .user
        .save_file(setup.chat, "wrist-photo.png", "image/png", &base_bytes)
        .await
        .unwrap();

    // Run `image_locate` first to obtain `{ image, file_id, edit_boxes }`.
    let mock = Arc::new(MockVisionProvider::new(MockVisionReply::ToolCall(json!({
        "found": true,
        "regions": [{
            "label": "wrist tattoo",
            "ymin": 250,
            "xmin": 250,
            "ymax": 500,
            "xmax": 550
        }]
    }))));
    let vision_model: Model = "openrouter:google/gemini-2.5-flash".parse().unwrap();
    let locate_media = Media {
        user: setup.user.clone(),
        chat: setup.chat,
        services: Services::for_test(
            vec![(
                Service::OpenRouter,
                Arc::new(OpenRouterProvider::new("test-key".into())),
            )],
            Arc::new(OpenRouterProvider::new("test-key".into())),
        ),
        sent: setup.sent.clone(),
        voices: Arc::new(NoVoices),
        vision: Some(VisionContext {
            provider: mock,
            app: None,
            vision_model: Some(vision_model),
            turn_model: None,
            fallback_models: Vec::new(),
        }),
    };
    let mut locate_registry = ToolRegistry::new();
    register(
        &mut locate_registry,
        locate_media,
        false,
        Approved::default(),
    );
    let cancel = CancellationToken::new();
    let located = locate_registry
        .get(LOCATE)
        .unwrap()
        .execute(ToolContext::new(
            "call-locate",
            json!({
                "image": { "file_id": base_id },
                "target": "tattoo on wrist"
            }),
            None,
            &cancel,
        ))
        .await
        .unwrap();
    assert!(located.is_success(), "{}", located.output());
    let located_json: Value = serde_json::from_str(&located.output()).unwrap();

    // 1. Feed `image_locate`'s `image` and `edit_boxes` verbatim into `image_edit` with `crop_edit: true`.
    let clean_prompt = "Remove the tattoo on the wrist, leaving natural skin texture and lighting";
    let crop_args = json!({
        "image": located_json["image"],
        "prompt": clean_prompt,
        "edit_boxes": located_json["edit_boxes"],
        "crop_edit": true,
        "size": "1K"
    });
    let crop_res = setup.call_edit(crop_args.clone()).await;
    assert!(crop_res.is_success(), "{}", crop_res.output());

    {
        let requests = setup.state.requests.lock().unwrap();
        assert_eq!(requests.len(), 1);
        let sent = &requests[0];
        let sent_prompt = sent["prompt"].as_str().unwrap();
        assert!(
            sent_prompt.contains("Use image 1 as the clean base image")
                && sent_prompt.contains("red box in image 2"),
            "server wrapped crop_edit prompt with Set-of-Mark grounding: {sent_prompt}"
        );
        let refs = sent["input_references"].as_array().unwrap();
        assert_eq!(
            refs.len(),
            2,
            "multi-image model receives [crop_base, server_rendered_crop_guide]"
        );
        let crop_base = decode_data_url(refs[0]["image_url"]["url"].as_str().unwrap());
        let crop_guide = decode_data_url(refs[1]["image_url"]["url"].as_str().unwrap());
        assert_eq!(crop_base.dimensions(), (54, 54));
        assert_eq!(crop_guide.dimensions(), (54, 54));

        // Base crop has zero red marker pixels, while guide crop (`image 2`) has `#ff3b30` red outline pixels.
        let is_guide_red = |px: &Rgba<u8>| px.0[0] > 220 && px.0[1] < 90 && px.0[2] < 80;
        assert!(!crop_base.pixels().any(is_guide_red));
        assert!(
            crop_guide.pixels().any(is_guide_red),
            "expected server-rendered #ff3b30 red box outline inside image 2 crop"
        );
    }

    let crop_out: Value = serde_json::from_str(&crop_res.output()).unwrap();
    assert_eq!(
        crop_out["prompt"], clean_prompt,
        "saved prompt stays clean and human-readable"
    );
    assert_eq!(crop_out["sources"], json!([{ "file_id": base_id }]));
    assert_eq!(
        crop_out["source_files"],
        json!([{
            "id": base_id,
            "name": "wrist-photo.png",
            "mime": "image/png",
            "size": base_size,
        }])
    );

    let saved_crop = setup
        .read_kept_png(crop_out["file"]["id"].as_str().unwrap())
        .await;
    for y in 0..80 {
        for x in 0..120 {
            let in_box = (30..66).contains(&x) && (20..40).contains(&y);
            if in_box {
                assert_eq!(*saved_crop.get_pixel(x, y), edited_color);
            } else {
                assert_eq!(
                    saved_crop.get_pixel(x, y),
                    base.get_pixel(x, y),
                    "outside pixel ({x}, {y}) must remain bit-exact"
                );
            }
        }
    }

    // 2. Feed `image_locate` output into `image_edit` with `crop_edit: false` (feathered pixel-lock).
    *setup.state.reply_patch.lock().unwrap() = solid_image(120, 80, edited_color);
    let lock_res = setup
        .call_edit(json!({
            "image": located_json["image"],
            "prompt": clean_prompt,
            "edit_boxes": located_json["edit_boxes"],
            "crop_edit": false
        }))
        .await;
    assert!(lock_res.is_success(), "{}", lock_res.output());

    {
        let requests = setup.state.requests.lock().unwrap();
        assert_eq!(requests.len(), 2);
        let sent = &requests[1];
        let sent_prompt = sent["prompt"].as_str().unwrap();
        assert!(sent_prompt.contains("Inside the red box in image 2 [250, 250, 500, 550]"));
        let refs = sent["input_references"].as_array().unwrap();
        assert_eq!(
            refs.len(),
            2,
            "multi-image model receives [base, server_guide]"
        );
        let guide_img = decode_data_url(refs[1]["image_url"]["url"].as_str().unwrap());
        assert_eq!(guide_img.dimensions(), (120, 80));
        // Top border of box [ymin=250 -> y=20, xmin=250..550 -> x=30..66] is painted `#ff3b30`.
        assert_eq!(*guide_img.get_pixel(45, 20), Rgba([0xff, 0x3b, 0x30, 0xff]));
        // Far corner of guide copy matches clean base pixel.
        assert_eq!(guide_img.get_pixel(5, 5), base.get_pixel(5, 5));
    }

    let lock_out: Value = serde_json::from_str(&lock_res.output()).unwrap();
    assert_eq!(lock_out["prompt"], clean_prompt);
    assert_eq!(lock_out["locked_pixels"], true);
    assert_eq!(lock_out["source_files"][0]["id"], base_id);
    let saved_lock = setup
        .read_kept_png(lock_out["file"]["id"].as_str().unwrap())
        .await;
    assert_eq!(*saved_lock.get_pixel(48, 30), edited_color);
    // Far pixels beyond pad (8px) + feather (12px) = 20px from box [30..66, 20..40] stay bit-exact.
    assert_eq!(saved_lock.get_pixel(4, 4), base.get_pixel(4, 4));
    assert_eq!(saved_lock.get_pixel(115, 75), base.get_pixel(115, 75));

    // 3. Single-image model (`recraft/square-one-ref`, max_images = 1) automatically omits `image 2`
    // and rewrites the prompt to `image 1`.
    *setup.state.reply_patch.lock().unwrap() = solid_image(384, 384, edited_color);
    let single_res = setup
        .call_edit(json!({
            "image": { "file_id": base_id },
            "prompt": clean_prompt,
            "model": "openrouter:recraft/square-one-ref",
            "edit_boxes": located_json["edit_boxes"]
        }))
        .await;
    assert!(single_res.is_success(), "{}", single_res.output());
    {
        let requests = setup.state.requests.lock().unwrap();
        assert_eq!(requests.len(), 3);
        let sent = &requests[2];
        assert_eq!(sent["input_references"].as_array().unwrap().len(), 1);
        let sent_prompt = sent["prompt"].as_str().unwrap();
        assert!(!sent_prompt.contains("image 2"), "{sent_prompt}");
        assert!(sent_prompt.contains("in image 1 [250, 250, 500, 550]"));
    }

    // 4. Wire compatibility: Conversation keeps `image_edit` for the LLM while `steps::steps`,
    // `LiveRun::tool_started`, and `renamed::for_apps` project it as `image_gen` with `images`.
    let mut conv = Conversation::new();
    conv.add(ConversationEntry::user("Remove the wrist tattoo"));
    conv.add(ConversationEntry::assistant_with_tool_calls(
        "",
        vec![
            ToolCall {
                id: "call-edit-1".into(),
                name: EDIT.into(),
                arguments: crop_args.clone(),
            },
            ToolCall {
                id: "call-js-1".into(),
                name: "js".into(),
                arguments: json!({ "code": "image_edit(...)" }),
            },
        ],
        None,
    ));
    conv.add(ConversationEntry::tool("call-edit-1", crop_res.output()));
    conv.add(ConversationEntry::tool("call-js-1", "done"));

    let mut notes = CallNotes::default();
    notes.scripted.insert(
        "call-js-1".into(),
        vec![Scripted {
            call: ToolCall {
                id: "scripted-edit-1".into(),
                name: EDIT.into(),
                arguments: json!({
                    "image": { "file_id": base_id },
                    "reference_image": { "attached": 1 },
                    "prompt": clean_prompt
                }),
            },
            output: crop_res.output(),
        }],
    );

    let projected = steps::steps(conv.entries(), None, &notes, &TurnsByTime::new());
    let tool_steps: Vec<(&str, &str)> = projected
        .steps
        .iter()
        .filter_map(|step| match &step.body {
            StepBody::Tool {
                name,
                call_id,
                arguments,
                ..
            } if call_id == "call-edit-1" || call_id == "scripted-edit-1" => {
                Some((name.as_str(), arguments.as_str()))
            }
            _ => None,
        })
        .collect();
    assert_eq!(tool_steps.len(), 2);
    assert_eq!(tool_steps[0].0, IMAGE);
    let projected_args_0: Value = serde_json::from_str(tool_steps[0].1).unwrap();
    assert_eq!(projected_args_0["images"], json!([{ "file_id": base_id }]));
    assert_eq!(tool_steps[1].0, IMAGE);
    let projected_args_1: Value = serde_json::from_str(tool_steps[1].1).unwrap();
    assert_eq!(
        projected_args_1["images"],
        json!([{ "file_id": base_id }, { "attached": 1 }])
    );
    assert!(!steps::leaves_output(EDIT, "Editing a picture…"));

    let live = LiveRun::new(CancellationToken::new());
    live.tool_started(
        EDIT.into(),
        "live-edit-1".into(),
        "Editing a picture…".into(),
        &crop_args,
    );
    live.push(RunEvent::ToolResult {
        name: EDIT.into(),
        call_id: "live-edit-1".into(),
        output: crop_res.output(),
        success: true,
    });
    let streamed: Vec<RunEvent> = live
        .subscribe(0)
        .backlog
        .into_iter()
        .map(|ev| for_apps(ev.event))
        .collect();
    assert!(matches!(
        &streamed[0],
        RunEvent::ToolStarted { name, .. } if name == IMAGE
    ));
    match &streamed[1] {
        RunEvent::ToolArguments { arguments, .. } => {
            let live_args: Value = serde_json::from_str(arguments).unwrap();
            assert_eq!(live_args["images"], json!([{ "file_id": base_id }]));
        }
        other => panic!("expected ToolArguments, got {other:?}"),
    }
    assert!(matches!(
        &streamed[2],
        RunEvent::ToolResult { name, .. } if name == IMAGE
    ));
}
