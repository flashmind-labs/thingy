//! Connected apps, their MCP servers and how freely Thingy acts in them.

use crate::{ApprovalField, SecretText};
use std::time::SystemTime;

ffi_structs! {
    /// One connected account of an app such as Fastmail.
    pub struct AppAccount {
        pub id: String,
        /// The account's email address, once the server has read it.
        pub address: Option<String>,
    }

    /// A remote MCP server the user added. The server makes every call, so it
    /// works the same from every device.
    pub struct McpServer {
        pub id: String,
        pub name: String,
        pub url: String,
        pub connected: bool,
        /// Whether it signs in with OAuth.
        pub sign_in: bool,
        /// The tools Thingy gets from it, as the server names them.
        pub tools: Vec<String>,
        /// The icon of the server's site, when it has one: a URL, or a `data:` URL when the
        /// site lets no other app load it.
        #[serde(default)]
        pub icon_url: Option<String>,
        /// How Thingy reaches it, without any secret. `None` from servers
        /// released before it. A stdio server's `url` is its command line.
        #[serde(default)]
        pub transport: Option<McpTransportInfo>,
        /// The state of a stdio server's process; `None` for HTTP servers.
        #[serde(default)]
        pub process: Option<McpProcess>,
    }

    /// The tools of an added server, in the order it lists them.
    pub struct McpTools {
        pub tools: Vec<McpTool>,
        /// How many tools the server lists. Every usable tool is on until the
        /// user turns it off; there is no cap. Apps released before that
        /// warned when turning on more than `limit`, which never happens now.
        pub limit: u32,
    }

    pub struct McpTool {
        /// The tool's name on its server.
        pub name: String,
        pub description: String,
        /// Whether the agent gets it.
        pub enabled: bool,
        /// False when Thingy cannot use it: an earlier tool of the server has
        /// the same name once written for the model. It stays off.
        pub usable: bool,
    }

    /// An added or reconnected server: connected, or waiting for the user to
    /// sign in at `auth_url`.
    pub struct McpConnect {
        pub server: McpServer,
        pub auth_url: Option<String>,
    }
}

/// How Thingy signs in to an HTTP server the user adds. The app sends the
/// secrets only when adding or changing it; the server never sends them back.
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum McpAuth {
    /// No sign-in.
    None,
    /// The server's own OAuth sign-in, in the browser.
    #[serde(rename = "oauth")]
    OAuth,
    /// `Authorization: Bearer <token>`.
    Bearer { token: SecretText },
    /// Headers sent with every request, such as `X-API-Key`.
    Headers { headers: Vec<McpSecretPair> },
    /// HTTP basic auth.
    Basic { user: String, password: SecretText },
}

/// A name and a secret value: a header, or an environment variable.
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct McpSecretPair {
    pub name: String,
    pub value: SecretText,
}

/// Where a stdio server runs.
#[derive(
    Debug, Clone, Copy, PartialEq, Eq, Default, serde::Serialize, serde::Deserialize, strum::Display,
)]
#[serde(rename_all = "snake_case")]
pub enum McpPlace {
    /// On the user's Mac, which starts it and passes its messages on. It
    /// works only while the Mac is linked.
    #[default]
    #[strum(to_string = "the user's Mac")]
    Mac,
    /// In the server's own workspace.
    #[strum(to_string = "the Thingy server")]
    Server,
    /// A place a later app knows.
    #[serde(other)]
    #[strum(to_string = "an unknown place")]
    Unknown,
}

/// How Thingy reaches a server the user adds.
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum McpTransport {
    /// Streamable HTTP at `url`.
    Http { url: String, auth: McpAuth },
    /// A separate variant prevents older servers from silently connecting directly.
    ProxiedHttp {
        url: String,
        auth: McpAuth,
        proxy: SecretText,
    },
    /// Streamable HTTP at `url`, a machine on one of the user's Rayfish
    /// networks. A variant of its own, so an older server refuses it instead
    /// of connecting directly.
    RayfishHttp { url: String, auth: McpAuth },
    /// Streamable HTTP at `url`, a machine on the user's tailnet. A variant of
    /// its own, as `RayfishHttp` is.
    TailscaleHttp { url: String, auth: McpAuth },
    /// A process started with `command` and `args`, spoken to over its
    /// standard input and output.
    Stdio {
        command: String,
        #[serde(default)]
        args: Vec<String>,
        #[serde(default)]
        env: Vec<McpSecretPair>,
        #[serde(default)]
        place: McpPlace,
        /// The computer it runs on when `place` is `Mac`: a `LinkedDevice::id`.
        /// Without one, it is the computer that adds it.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        computer: Option<String>,
    },
    /// `Stdio` that also gets the user's saved `secrets`, each as the
    /// environment variable of its name. A variant of its own, so an older
    /// server refuses it instead of starting without them.
    StdioWithSecrets {
        command: String,
        #[serde(default)]
        args: Vec<String>,
        #[serde(default)]
        env: Vec<McpSecretPair>,
        secrets: Vec<String>,
        #[serde(default)]
        place: McpPlace,
        /// The computer it runs on when `place` is `Mac`: a `LinkedDevice::id`.
        /// Without one, it is the computer that adds it.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        computer: Option<String>,
    },
}

/// `McpAuth` as the app lists it: the method and the names, no secret.
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum McpAuthInfo {
    None,
    #[serde(rename = "oauth")]
    OAuth,
    Bearer,
    Headers {
        names: Vec<String>,
    },
    Basic {
        user: String,
    },
    /// A method a later server has.
    #[serde(other)]
    Unknown,
}

/// `McpTransport` as the app lists it, without secrets.
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum McpTransportInfo {
    Http {
        auth: McpAuthInfo,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        proxy: Option<String>,
        /// It is reached over the user's Rayfish networks; `proxy` says so in
        /// words for apps released before this.
        #[serde(default)]
        rayfish: bool,
        /// It is reached over the user's tailnet, as `rayfish` is over theirs.
        #[serde(default)]
        tailscale: bool,
    },
    Stdio {
        command: String,
        #[serde(default)]
        args: Vec<String>,
        /// The names of the environment variables it gets.
        #[serde(default)]
        env: Vec<String>,
        #[serde(default)]
        place: McpPlace,
        /// The names of the saved secrets it gets.
        #[serde(default)]
        secrets: Vec<String>,
        /// Set for a server Thingy wrote and runs itself.
        #[serde(default)]
        hosted: Option<McpHosted>,
        /// The computer it runs on when `place` is `Mac`; `None` for one added
        /// before servers had their own, which runs on the Mac linked last.
        #[serde(default)]
        computer: Option<McpComputer>,
    },
    #[serde(other)]
    Unknown,
}

/// The user's computer a server runs on, and no other.
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct McpComputer {
    /// Its `LinkedDevice::id`.
    pub id: String,
    pub name: String,
}

/// Where a server Thingy wrote runs. Its `McpServer::url` is the file Thingy
/// edits, which a deploy copies to the one the command names.
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct McpHosted {
    /// The folder it runs in, the only one it writes.
    pub folder: String,
    /// The Linux user it runs as, such as `mcp-gandi`.
    pub user: String,
}

/// A stdio server's process. It starts on first use and stops when idle.
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum McpProcess {
    /// Not running; it starts when a tool needs it.
    Stopped,
    Running,
    /// It failed to start or stopped on its own; the next use tries again.
    Failed {
        reason: String,
    },
    #[serde(other)]
    Unknown,
}

ffi_enum! {
    /// How freely Thingy acts in an app. Reading is always allowed; the level
    /// covers tools that send, change or delete.
    #[derive(Debug, Clone, Copy, PartialEq, Eq)]
    #[derive(strum::AsRefStr, strum::IntoStaticStr)]
    #[derive(strum::EnumString)]
    pub enum PermissionLevel {
        #[strum(serialize = "ask")]
        0 Ask {}
        #[strum(serialize = "allow")]
        1 Allow {}
        #[strum(serialize = "read")]
        2 ReadOnly {}
    }
}

ffi_structs! {
    /// One app's permissions.
    pub struct AppPermissions {
        pub level: PermissionLevel,
        /// The app's tools that act, in the order Thingy lists them.
        pub actions: Vec<AppAction>,
    }

    pub struct AppAction {
        pub tool: String,
        /// Such as "Send email".
        pub label: String,
        /// Runs without asking under `Ask`.
        pub allowed: bool,
    }
}

ffi_enum! {
    /// What one tool of an app does, as Settings groups it.
    #[derive(Debug, Clone, Copy, PartialEq, Eq)]
    pub enum ToolKind {
        /// Only reads, so it runs without asking.
        0 Reads {}
        /// Changes something the user can undo; asks first unless allowed.
        1 Acts {}
        /// Sends to other people, deletes, or its server says it destroys.
        /// Asks every time unless the user allows it on purpose.
        2 Destroys {}
        /// Uses the user's Mac. Runs without asking unless the user says to ask.
        3 Mac {}
    }
}

ffi_structs! {
    /// Every tool of one app or added server, with what it does and whether
    /// it runs without asking.
    pub struct AppTools {
        pub level: PermissionLevel,
        /// In the order Thingy lists them.
        pub tools: Vec<AppTool>,
    }

    pub struct AppTool {
        /// The tool as `SetAppPermissions::allowed` names it.
        pub tool: String,
        /// Its name in its app: an added server's own name for it, such as
        /// `create_note`, or `tool` for other apps.
        pub name: String,
        /// Such as "Send email".
        pub label: String,
        pub kind: ToolKind,
        /// Picked to run without asking under `Ask`. Always true for `Reads`.
        pub allowed: bool,
    }
}

ffi_enum! {
    /// Who provides an app connection: `Composio` apps are connected per user
    /// through OAuth, `Fastmail` signs in with OAuth on localhost, and `Telegram`
    /// signs in on the server with phone, code and optional 2FA password.
    #[derive(Debug, Clone, Copy, PartialEq, Eq)]
    pub enum AppKind {
        0 Composio {}
        1 Fastmail {}
        2 Telegram {}
    }
}

/// The next step of a Telegram sign-in.
#[derive(Debug, Clone, PartialEq, serde::Serialize, serde::Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum TelegramAuthStep {
    /// Telegram sent a login code to `phone`; send it with `SubmitTelegramCode`.
    Code { account_id: String, phone: String },
    /// The account has two-factor authentication; send the password with `SubmitTelegramPassword`.
    Password {
        account_id: String,
        #[serde(default)]
        hint: Option<String>,
    },
    /// Sign-in finished and the account is connected.
    Connected { account: AppAccount },
}

ffi_structs! {
    /// An app the assistant can use on the user's behalf.
    pub struct AppIntegration {
        pub slug: String,
        pub name: String,
        /// One short line.
        pub description: String,
        pub logo_url: Option<String>,
        pub connected: bool,
        /// False when the server lacks the credentials this app needs, so it
        /// cannot be connected from the phone.
        pub configured: bool,
        pub kind: AppKind,
        /// Number of tools this app offers when connected; `None` when not
        /// connected or from a server that does not report it.
        #[serde(default)]
        pub tool_count: Option<u32>,
    }

    pub struct ConnectLink {
        pub url: String,
    }

    /// Whether Composio Platform is configured for this account (never carries the key).
    pub struct ComposioIntegration {
        pub configured: bool,
        #[serde(default)]
        pub user_key: bool,
        #[serde(default)]
        pub last4: Option<String>,
    }

    /// Whose Firecrawl key the caller's chats use (never carries the key).
    pub struct FirecrawlIntegration {
        /// The caller saved a key of their own, which is used before the server's.
        pub user_key: bool,
        /// The server has a key, used for a caller without one.
        pub server_key: bool,
        /// The last four characters of the caller's own key.
        #[serde(default)]
        pub last4: Option<String>,
    }

    /// A standing permission the user approved once for one routine: each run
    /// of the routine may make up to `per_run` calls of one action without
    /// asking, when the call matches what the user approved. Anything else
    /// still asks.
    pub struct Grant {
        pub id: String,
        /// The `Cron::id` of the routine it belongs to.
        pub routine_id: String,
        /// The routine's label, or its prompt when it has none.
        pub routine: String,
        /// The app's name, such as "Gmail".
        pub app: String,
        /// What it allows, such as "reply to thread".
        pub action: String,
        /// What the user approved, labelled for reading, as the card showed it.
        pub fields: Vec<ApprovalField>,
        pub per_run: u32,
        pub expires_at: SystemTime,
        pub created_at: SystemTime,
        /// When a call last used it; `None` before the first.
        pub last_used_at: Option<SystemTime>,
    }
}

/// How far along a Rayfish network is.
#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum RayfishNetworkState {
    Connected,
    /// Saved, and not up again yet.
    Connecting,
    /// Asked to join; someone on the network has to let Thingy in.
    WaitingForApproval,
    /// A state a later server knows.
    #[serde(other)]
    Unknown,
}

/// Whether a machine on a Rayfish network answers.
#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum RayfishMachineState {
    Connected,
    /// No connection now; one opens when it is needed.
    Idle,
    /// It did not answer the last time.
    Offline,
    /// A state a later server knows.
    #[serde(other)]
    Unknown,
}

ffi_structs! {
    /// Another machine on one of the caller's Rayfish networks.
    pub struct RayfishMachine {
        /// Its name, or the start of its key when it has none.
        pub name: String,
        /// Where to reach it, such as `nas.home.ray`.
        pub address: String,
        pub state: RayfishMachineState,
    }

    /// One Rayfish network the caller's Thingy is on, or asked to join.
    pub struct RayfishNetwork {
        /// Its name, or its key while it waits for approval.
        pub name: String,
        pub state: RayfishNetworkState,
        /// The other machines on it.
        pub machines: u32,
        /// Whether Thingy can make invite codes for it.
        pub can_invite: bool,
        /// Thingy's own name on it, such as `thingy.home.ray`.
        pub address: Option<String>,
        /// The machines `machines` counts, by name. Empty from servers
        /// released before it.
        #[serde(default)]
        pub peers: Vec<RayfishMachine>,
    }

    /// The caller's Rayfish networks.
    pub struct RayfishState {
        /// Why this server cannot use Rayfish; `None` when it can.
        pub unavailable: Option<String>,
        pub networks: Vec<RayfishNetwork>,
    }

    /// A code that lets one machine join a network.
    pub struct RayfishInvite {
        pub code: SecretText,
        /// How long it works, in seconds.
        pub expires_secs: u64,
    }
}

/// How far along the caller's Thingy is on a tailnet.
#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum TailscaleStatus {
    SignedOut,
    /// The user has to finish in the browser, at `TailscaleState::sign_in_url`.
    SigningIn,
    /// Signed in; an admin of the tailnet has to approve Thingy.
    WaitingForApproval,
    Connecting,
    Connected,
    /// The sign-in ran out, so the user signs in again.
    Expired,
    /// A status a later server knows.
    #[serde(other)]
    Unknown,
}

ffi_structs! {
    /// Another machine on the caller's tailnet.
    pub struct TailscaleMachine {
        pub name: String,
        /// Where to reach it, such as `nas.tail1234.ts.net`.
        pub address: String,
        pub online: bool,
    }

    /// The caller's Tailscale.
    pub struct TailscaleState {
        /// Why this server cannot use Tailscale; `None` when it can.
        pub unavailable: Option<String>,
        pub status: TailscaleStatus,
        /// The page to sign in on, while `status` is `SigningIn`.
        pub sign_in_url: Option<String>,
        /// The tailnet's name, such as `example.com`.
        pub tailnet: Option<String>,
        /// Thingy's own name on it, such as `thingy.tail1234.ts.net`.
        pub address: Option<String>,
        /// The other machines, by name.
        pub machines: Vec<TailscaleMachine>,
    }

    /// One 1Password vault the user's Service Account can read.
    pub struct OnePasswordVault {
        pub id: String,
        pub name: String,
    }

    /// One secret exposed from 1Password, with the hosts it may go to.
    pub struct OnePasswordSecretSummary {
        pub name: String,
        pub hosts: Vec<String>,
    }

    /// The caller's 1Password Service Account integration.
    pub struct OnePasswordState {
        /// Why this server cannot use 1Password; `None` when it can.
        #[serde(default)]
        pub unavailable: Option<String>,
        /// Whether the user has connected a Service Account token.
        pub connected: bool,
        /// The last four characters of the saved token, when connected.
        #[serde(default)]
        pub last4: Option<String>,
        /// Vaults the connected Service Account can read.
        #[serde(default)]
        pub vaults: Vec<OnePasswordVault>,
        /// Number of secrets currently loaded from 1Password.
        #[serde(default)]
        pub secret_count: u32,
        /// Secrets exposed from 1Password and the hosts each may go to.
        #[serde(default)]
        pub secrets: Vec<OnePasswordSecretSummary>,
        /// Permission warnings (for example, access to multiple vaults or a personal vault).
        #[serde(default)]
        pub warnings: Vec<String>,
        /// Last error when reading from 1Password, if any.
        #[serde(default)]
        pub error: Option<String>,
    }
}

/// A mailbox an approval card's email is in, as `ReadEmail` reads it.
#[derive(
    Debug, Clone, Copy, PartialEq, Eq, Hash, serde::Serialize, serde::Deserialize, strum::Display,
)]
#[serde(rename_all = "snake_case")]
pub enum MailApp {
    Gmail,
    Outlook,
    Fastmail,
    /// A mailbox this app does not know.
    #[serde(other)]
    Unknown,
}

ffi_structs! {
    /// One email an approval card names, as `ReadEmail` reads it back.
    pub struct EmailRef {
        pub app: MailApp,
        /// The mailbox's own ID of the message.
        pub id: String,
        /// The Fastmail account it is in, when the call named one.
        pub account: Option<String>,
    }

    /// One email as the reader shows it. Dates are RFC 3339 in UTC.
    pub struct Email {
        pub subject: String,
        pub from: String,
        pub to: String,
        pub cc: String,
        pub date: Option<String>,
        pub body: EmailBody,
        pub attachments: Vec<EmailAttachment>,
    }

    /// A file an email carries, by name; `ReadEmail` does not send its content.
    pub struct EmailAttachment {
        pub name: String,
        pub mime: Option<String>,
        pub size: Option<u64>,
        /// The mailbox's own ID of the file, which `GetEmailAttachment`
        /// takes; `None` from servers before it.
        #[serde(default)]
        pub id: Option<String>,
    }

    /// One file of an email, as `GetEmailAttachment` downloads it.
    pub struct EmailAttachmentData {
        pub name: String,
        pub mime: Option<String>,
        #[serde(with = "serde_bytes")]
        pub data: Vec<u8>,
    }
}

/// The largest file `GetEmailAttachment` sends: the whole file goes in one
/// reply, and released apps take a reply frame of at most 8 MiB.
pub const MAX_EMAIL_ATTACHMENT: u64 = 6 * 1024 * 1024;

// Every field compares exactly, so an approval card that names an email can too.
impl Eq for EmailRef {}

ffi_enum! {
    /// An email's body as its mailbox sent it: HTML as the sender wrote it,
    /// unsanitized, or plain text.
    #[derive(Debug, Clone, PartialEq, Eq)]
    pub enum EmailBody {
        0 Html { html: String }
        1 Text { text: String }
    }
}
