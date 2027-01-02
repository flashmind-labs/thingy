//! `image_gen` crop editing and pixel-lock invariants over a local HTTP image endpoint.

use super::*;
use crate::{
    account::user::UserKey,
    apps::permissions::ApprovalPayload,
    store::{TestDb, test_chat, test_turn},
    tools::media::services::Service,
};
use crate::{
    apps::permissions::{Asked, Asker, Card, CardAnswer},
    protocol::Approval,
    tools::shell::command_secrets::AllowFor,
};
use axum::{
    Json, Router,
    extract::State,
    routing::{get, post},
};
use base64::{Engine, engine::general_purpose::STANDARD};
use flashmind::types::ToolCall;
use flashmind::{
    llm::OpenRouterProvider,
    types::{
        CompletionRequest, CompletionStream, FinishReason, LlmProvider, ModelCategory, ModelInfo,
        Provider, StreamEvent, llm::VideoModelCapabilities,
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
    _fal: Arc<FakeFal>,
    tools: ToolRegistry,
    approved: Approved,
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
        let approved = Approved::default();
        register(&mut tools, media, true, approved.clone());

        Self {
            approved,
            _db: db,
            user,
            chat,
            sent,
            state,
            _fal: fal,
            tools,
        }
    }

    /// Says yes to the card of call `id`.
    fn allow(&self, tool: &str, id: &str, args: &Value) {
        let call = ToolCall {
            id: id.to_owned(),
            name: tool.to_owned(),
            arguments: args.clone(),
        };
        self.approved.add(call, AllowFor::Once, None);
    }

    async fn call(&self, args: Value) -> ToolResult {
        self.allow(IMAGE, "call-img", &args);
        let cancel = CancellationToken::new();
        let ctx = ToolContext::new("call-img", args, None, &cancel);
        self.tools.get(IMAGE).unwrap().execute(ctx).await.unwrap()
    }

    async fn call_edit(&self, args: Value) -> ToolResult {
        self.allow(EDIT, "call-edit", &args);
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

fn decode_data_url(url: &str) -> RgbaImage {
    let encoded = url
        .strip_prefix("data:image/png;base64,")
        .expect("PNG data URL");
    let bytes = STANDARD.decode(encoded).unwrap();
    image::load_from_memory(&bytes).unwrap().into_rgba8()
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
    register(&mut registry, media, true, Approved::default());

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
    register(&mut tools, media, true, Approved::default());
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
        json!([{ "ymin": 280, "xmin": 380, "ymax": 620, "xmax": 720 }])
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
        true,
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

#[tokio::test]
async fn catalog_keeps_one_row_per_model_and_says_which_take_references() {
    // Nothing listens there, so only the fake catalogs are read.
    let openrouter = Arc::new(
        OpenRouterProvider::new("test-key".into())
            .with_base_url("http://127.0.0.1:9".parse().unwrap()),
    );
    let services = Services::for_test(
        vec![
            (Service::Fal, Arc::new(FakeCatalog)),
            (Service::Kling, Arc::new(FakeCatalog)),
        ],
        openrouter,
    );
    let catalog = services.media_catalog().await.unwrap();

    let offered: Vec<_> = catalog
        .models
        .iter()
        .filter(|model| model.from_text && model.id.starts_with("fal:"))
        .map(|model| {
            (
                model.label.as_str(),
                model.from_image_id.as_deref(),
                model.reference_id.as_deref(),
            )
        })
        .collect();
    assert_eq!(
        offered,
        [
            ("Kling Image (o3)", None, None),
            ("Kling Image (v3)", None, None),
            (
                "Kling 4.5 Preview",
                Some("fal:kling/v4.5-preview/image-to-video"),
                Some("fal:kling/v4.5-preview/reference-to-video"),
            ),
            ("Kling Image V4", Some("fal:kling/v4/image-to-image"), None,),
        ]
    );

    let kling = |id: &str| {
        let model = catalog.models.iter().find(|model| model.id == id).unwrap();
        (
            model.reference_id.is_some(),
            model.uses_first_frame,
            model.max_images,
        )
    };
    assert_eq!(kling("kling:kling-4.0"), (true, false, 7));
    assert_eq!(kling("kling:kling-2.6"), (false, true, 1));

    // The card names the endpoint that takes what the call sends.
    let db = TestDb::new().await.unwrap();
    let store = db.store().await.unwrap();
    let chat = test_chat("video-route");
    test_turn(&store, &UserKey::for_test("alice"), chat, "hi", 1000)
        .await
        .unwrap();
    let user = User::for_test(store, "alice");
    let voice = user
        .save_file(chat, "voice.mp3", "audio/mpeg", b"ID3")
        .await
        .unwrap();
    let sent = SentPictures::default();
    let picture = encode_png(&solid_image(8, 8, Rgba([1, 2, 3, 255])));
    sent.sent(&[format!(
        "data:image/png;base64,{}",
        STANDARD.encode(picture)
    )]);
    let media = Media {
        user,
        chat,
        services,
        sent,
        voices: Arc::new(NoVoices),
        vision: None,
    };
    let mut tools = ToolRegistry::new();
    register(&mut tools, media, true, Approved::default());
    let cancel = CancellationToken::new();

    for (args, endpoint) in [
        (json!({}), "kling/v4.5-preview/text-to-video"),
        (
            json!({"first_frame": {"attached": 1}}),
            "kling/v4.5-preview/image-to-video",
        ),
        (
            json!({"references": [{"attached": 1}]}),
            "kling/v4.5-preview/reference-to-video",
        ),
        (
            json!({"audio": [voice]}),
            "kling/v4.5-preview/reference-to-video",
        ),
    ] {
        let mut args = args;
        args["prompt"] = json!("a lantern");
        args["model"] = json!("fal:kling/v4.5-preview/text-to-video");
        let ctx = ToolContext::new("call-video", args, None, &cancel);
        let asked = tools.get(VIDEO).unwrap().execute(ctx).await.unwrap();
        let card = &asked
            .payload()
            .expect("a card")
            .as_any()
            .downcast_ref::<ApprovalPayload>()
            .expect("an approval card")
            .approval;
        let model = card.fields.iter().find(|field| field.label == "Model");
        assert_eq!(model.unwrap().value, format!("{endpoint} on fal"));
    }
}

/// The endpoints fal and Kling list, by what each takes.
struct FakeCatalog;

#[async_trait]
impl LlmProvider for FakeCatalog {
    fn name(&self) -> &str {
        "catalog"
    }

    fn provider(&self) -> Provider {
        Provider::Custom("catalog".into())
    }

    fn complete(&self, _request: CompletionRequest) -> CompletionStream {
        unreachable!("only the catalog is read")
    }

    async fn video_capabilities(&self, model: &str) -> Option<VideoModelCapabilities> {
        let input = model.strip_prefix("kling/v4.5-preview/")?;

        Some(VideoModelCapabilities {
            first_frame: Some(input == "image-to-video"),
            reference_images: Some(input == "reference-to-video"),
            max_reference_images: None,
            audio_references: Some(input == "reference-to-video"),
        })
    }

    async fn list_models(&self) -> Option<Vec<ModelInfo>> {
        use ModelCategory::{ImageEditing, ImageGeneration, ImageToVideo, VideoGeneration};
        let model = |id: &str, name: &str, categories: &[ModelCategory]| ModelInfo {
            id: id.into(),
            name: Some(name.into()),
            created_at: None,
            context_length: None,
            max_completion_tokens: None,
            capabilities: Default::default(),
            categories: categories.to_vec(),
            pricing: Default::default(),
            image: Default::default(),
            video: VideoModelCapabilities {
                reference_images: Some(id != "kling-2.6"),
                max_reference_images: Some(7),
                ..Default::default()
            },
        };
        let pictured: &[ModelCategory] = &[ImageToVideo, VideoGeneration];

        Some(vec![
            model(
                "kling/v4.5-preview/text-to-video",
                "Kling 4.5 Preview Text to Video",
                &[VideoGeneration],
            ),
            model(
                "kling/v4.5-preview/image-to-video",
                "Kling 4.5 Preview Image to Video",
                pictured,
            ),
            model(
                "kling/v4.5-preview/reference-to-video",
                "Kling 4.5 Preview Reference to Video",
                pictured,
            ),
            model(
                "kling/v4/text-to-image",
                "Kling Image V4 Text to Image",
                &[ImageGeneration],
            ),
            model(
                "kling/v4/image-to-image",
                "Kling Image V4 Image to Image",
                &[ImageEditing],
            ),
            model(
                "fal-ai/kling-image/v3/text-to-image",
                "Kling Image",
                &[ImageGeneration],
            ),
            model(
                "fal-ai/kling-image/o3/text-to-image",
                "Kling Image",
                &[ImageGeneration],
            ),
            model("kling-4.0", "Kling 4.0", pictured),
            model("kling-2.6", "Kling 2.6", pictured),
        ])
    }
}

struct Yes;

#[async_trait]
impl Asker for Yes {
    async fn ask(
        &self,
        _call_id: &str,
        _tool: &str,
        _approval: Approval,
        _cancel: &CancellationToken,
    ) -> Asked {
        Asked::Allowed(AllowFor::Once)
    }

    async fn answer(&self, _call_id: &str, _card: Card, _cancel: &CancellationToken) -> CardAnswer {
        unreachable!("the media tools only ask")
    }
}

#[tokio::test]
async fn a_billed_picture_waits_for_the_users_yes_and_a_grok_plan_one_does_not() {
    let setup = Setup::new(solid_image(8, 8, Rgba([0, 0, 0, 255]))).await;
    let card = setup
        .tools
        .get(IMAGE)
        .unwrap()
        .execute(ToolContext::new(
            "call-img",
            json!({ "prompt": "A duel" }),
            None,
            &CancellationToken::new(),
        ))
        .await
        .unwrap();
    assert!(card.is_interrupt());
    assert!(setup.state.requests.lock().unwrap().is_empty());

    let cancel = CancellationToken::new();
    let spoken = setup.tools.get("audio_gen").unwrap();
    let card = spoken
        .execute(ToolContext::new(
            "call-audio",
            json!({ "text": "Hello" }),
            None,
            &cancel,
        ))
        .await
        .unwrap();
    assert!(card.is_interrupt());

    // An agent's copy waits for the answer instead.
    let asking = crate::tools::media::asking(
        setup.tools.get(IMAGE).unwrap().clone(),
        setup.approved.clone(),
        Arc::new(Yes),
    );
    let made = asking
        .execute(ToolContext::new(
            "call-agent",
            json!({ "prompt": "A duel" }),
            None,
            &CancellationToken::new(),
        ))
        .await
        .unwrap();
    assert!(made.is_success(), "{}", made.output());
    assert_eq!(setup.state.requests.lock().unwrap().len(), 1);

    let services = Services::for_test(
        vec![(Service::Grok, setup._fal.clone())],
        Arc::new(OpenRouterProvider::new("test-key".into())),
    );
    let mut tools = ToolRegistry::new();
    let media = Media {
        user: setup.user.clone(),
        chat: setup.chat,
        services,
        sent: setup.sent.clone(),
        voices: Arc::new(NoVoices),
        vision: None,
    };
    register(&mut tools, media, false, Approved::default());
    // Nobody watches: the plan's pictures stay, and nothing that bills.
    assert!(tools.get("audio_gen").is_none() && tools.get("video_gen").is_none());
    let base = setup
        .keep_png("base.png", &solid_image(64, 64, Rgba([0, 0, 0, 255])))
        .await;
    let edited = tools
        .get(EDIT)
        .unwrap()
        .execute(ToolContext::new(
            "call-edit",
            json!({ "image": { "file_id": base }, "prompt": "Make it blue" }),
            None,
            &CancellationToken::new(),
        ))
        .await
        .unwrap();
    assert!(
        !edited.is_interrupt() && edited.is_success(),
        "{}",
        edited.output()
    );
}
