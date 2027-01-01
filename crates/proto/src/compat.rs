//! Keeps the server reading what the apps already out there send.
//!
//! `tests/wire/named/` holds, for every request, the msgpack (with field
//! names, as the apps send it) of sample values of the request. The test
//! checks that each still decodes, so a request only gains fields that
//! default. Replies are not frozen: a reader skips fields it does not know,
//! so a reply only must not lose or rename a field. Fixtures are
//! append-only: run with `THINGY_WIRE_BLESS=1` to write the ones a new request
//! lacks. It never overwrites a fixture.

use crate::{http, link::LinkOffer, requests::each_request, *};
use iroh::SecretKey;
use serde::Serialize;
use std::{
    collections::{BTreeMap, BTreeSet},
    env, fs,
    path::{Path, PathBuf},
    time::{Duration, SystemTime, UNIX_EPOCH},
};
use uuid::Uuid;

/// Values that cover a type's wire shapes: every variant of an enum, and
/// every sample of each field somewhere.
pub(crate) trait Sample: Sized {
    /// Values covering the type's shapes; never empty.
    fn samples() -> Vec<Self>;
}

pub(crate) trait Visit {
    fn request<R: Rpc + Sample, T: Serialize + Sample>(&mut self);
}

/// The `k`th sample of `T`, wrapping around; sets `more` while `T` has
/// samples past `k`.
pub(crate) fn pick<T: Sample>(k: usize, more: &mut bool) -> T {
    let mut samples = T::samples();
    assert!(!samples.is_empty(), "a type with no samples");

    if k + 1 < samples.len() {
        *more = true;
    }

    let i = k % samples.len();
    samples.swap_remove(i)
}

/// Pushes onto `out` values of the struct or variant `ctor` until each field
/// has taken every one of its samples.
macro_rules! sample_each {
    ($out:ident, [$($ctor:tt)+] { $($field:ident),* }) => {{
        for k in 0usize.. {
            let _ = k;
            #[allow(unused_mut)]
            let mut more = false;
            $out.push($($ctor)+ { $($field: $crate::compat::pick(k, &mut more)),* });

            if !more {
                break;
            }
        }
    }};
}

/// `Sample` for a plain struct, listing all its fields.
macro_rules! sample_struct {
    ($name:ident { $($field:ident),* $(,)? }) => {
        impl $crate::compat::Sample for $name {
            fn samples() -> Vec<Self> {
                let mut out = Vec::new();
                sample_each!(out, [$name] { $($field),* });
                out
            }
        }
    };
}

macro_rules! sample_values {
    ($($ty:ty => [$($value:expr),+ $(,)?])*) => {$(
        impl Sample for $ty {
            fn samples() -> Vec<Self> {
                vec![$($value),+]
            }
        }
    )*};
}

sample_values! {
    RoutineThread => [RoutineThread::Fresh, RoutineThread::Existing { chat: Uuid::nil() }]
    BTreeMap<String, String> => [BTreeMap::from([("topic".to_owned(), "note".to_owned())])]
    BotMemoryEdit => [BotMemoryEdit { previous: BTreeMap::new(), notes: BTreeMap::new() }]
    () => [()]
    bool => [true, false]
    u8 => [7]
    u16 => [500]
    u32 => [42]
    u64 => [70_000]
    i32 => [-2]
    i64 => [1_760_000_000_000]
    f64 => [1.5]
    String => ["text".to_owned()]
    serde_bytes::ByteBuf => [serde_bytes::ByteBuf::from(b"$ ls\r\n\x1b[32mok\x1b[0m".to_vec())]
    AgentSlug => [AgentSlug::from("text")]
    ModelId => [ModelId::from("text")]
    FlshModel => ["openrouter:vendor/model".parse().expect("a valid model")]
    ListenerWatch => [ListenerWatch::Connected {}, ListenerWatch::Message { text: "text".to_owned() },
        ListenerWatch::Ended { why: "text".to_owned() }]
    ListenerState => [ListenerState::Off, ListenerState::RoutineOff, ListenerState::Connecting,
        ListenerState::Connected, ListenerState::Retrying, ListenerState::NeedsUser, ListenerState::Unknown]
    CreditScope => [CreditScope::Account, CreditScope::ApiKey, CreditScope::Budget, CreditScope::Unknown]
    LiveEngine => [LiveEngine::ElevenLabs, LiveEngine::OpenaiRealtime, LiveEngine::Unknown]
    LiveSource => [LiveSource::Screen, LiveSource::Camera, LiveSource::Unknown]
    MentionKind => [MentionKind::Person, MentionKind::App, MentionKind::Chat, MentionKind::Routine,
        MentionKind::Skill, MentionKind::Picture, MentionKind::Model,
        MentionKind::Unknown]
    Speaker => [Speaker::User, Speaker::Assistant]
    ShareState => [ShareState::Open, ShareState::Bound, ShareState::Delivered,
        ShareState::Cancelled, ShareState::Expired, ShareState::Unknown]
    IncomingState => [IncomingState::Waiting, IncomingState::Ready,
        IncomingState::Unavailable, IncomingState::Added, IncomingState::Unknown]
    IncomingRefusal => [IncomingRefusal::Unavailable, IncomingRefusal::TooLong,
        IncomingRefusal::TooComplex, IncomingRefusal::NoText, IncomingRefusal::Unknown]
    AddressProblem => [AddressProblem::Missing, AddressProblem::NotHttps,
        AddressProblem::PublishAgain, AddressProblem::Unknown]
    ModelUse => [ModelUse::Chat, ModelUse::Voice, ModelUse::Unknown]
    WebhookCallOutcome => [WebhookCallOutcome::Accepted, WebhookCallOutcome::BadSignature, WebhookCallOutcome::Unknown]
    WebhookPost => [WebhookPost::NewChat, WebhookPost::SameChat, WebhookPost::Unknown]
    RecallSensitivity => [
        RecallSensitivity::Off,
        RecallSensitivity::Strict,
        RecallSensitivity::Balanced,
        RecallSensitivity::Broad,
        RecallSensitivity::Unknown,
    ]
    AgentName => [AgentName::ChatTurn, AgentName::MemoryKeeper, AgentName::Unknown]
    UsageGroup => [UsageGroup::Agent, UsageGroup::Model, UsageGroup::Provider, UsageGroup::Chat]
    UsageSubject => [
        UsageSubject::Agent { agent: Some(AgentName::ChatTurn), job: None },
        UsageSubject::Agent { agent: None, job: Some(ModelUse::Chat) },
        UsageSubject::Model { model: "vendor/model".to_owned() },
        UsageSubject::Provider { provider: Some("Provider".to_owned()) },
        UsageSubject::Chat { id: Some(Uuid::nil()), title: Some("Title".to_owned()) },
        UsageSubject::Rest { count: 3 }
    ]
    AgentAction => [AgentAction::MemoryAdded, AgentAction::ChatTitled, AgentAction::Unknown]
    ModelProviderAuth => [ModelProviderAuth::ChatGpt, ModelProviderAuth::OpenRouter, ModelProviderAuth::Grok, ModelProviderAuth::Unknown]
    OpenRouterAuthSource => [OpenRouterAuthSource::None, OpenRouterAuthSource::Oauth, OpenRouterAuthSource::Config, OpenRouterAuthSource::Unknown]
    SharedUse => [SharedUse::WebSearch, SharedUse::Decisions, SharedUse::ChatModels, SharedUse::Unknown]
    ServerServiceKey => [ServerServiceKey::Firecrawl, ServerServiceKey::ElevenLabs, ServerServiceKey::Mistral, ServerServiceKey::OpenAi, ServerServiceKey::Fal, ServerServiceKey::Meshy, ServerServiceKey::Xai, ServerServiceKey::Unknown]
    RayfishNetworkState => [RayfishNetworkState::Connected, RayfishNetworkState::Connecting,
        RayfishNetworkState::WaitingForApproval, RayfishNetworkState::Unknown]
    RayfishMachineState => [RayfishMachineState::Connected, RayfishMachineState::Idle,
        RayfishMachineState::Offline, RayfishMachineState::Unknown]
    TailscaleStatus => [TailscaleStatus::SignedOut, TailscaleStatus::SigningIn,
        TailscaleStatus::WaitingForApproval, TailscaleStatus::Connecting, TailscaleStatus::Connected,
        TailscaleStatus::Expired, TailscaleStatus::Unknown]
    VoiceJob => [VoiceJob::Input, VoiceJob::Speech, VoiceJob::Unknown]
    VoiceModelBlock => [VoiceModelBlock::Privacy, VoiceModelBlock::Key, VoiceModelBlock::Unknown]
    ServerKeySource => [ServerKeySource::None, ServerKeySource::Saved, ServerKeySource::Config, ServerKeySource::Unknown]
    MediaModelKind => [MediaModelKind::Image, MediaModelKind::Video, MediaModelKind::Unknown]
    MediaPriceUnit => [
        MediaPriceUnit::Image,
        MediaPriceUnit::Megapixel,
        MediaPriceUnit::Second,
        MediaPriceUnit::MillionTokens,
        MediaPriceUnit::Unknown,
    ]
    MemoryBackendKind => [MemoryBackendKind::Native, MemoryBackendKind::Honcho, MemoryBackendKind::Unknown]
    PortableMemoryScope => [
        PortableMemoryScope::User,
        PortableMemoryScope::Machine { id: "machine-id".to_owned(), name: Some("build-box".to_owned()) },
        PortableMemoryScope::Project { name: "project".to_owned() },
        PortableMemoryScope::Account { app: "github".to_owned() },
    ]
    ImprovementStatus => [ImprovementStatus::Queued, ImprovementStatus::Running, ImprovementStatus::Pausing,
        ImprovementStatus::Paused, ImprovementStatus::Completed, ImprovementStatus::Failed, ImprovementStatus::Unknown]
    ProfileSection => [
        ProfileSection::About,
        ProfileSection::Likes,
        ProfileSection::Dislikes,
        ProfileSection::Preferences,
        ProfileSection::CurrentLocation,
        ProfileSection::PlacesVisited,
        ProfileSection::Work,
        ProfileSection::Routines,
        ProfileSection::Unknown,
    ]
    DashboardFormat => [DashboardFormat::Openui, DashboardFormat::Html, DashboardFormat::Unknown]
    ProfileSource => [ProfileSource::User, ProfileSource::Curated, ProfileSource::Memory, ProfileSource::Unknown]
    MailApp => [MailApp::Gmail, MailApp::Outlook, MailApp::Fastmail, MailApp::Unknown]
    CreditUnit => [CreditUnit::Usd, CreditUnit::Credits, CreditUnit::Unknown]
    FlshSort => [FlshSort::Price, FlshSort::Throughput, FlshSort::Latency]
    ModelPurpose => [ModelPurpose::Chat, ModelPurpose::Live, ModelPurpose::Background, ModelPurpose::Embeddings, ModelPurpose::Unknown]
    RoutingSort => [RoutingSort::Price, RoutingSort::Throughput, RoutingSort::Latency, RoutingSort::Unknown]
    RoutingQuantization => [
        RoutingQuantization::Int4,
        RoutingQuantization::Int8,
        RoutingQuantization::Fp4,
        RoutingQuantization::Fp6,
        RoutingQuantization::Fp8,
        RoutingQuantization::Fp16,
        RoutingQuantization::Bf16,
        RoutingQuantization::Fp32,
        RoutingQuantization::Unknown,
    ]
    FlshQuantization => [
        FlshQuantization::Int4,
        FlshQuantization::Int8,
        FlshQuantization::Fp4,
        FlshQuantization::Fp6,
        FlshQuantization::Fp8,
        FlshQuantization::Fp16,
        FlshQuantization::Bf16,
        FlshQuantization::Fp32,
        FlshQuantization::Unknown,
    ]
    Uuid => [Uuid::from_u128(0x0123_4567_89ab_cdef_0123_4567_89ab_cdef)]
    SystemTime => [UNIX_EPOCH + Duration::from_millis(1_760_000_000_123)]
    ReasoningLevel => [
        ReasoningLevel::Off,
        ReasoningLevel::Low,
        ReasoningLevel::Medium,
        ReasoningLevel::High,
    ]
    ChartKind => [ChartKind::Line, ChartKind::Area, ChartKind::Bar]
    ChartAxis => [ChartAxis::Time, ChartAxis::Category]
    ChartRange => [
        ChartRange::Day,
        ChartRange::Week,
        ChartRange::Month,
        ChartRange::HalfYear,
        ChartRange::YearToDate,
        ChartRange::Year,
        ChartRange::FiveYears,
        ChartRange::Max,
    ]
}

impl<T: Sample> Sample for Option<T> {
    fn samples() -> Vec<Self> {
        let mut out: Vec<Self> = T::samples().into_iter().map(Some).collect();
        out.push(None);
        out
    }
}

impl<T: Sample> Sample for Vec<T> {
    fn samples() -> Vec<Self> {
        vec![T::samples()]
    }
}

impl<T: Sample> Sample for Box<T> {
    fn samples() -> Vec<Self> {
        T::samples().into_iter().map(Box::new).collect()
    }
}

impl Sample for desktop::Tree {
    fn samples() -> Vec<Self> {
        vec![desktop::Tree {
            app: "Notes".to_owned(),
            window: Some("Notes".to_owned()),
            text: "[1] button \"New Note\" @40,12".to_owned(),
            elements: 1,
            truncated: false,
            table: Some(desktop::TableId(3)),
        }]
    }
}

impl Sample for CommandSession {
    fn samples() -> Vec<Self> {
        vec![
            CommandSession {
                host: SessionHost::Mac,
                number: 3,
            },
            CommandSession {
                host: SessionHost::Server,
                number: 1,
            },
        ]
    }
}

impl Sample for SecretText {
    fn samples() -> Vec<Self> {
        vec![SecretText::new("secret-1234")]
    }
}

impl Sample for CopyDigest {
    fn samples() -> Vec<Self> {
        vec![CopyDigest("0123abcd".to_owned())]
    }
}

impl Sample for McpSecretPair {
    fn samples() -> Vec<Self> {
        vec![McpSecretPair {
            name: "X-API-Key".to_owned(),
            value: SecretText::new("secret-1234"),
        }]
    }
}

impl Sample for McpAuth {
    fn samples() -> Vec<Self> {
        vec![
            McpAuth::None,
            McpAuth::OAuth,
            McpAuth::Bearer {
                token: SecretText::new("secret-1234"),
            },
            McpAuth::Headers {
                headers: McpSecretPair::samples(),
            },
            McpAuth::Basic {
                user: "jo".to_owned(),
                password: SecretText::new("secret-1234"),
            },
        ]
    }
}

impl Sample for McpTransport {
    fn samples() -> Vec<Self> {
        let mut out: Vec<Self> = McpAuth::samples()
            .into_iter()
            .map(|auth| McpTransport::Http {
                url: "https://mcp.example.com/mcp".to_owned(),
                auth,
            })
            .collect();
        for place in [McpPlace::Mac, McpPlace::Server] {
            out.push(McpTransport::Stdio {
                command: "npx".to_owned(),
                args: vec!["-y".to_owned(), "server-everything".to_owned()],
                env: McpSecretPair::samples(),
                place,
                computer: None,
            });
        }
        out.push(McpTransport::StdioWithSecrets {
            command: "npx".to_owned(),
            args: Vec::new(),
            env: McpSecretPair::samples(),
            secrets: vec!["GITHUB_TOKEN".to_owned()],
            place: McpPlace::Server,
            computer: None,
        });
        out
    }
}

impl Sample for McpTransportInfo {
    fn samples() -> Vec<Self> {
        vec![
            McpTransportInfo::Http {
                proxy: None,
                rayfish: false,
                tailscale: false,
                auth: McpAuthInfo::Headers {
                    names: vec!["X-API-Key".to_owned()],
                },
            },
            McpTransportInfo::Http {
                proxy: None,
                rayfish: false,
                tailscale: false,
                auth: McpAuthInfo::Basic {
                    user: "jo".to_owned(),
                },
            },
            McpTransportInfo::Stdio {
                command: "npx".to_owned(),
                args: vec!["-y".to_owned()],
                env: vec!["API_KEY".to_owned()],
                place: McpPlace::Mac,
                secrets: vec!["GITHUB_TOKEN".to_owned()],
                hosted: None,
                computer: None,
            },
        ]
    }
}

impl Sample for McpProcess {
    fn samples() -> Vec<Self> {
        vec![
            McpProcess::Stopped,
            McpProcess::Running,
            McpProcess::Failed {
                reason: "exited with status 1".to_owned(),
            },
        ]
    }
}

impl Sample for TelegramAuthStep {
    fn samples() -> Vec<Self> {
        vec![
            TelegramAuthStep::Code {
                account_id: "telegram-1".to_owned(),
                phone: "+15550001111".to_owned(),
            },
            TelegramAuthStep::Password {
                account_id: "telegram-1".to_owned(),
                hint: Some("pet".to_owned()),
            },
            TelegramAuthStep::Connected {
                account: AppAccount {
                    id: "telegram-1".to_owned(),
                    address: Some("+15550001111".to_owned()),
                },
            },
        ]
    }
}

impl Sample for LinkOffer {
    fn samples() -> Vec<Self> {
        let device = SecretKey::from_bytes(&[3; 32]);
        let server = SecretKey::from_bytes(&[4; 32]).public();
        let at = UNIX_EPOCH + Duration::from_secs(1_760_000_000);
        vec![LinkOffer::sign(&device, server, "Laptop", at).expect("the name is valid")]
    }
}

const BLESS: &str = "THINGY_WIRE_BLESS";

fn fixtures_dir() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/wire/named")
}

fn encode<T: Serialize>(value: &T) -> Vec<u8> {
    http::encode(value).expect("samples encode")
}

/// The fixtures and what checking them found.
struct Fixtures {
    dir: PathBuf,
    files: BTreeMap<String, Vec<u8>>,
    used: BTreeSet<String>,
    bless: bool,
    written: Vec<String>,
    problems: Vec<String>,
}

impl Fixtures {
    fn load(dir: PathBuf, bless: bool) -> Self {
        let mut files = BTreeMap::new();

        if let Ok(entries) = fs::read_dir(&dir) {
            for entry in entries.flatten() {
                let name = entry.file_name().to_string_lossy().into_owned();
                let bytes = fs::read(entry.path()).expect("fixture reads");
                files.insert(name, bytes);
            }
        }
        Self {
            dir,
            files,
            used: BTreeSet::new(),
            bless,
            written: Vec::new(),
            problems: Vec::new(),
        }
    }

    /// The fixture for `op`, matched by number so a renamed request keeps it.
    fn find(&self, op: u16) -> Option<String> {
        let prefix = format!("{op:03}-");
        self.files
            .keys()
            .find(|name| name.starts_with(&prefix) && name.ends_with(".request"))
            .cloned()
    }

    fn write(&mut self, name: String, bytes: Vec<u8>) {
        fs::create_dir_all(&self.dir).expect("fixture dir");
        let path = self.dir.join(&name);
        assert!(!path.exists(), "{} exists", path.display());
        fs::write(&path, &bytes).expect("fixture writes");
        self.files.insert(name.clone(), bytes);
        self.used.insert(name.clone());
        self.written.push(name);
    }

    fn check_leftovers(&mut self) {
        for name in self.files.keys().filter(|name| !self.used.contains(*name)) {
            self.problems.push(format!(
                "named/{name} matches no request: released apps still send it, so keep \
                 serving it under its name"
            ));
        }
    }
}

impl Visit for Fixtures {
    fn request<R: Rpc + Sample, T: Serialize + Sample>(&mut self) {
        let op = R::OP as u16;
        let Some(name) = self.find(op) else {
            if self.bless {
                self.write(
                    format!("{op:03}-{:?}.request", R::OP),
                    encode(&R::samples()),
                );
            } else {
                self.problems.push(format!(
                    "{:?} has no fixture in named/: run `{BLESS}=1 cargo test -p thingy-proto \
                     compat` and commit it",
                    R::OP
                ));
            }

            return;
        };
        self.used.insert(name.clone());

        if let Err(e) = http::decode::<Vec<R>>(&self.files[&name]) {
            self.problems.push(format!(
                "named/{name}: released apps send this, and it no longer decodes ({e}). \
                 A request only gains fields that default."
            ));
        }
    }
}

#[test]
fn released_apps_requests_still_decode() {
    let bless = env::var_os(BLESS).is_some();
    let mut fixtures = Fixtures::load(fixtures_dir(), bless);
    each_request(&mut fixtures);
    fixtures.check_leftovers();

    for name in &fixtures.written {
        println!("wrote tests/wire/named/{name}");
    }

    assert!(
        fixtures.problems.is_empty(),
        "\n{}\n",
        fixtures.problems.join("\n")
    );
}
