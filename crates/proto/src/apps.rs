//! Connected apps, their MCP servers and how freely Thingy acts in them.

use crate::ApprovalField;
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
        /// The icon of the server's site, when it has one.
        #[serde(default)]
        pub icon_url: Option<String>,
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
        /// False when Thingy cannot use it, such as a schema too large to send
        /// the model. It stays off.
        pub usable: bool,
    }

    /// An added or reconnected server: connected, or waiting for the user to
    /// sign in at `auth_url`.
    pub struct McpConnect {
        pub server: McpServer,
        pub auth_url: Option<String>,
    }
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
    /// through OAuth, `Fastmail` is set up on the server with an API token.
    #[derive(Debug, Clone, Copy, PartialEq, Eq)]
    pub enum AppKind {
        0 Composio {}
        1 Fastmail {}
    }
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
    }

    pub struct ConnectLink {
        pub url: String,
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
    }
}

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
