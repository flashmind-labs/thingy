//! Persistent file format, validation and tool views for local desktop MCP
//! servers.

use std::{
    collections::{BTreeMap, HashSet},
    fs::{self, OpenOptions},
    io::Write,
    path::Path,
};

use base64::Engine;
use reqwest::header::{AUTHORIZATION, HeaderMap, HeaderName, HeaderValue};
use secrecy::{ExposeSecret, SecretString};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use thingy_proto::{
    AppAction, AppPermissions, AppTool, AppTools, McpAuth, McpAuthInfo, McpPlace, McpProcess,
    McpSecretPair, McpServer, McpTool, McpTools, McpTransport, McpTransportInfo, PermissionLevel,
    ToolKind,
    desktop::{LOCAL_MCP_PREFIX, LocalMcpServer, LocalMcpTool},
};
use url::Url;

use crate::{
    error::{DesktopError, Result},
    settings::apps::{PermissionsView, ToolsView},
};

/// Longest display name of a local MCP server, in characters.
pub const LOCAL_LABEL_MAX: usize = 60;
const MAX_URL: usize = 2000;
const MAX_COMMAND: usize = 4000;
const MAX_SECRET: usize = 8 * 1024;
const MAX_SLUG: usize = 12;
const MAX_TOOL_NAME: usize = 64;
const MAX_DESCRIPTION: usize = 1000;

/// One local MCP server saved in `local_mcp.json`.
#[derive(Clone)]
pub struct LocalEntry {
    pub id: String,
    pub name: String,
    pub transport: LocalTransport,
    pub icon_url: Option<String>,
    pub cached_tools: Vec<CachedTool>,
    pub instructions: Option<String>,
    pub tools_off: Vec<String>,
    pub level: PermissionLevel,
    pub allowed: Vec<String>,
    /// True once connected or signed in so tools are ready.
    pub connected: bool,
}

#[derive(Clone)]
pub enum LocalTransport {
    Http {
        url: String,
        auth: SavedAuth,
        proxy: Option<SecretString>,
        sign_in: bool,
        credentials: Option<Value>,
    },
    Stdio {
        command: String,
        args: Vec<String>,
        env: Vec<SavedPair>,
    },
}

#[derive(Clone)]
pub enum SavedAuth {
    None,
    OAuth,
    Bearer(SecretString),
    Headers(Vec<SavedHeader>),
    Basic {
        user: String,
        password: SecretString,
    },
}

#[derive(Clone)]
pub struct SavedHeader {
    pub name: HeaderName,
    pub value: SecretString,
}

#[derive(Clone)]
pub struct SavedPair {
    pub name: String,
    pub value: SecretString,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct CachedTool {
    pub name: String,
    #[serde(default)]
    pub description: String,
    pub input_schema: Value,
    #[serde(default)]
    pub read_only: bool,
    #[serde(default)]
    pub destructive: bool,
}

impl LocalEntry {
    pub fn display_url(&self) -> String {
        match &self.transport {
            LocalTransport::Http { url, .. } => url.clone(),
            LocalTransport::Stdio { command, args, .. } => command_line(command, args),
        }
    }

    pub fn to_server_info(&self, process: Option<McpProcess>) -> McpServer {
        let sign_in = matches!(
            &self.transport,
            LocalTransport::Http { sign_in: true, .. }
                | LocalTransport::Http {
                    auth: SavedAuth::OAuth,
                    ..
                }
        );
        let transport = match &self.transport {
            LocalTransport::Http { auth, proxy, .. } => McpTransportInfo::Http {
                auth: auth.info(sign_in),
                proxy: proxy.as_ref().map(proxy_label),
                rayfish: false,
                tailscale: false,
            },
            LocalTransport::Stdio {
                command, args, env, ..
            } => McpTransportInfo::Stdio {
                command: command.clone(),
                args: args.clone(),
                env: env.iter().map(|pair| pair.name.clone()).collect(),
                place: McpPlace::Mac,
                secrets: Vec::new(),
                hosted: None,
                computer: None,
            },
        };
        let tools = if self.connected {
            enabled_names(&self.id, &self.cached_tools, &self.tools_off)
        } else {
            Vec::new()
        };

        McpServer {
            id: self.id.clone(),
            name: self.name.clone(),
            url: self.display_url(),
            connected: self.connected,
            sign_in,
            tools,
            icon_url: self.icon_url.clone(),
            transport: Some(transport),
            process: match &self.transport {
                LocalTransport::Http { .. } => None,
                LocalTransport::Stdio { .. } => Some(process.unwrap_or(McpProcess::Stopped)),
            },
        }
    }

    pub fn to_pushed(&self) -> Option<LocalMcpServer> {
        if !self.connected {
            return None;
        }

        let enabled = enabled_flags(&self.id, &self.cached_tools, &self.tools_off);
        let tools: Vec<LocalMcpTool> = self
            .cached_tools
            .iter()
            .zip(enabled)
            .filter(|(_, on)| *on)
            .map(|(tool, _)| LocalMcpTool {
                name: tool.name.clone(),
                description: tool.description.clone(),
                input_schema_json: serde_json::to_string(&tool.input_schema)
                    .unwrap_or_else(|_| "{\"type\":\"object\"}".to_owned()),
                read_only: tool.read_only && !tool.destructive,
                destructive: tool.destructive,
            })
            .collect();

        Some(LocalMcpServer {
            id: self.id.clone(),
            name: self.name.clone(),
            instructions: self.instructions.clone(),
            tools,
            level: self.level,
            allowed: self.allowed.clone(),
        })
    }

    pub fn tool_list(&self) -> McpTools {
        let usable = usable_flags(&self.id, &self.cached_tools);
        let enabled = enabled_flags(&self.id, &self.cached_tools, &self.tools_off);
        let tools: Vec<McpTool> = self
            .cached_tools
            .iter()
            .zip(usable)
            .zip(enabled)
            .map(|((def, usable), enabled)| McpTool {
                name: def.name.clone(),
                description: def.description.clone(),
                enabled,
                usable,
            })
            .collect();
        let limit = u32::try_from(tools.len()).unwrap_or(u32::MAX);
        McpTools { tools, limit }
    }

    pub fn app_tools_view(&self) -> ToolsView {
        let usable = usable_flags(&self.id, &self.cached_tools);
        let allowed_set: HashSet<&str> = self.allowed.iter().map(String::as_str).collect();
        let tools = self
            .cached_tools
            .iter()
            .zip(usable)
            .filter(|(_, ok)| *ok)
            .map(|(def, _)| {
                let agent_tool = tool_name(&self.id, &def.name);
                let kind = def.tool_kind();
                let allowed = kind == (ToolKind::Reads {})
                    || self.level == (PermissionLevel::Allow {})
                    || (self.level == (PermissionLevel::Ask {})
                        && allowed_set.contains(agent_tool.as_str()));
                AppTool {
                    label: human_label(&def.name),
                    name: def.name.clone(),
                    tool: agent_tool,
                    kind,
                    allowed,
                }
            })
            .collect();

        ToolsView::from(AppTools {
            level: self.level,
            tools,
        })
    }

    pub fn app_permissions_view(&self) -> PermissionsView {
        let usable = usable_flags(&self.id, &self.cached_tools);
        let allowed_set: HashSet<&str> = self.allowed.iter().map(String::as_str).collect();
        let actions = self
            .cached_tools
            .iter()
            .zip(usable)
            .filter(|(def, ok)| *ok && def.tool_kind() != (ToolKind::Reads {}))
            .map(|(def, _)| {
                let agent_tool = tool_name(&self.id, &def.name);
                let allowed = self.level == (PermissionLevel::Allow {})
                    || (self.level == (PermissionLevel::Ask {})
                        && allowed_set.contains(agent_tool.as_str()));
                AppAction {
                    label: human_label(&def.name),
                    tool: agent_tool,
                    allowed,
                }
            })
            .collect();

        PermissionsView::from(AppPermissions {
            level: self.level,
            actions,
        })
    }

    pub fn known_action_slugs(&self) -> HashSet<String> {
        let usable = usable_flags(&self.id, &self.cached_tools);
        self.cached_tools
            .iter()
            .zip(usable)
            .filter(|(def, ok)| *ok && def.tool_kind() != (ToolKind::Reads {}))
            .map(|(def, _)| tool_name(&self.id, &def.name))
            .collect()
    }
}

impl CachedTool {
    pub fn from_rmcp(tool: &rmcp::model::Tool) -> Self {
        let said = tool.annotations.as_ref();
        let description = tool
            .description
            .as_deref()
            .unwrap_or_default()
            .chars()
            .take(MAX_DESCRIPTION)
            .collect::<String>()
            .trim()
            .to_owned();
        Self {
            name: tool.name.to_string(),
            description,
            input_schema: serde_json::to_value(&*tool.input_schema)
                .unwrap_or_else(|_| serde_json::json!({"type": "object"})),
            read_only: said.and_then(|a| a.read_only_hint) == Some(true),
            destructive: said.and_then(|a| a.destructive_hint) == Some(true),
        }
    }

    pub fn tool_kind(&self) -> ToolKind {
        if self.destructive {
            ToolKind::Destroys {}
        } else if self.read_only {
            ToolKind::Reads {}
        } else {
            ToolKind::Acts {}
        }
    }
}

impl SavedAuth {
    pub fn from_proto(auth: McpAuth) -> Result<Self> {
        match auth {
            McpAuth::None => Ok(Self::None),
            McpAuth::OAuth => Ok(Self::OAuth),
            McpAuth::Bearer { token } => {
                let value = check_secret(&token)?
                    .ok_or_else(|| DesktopError::BadRequest("Give the token.".into()))?;
                Ok(Self::Bearer(value))
            }
            McpAuth::Headers { headers } => {
                let mut parsed = Vec::new();

                for McpSecretPair { name, value } in headers {
                    let trimmed = name.trim();
                    if trimmed.is_empty() {
                        continue;
                    }
                    let header_name = HeaderName::from_bytes(trimmed.as_bytes()).map_err(|_| {
                        DesktopError::BadRequest(format!("{trimmed:?} is not a header name."))
                    })?;
                    let Some(secret) = check_secret(&value)? else {
                        continue;
                    };
                    HeaderValue::from_str(secret.expose_secret()).map_err(|_| {
                        DesktopError::BadRequest(format!(
                            "The value of the header {trimmed} has characters a header cannot carry."
                        ))
                    })?;
                    parsed.push(SavedHeader {
                        name: header_name,
                        value: secret,
                    });
                }

                if parsed.is_empty() {
                    return Err(DesktopError::BadRequest(
                        "Give at least one header with a name and a value.".into(),
                    ));
                }

                Ok(Self::Headers(parsed))
            }
            McpAuth::Basic { user, password } => {
                let user = user.trim().to_owned();
                if user.is_empty() {
                    return Err(DesktopError::BadRequest(
                        "Give the user name for basic sign-in.".into(),
                    ));
                }
                if user.contains(':') {
                    return Err(DesktopError::BadRequest(
                        "A basic sign-in user name cannot hold a colon.".into(),
                    ));
                }
                let password = check_secret_allow_empty(&password)?;
                Ok(Self::Basic { user, password })
            }
        }
    }

    pub fn info(&self, signed_in: bool) -> McpAuthInfo {
        match self {
            Self::None if signed_in => McpAuthInfo::OAuth,
            Self::None => McpAuthInfo::None,
            Self::OAuth => McpAuthInfo::OAuth,
            Self::Bearer(_) => McpAuthInfo::Bearer,
            Self::Headers(headers) => McpAuthInfo::Headers {
                names: headers.iter().map(|h| h.name.as_str().to_owned()).collect(),
            },
            Self::Basic { user, .. } => McpAuthInfo::Basic { user: user.clone() },
        }
    }

    pub fn headers(&self) -> Result<HeaderMap> {
        let mut map = HeaderMap::new();

        match self {
            Self::None | Self::OAuth => {}
            Self::Bearer(token) => {
                let value = HeaderValue::from_str(&format!("Bearer {}", token.expose_secret()))
                    .map_err(|_| DesktopError::BadRequest("Invalid bearer token.".into()))?;
                map.insert(AUTHORIZATION, value);
            }
            Self::Headers(headers) => {
                for header in headers {
                    let value =
                        HeaderValue::from_str(header.value.expose_secret()).map_err(|_| {
                            DesktopError::BadRequest(format!(
                                "Invalid value for header {}.",
                                header.name
                            ))
                        })?;
                    map.append(header.name.clone(), value);
                }
            }
            Self::Basic { user, password } => {
                let credentials = format!("{user}:{}", password.expose_secret());
                let encoded = base64::engine::general_purpose::STANDARD.encode(credentials);
                let value = HeaderValue::from_str(&format!("Basic {encoded}"))
                    .map_err(|_| DesktopError::BadRequest("Invalid basic credentials.".into()))?;
                map.insert(AUTHORIZATION, value);
            }
        }

        Ok(map)
    }
}

/// Validates `transport` for a local desktop MCP server.
pub fn parse_transport(transport: McpTransport) -> Result<LocalTransport> {
    match transport {
        McpTransport::Http { url, auth } => {
            let checked = check_url(&url)?;
            Ok(LocalTransport::Http {
                url: checked.to_string(),
                auth: SavedAuth::from_proto(auth)?,
                proxy: None,
                sign_in: false,
                credentials: None,
            })
        }
        McpTransport::ProxiedHttp { url, auth, proxy } => {
            if auth == McpAuth::OAuth {
                return Err(DesktopError::BadRequest(
                    "OAuth sign-in through an MCP proxy is unsupported.".into(),
                ));
            }
            let checked = check_url(&url)?;
            let proxy_raw = proxy.expose().trim().to_owned();
            check_proxy_url(&proxy_raw)?;
            Ok(LocalTransport::Http {
                url: checked.to_string(),
                auth: SavedAuth::from_proto(auth)?,
                proxy: Some(SecretString::from(proxy_raw)),
                sign_in: false,
                credentials: None,
            })
        }
        McpTransport::RayfishHttp { .. } | McpTransport::TailscaleHttp { .. } => {
            Err(DesktopError::BadRequest(
                "Rayfish and Tailscale proxies run on the Thingy server. Pick Remote or use None / Custom proxy.".into(),
            ))
        }
        McpTransport::Stdio {
            command, args, env, ..
        } => parse_stdio(command, args, env),
        McpTransport::StdioWithSecrets { .. } => Err(DesktopError::BadRequest(
            "Saved server secrets are only available to remote servers.".into(),
        )),
    }
}

fn parse_stdio(
    command: String,
    args: Vec<String>,
    env: Vec<McpSecretPair>,
) -> Result<LocalTransport> {
    let command = command.trim().to_owned();
    if command.is_empty() {
        return Err(DesktopError::BadRequest(
            "Give the command that starts the server.".into(),
        ));
    }

    if command_line(&command, &args).len() > MAX_COMMAND {
        return Err(DesktopError::BadRequest(
            "The command line is too long.".into(),
        ));
    }

    let mut parsed_env = Vec::new();
    for McpSecretPair { name, value } in env {
        let name = name.trim().to_owned();
        if name.is_empty() {
            continue;
        }
        if !valid_env_name(&name) {
            return Err(DesktopError::BadRequest(format!(
                "{name:?} is not an environment variable name."
            )));
        }
        let secret = check_secret_allow_empty(&value)?;
        parsed_env.push(SavedPair {
            name,
            value: secret,
        });
    }

    Ok(LocalTransport::Stdio {
        command,
        args,
        env: parsed_env,
    })
}

fn valid_env_name(name: &str) -> bool {
    let mut chars = name.chars();
    chars
        .next()
        .is_some_and(|first| first == '_' || first.is_ascii_alphabetic())
        && chars.all(|c| c == '_' || c.is_ascii_alphanumeric())
}

pub fn check_url(raw: &str) -> Result<Url> {
    let trimmed = raw.trim();
    if trimmed.len() > MAX_URL {
        return Err(DesktopError::BadRequest(
            "The Server URL is too long.".into(),
        ));
    }

    let url = Url::parse(trimmed).map_err(|_| {
        DesktopError::BadRequest("The address must be a full http:// or https:// URL.".into())
    })?;

    if !matches!(url.scheme(), "http" | "https") || url.host_str().is_none() {
        return Err(DesktopError::BadRequest(
            "The address must be a full http:// or https:// URL.".into(),
        ));
    }

    if !url.username().is_empty() || url.password().is_some() {
        return Err(DesktopError::BadRequest(
            "The address must not carry a user name or password.".into(),
        ));
    }

    Ok(url)
}

pub fn check_proxy_url(raw: &str) -> Result<()> {
    if raw.is_empty() || raw.len() > MAX_SECRET {
        return Err(DesktopError::BadRequest(
            "Enter an HTTP, HTTPS or SOCKS5h proxy URL without a path, query or fragment.".into(),
        ));
    }

    let url = Url::parse(raw).map_err(|_| {
        DesktopError::BadRequest(
            "Enter an HTTP, HTTPS or SOCKS5h proxy URL without a path, query or fragment.".into(),
        )
    })?;

    if !matches!(url.scheme(), "http" | "https" | "socks5h")
        || url.host_str().is_none()
        || !matches!(url.path(), "" | "/")
        || url.query().is_some()
        || url.fragment().is_some()
    {
        return Err(DesktopError::BadRequest(
            "Enter an HTTP, HTTPS or SOCKS5h proxy URL without a path, query or fragment.".into(),
        ));
    }

    reqwest::Proxy::all(url).map_err(|_| {
        DesktopError::BadRequest(
            "Enter an HTTP, HTTPS or SOCKS5h proxy URL without a path, query or fragment.".into(),
        )
    })?;

    Ok(())
}

/// Unique local MCP server ID for `label`, such as `mcp_local--notes`.
pub fn local_server_id(label: &str, existing: &[LocalEntry]) -> Result<String> {
    let mut slug = String::new();

    for c in label.trim().chars().flat_map(char::to_lowercase) {
        if c.is_ascii_alphanumeric() {
            slug.push(c);
        } else if !slug.is_empty() && !slug.ends_with('-') {
            slug.push('-');
        }
        if slug.len() >= MAX_SLUG {
            break;
        }
    }

    let slug = slug.trim_end_matches('-');
    if slug.is_empty() {
        return Err(DesktopError::BadRequest(
            "The name needs at least one letter or digit.".into(),
        ));
    }

    let base = format!("{LOCAL_MCP_PREFIX}{slug}");
    if !existing.iter().any(|item| item.id == base) {
        return Ok(base);
    }

    for index in 2..100u32 {
        let suffix = format!("-{index}");
        let keep = MAX_SLUG.saturating_sub(suffix.len());
        let trimmed = slug[..slug.len().min(keep)].trim_end_matches('-');
        let candidate = format!("{LOCAL_MCP_PREFIX}{trimmed}{suffix}");
        if !existing.iter().any(|item| item.id == candidate) {
            return Ok(candidate);
        }
    }

    Err(DesktopError::BadRequest("That name is taken.".into()))
}

/// Agent tool name for `tool` on `server_id`, matching `thingy-server`'s
/// `custom_mcp::tool_name`.
pub fn tool_name(server_id: &str, tool: &str) -> String {
    let mut out = server_id.to_ascii_uppercase();
    out.push('_');

    for c in tool.chars() {
        if out.len() >= MAX_TOOL_NAME {
            break;
        }
        out.push(if c.is_ascii_alphanumeric() {
            c.to_ascii_uppercase()
        } else {
            '_'
        });
    }

    out
}

pub fn choose_tools_off(off: &[String], tool: &str, enabled: bool) -> Vec<String> {
    let mut next: Vec<String> = off.iter().filter(|item| *item != tool).cloned().collect();
    if !enabled {
        next.push(tool.to_owned());
    }
    next
}

pub fn env_map(env: &[SavedPair]) -> BTreeMap<String, String> {
    env.iter()
        .map(|pair| (pair.name.clone(), pair.value.expose_secret().to_owned()))
        .collect()
}

fn usable_flags(server_id: &str, defs: &[CachedTool]) -> Vec<bool> {
    let mut seen = HashSet::new();
    defs.iter()
        .map(|def| seen.insert(tool_name(server_id, &def.name)))
        .collect()
}

fn enabled_flags(server_id: &str, defs: &[CachedTool], off: &[String]) -> Vec<bool> {
    usable_flags(server_id, defs)
        .into_iter()
        .zip(defs)
        .map(|(usable, def)| usable && !off.contains(&def.name))
        .collect()
}

fn enabled_names(server_id: &str, defs: &[CachedTool], off: &[String]) -> Vec<String> {
    defs.iter()
        .zip(enabled_flags(server_id, defs, off))
        .filter(|(_, on)| *on)
        .map(|(def, _)| def.name.clone())
        .collect()
}

fn human_label(tool: &str) -> String {
    let words = tool.replace(['_', '-'], " ");
    let trimmed = words.trim();
    let mut chars = trimmed.chars();
    match chars.next() {
        Some(first) => format!("{}{}", first.to_uppercase(), chars.as_str()),
        None => String::new(),
    }
}

fn proxy_label(proxy: &SecretString) -> String {
    use url::Position;
    match Url::parse(proxy.expose_secret()) {
        Ok(url) => format!(
            "{}://{}",
            url.scheme(),
            &url[Position::BeforeHost..Position::AfterPort]
        ),
        Err(_) => "Invalid proxy".to_owned(),
    }
}

fn command_line(command: &str, args: &[String]) -> String {
    std::iter::once(command)
        .chain(args.iter().map(String::as_str))
        .map(quote_word)
        .collect::<Vec<_>>()
        .join(" ")
}

fn quote_word(word: &str) -> String {
    let bare = !word.is_empty()
        && word.chars().all(|c| {
            c.is_ascii_alphanumeric()
                || matches!(
                    c,
                    '_' | '-' | '@' | '%' | '+' | '=' | ':' | ',' | '.' | '/' | '~'
                )
        });
    if bare {
        word.to_owned()
    } else {
        format!("'{}'", word.replace('\'', "'\\''"))
    }
}

fn check_secret(text: &thingy_proto::SecretText) -> Result<Option<SecretString>> {
    let trimmed = text.expose().trim();
    if trimmed.is_empty() {
        return Ok(None);
    }
    if trimmed.len() > MAX_SECRET {
        return Err(DesktopError::BadRequest(
            "A token, header value, password or environment value is too long.".into(),
        ));
    }
    Ok(Some(SecretString::from(trimmed.to_owned())))
}

fn check_secret_allow_empty(text: &thingy_proto::SecretText) -> Result<SecretString> {
    let raw = text.expose();
    if raw.len() > MAX_SECRET {
        return Err(DesktopError::BadRequest(
            "A token, header value, password or environment value is too long.".into(),
        ));
    }
    Ok(SecretString::from(raw.to_owned()))
}

// ---------- Disk persistence (`0o600` on Unix) ----------

#[derive(Serialize, Deserialize)]
struct DiskFile {
    #[serde(default)]
    servers: Vec<DiskEntry>,
}

#[derive(Serialize, Deserialize)]
struct DiskEntry {
    id: String,
    name: String,
    transport: DiskTransport,
    #[serde(default)]
    icon_url: Option<String>,
    #[serde(default)]
    cached_tools: Vec<CachedTool>,
    #[serde(default)]
    instructions: Option<String>,
    #[serde(default)]
    tools_off: Vec<String>,
    #[serde(default = "default_level")]
    level: String,
    #[serde(default)]
    allowed: Vec<String>,
    #[serde(default)]
    connected: bool,
}

fn default_level() -> String {
    "ask".to_owned()
}

#[derive(Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
enum DiskTransport {
    Http {
        url: String,
        auth: DiskAuth,
        #[serde(default)]
        proxy: Option<String>,
        #[serde(default)]
        sign_in: bool,
        #[serde(default)]
        credentials: Option<Value>,
    },
    Stdio {
        command: String,
        #[serde(default)]
        args: Vec<String>,
        #[serde(default)]
        env: Vec<DiskPair>,
    },
}

#[derive(Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
enum DiskAuth {
    None,
    #[serde(rename = "oauth")]
    OAuth,
    Bearer {
        token: String,
    },
    Headers {
        headers: Vec<DiskPair>,
    },
    Basic {
        user: String,
        password: String,
    },
}

#[derive(Serialize, Deserialize)]
struct DiskPair {
    name: String,
    value: String,
}

pub fn load_entries(path: &Path) -> Vec<LocalEntry> {
    let Ok(bytes) = fs::read(path) else {
        return Vec::new();
    };
    let Ok(file) = serde_json::from_slice::<DiskFile>(&bytes) else {
        log::warn!("local mcp: could not parse {}", path.display());
        return Vec::new();
    };
    file.servers
        .into_iter()
        .filter_map(DiskEntry::into_entry)
        .collect()
}

pub fn save_entries(path: &Path, entries: &[LocalEntry]) {
    let disk = DiskFile {
        servers: entries.iter().map(DiskEntry::from_entry).collect(),
    };
    let result = serde_json::to_vec_pretty(&disk)
        .map_err(anyhow::Error::from)
        .and_then(|bytes| write_private(path, &bytes));
    if let Err(error) = result {
        log::warn!("local mcp: saving {}: {error:#}", path.display());
    }
}

fn write_private(path: &Path, bytes: &[u8]) -> anyhow::Result<()> {
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent)?;
    }

    let mut partial = path.as_os_str().to_owned();
    partial.push(".part");
    let _ = fs::remove_file(&partial);

    let mut options = OpenOptions::new();
    options.write(true).create(true).truncate(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        options.mode(0o600);
    }
    let mut file = options.open(&partial)?;
    file.write_all(bytes)?;
    file.sync_all()?;
    drop(file);
    fs::rename(&partial, path)?;
    Ok(())
}

impl DiskEntry {
    fn from_entry(entry: &LocalEntry) -> Self {
        let transport = match &entry.transport {
            LocalTransport::Http {
                url,
                auth,
                proxy,
                sign_in,
                credentials,
            } => DiskTransport::Http {
                url: url.clone(),
                auth: match auth {
                    SavedAuth::None => DiskAuth::None,
                    SavedAuth::OAuth => DiskAuth::OAuth,
                    SavedAuth::Bearer(token) => DiskAuth::Bearer {
                        token: token.expose_secret().to_owned(),
                    },
                    SavedAuth::Headers(headers) => DiskAuth::Headers {
                        headers: headers
                            .iter()
                            .map(|h| DiskPair {
                                name: h.name.as_str().to_owned(),
                                value: h.value.expose_secret().to_owned(),
                            })
                            .collect(),
                    },
                    SavedAuth::Basic { user, password } => DiskAuth::Basic {
                        user: user.clone(),
                        password: password.expose_secret().to_owned(),
                    },
                },
                proxy: proxy.as_ref().map(|p| p.expose_secret().to_owned()),
                sign_in: *sign_in,
                credentials: credentials.clone(),
            },
            LocalTransport::Stdio { command, args, env } => DiskTransport::Stdio {
                command: command.clone(),
                args: args.clone(),
                env: env
                    .iter()
                    .map(|p| DiskPair {
                        name: p.name.clone(),
                        value: p.value.expose_secret().to_owned(),
                    })
                    .collect(),
            },
        };

        Self {
            id: entry.id.clone(),
            name: entry.name.clone(),
            transport,
            icon_url: entry.icon_url.clone(),
            cached_tools: entry.cached_tools.clone(),
            instructions: entry.instructions.clone(),
            tools_off: entry.tools_off.clone(),
            level: Into::<&'static str>::into(entry.level).to_owned(),
            allowed: entry.allowed.clone(),
            connected: entry.connected,
        }
    }

    fn into_entry(self) -> Option<LocalEntry> {
        if !thingy_proto::desktop::is_local_mcp(&self.id) {
            return None;
        }

        let transport = match self.transport {
            DiskTransport::Http {
                url,
                auth,
                proxy,
                sign_in,
                credentials,
            } => {
                let auth = match auth {
                    DiskAuth::None => SavedAuth::None,
                    DiskAuth::OAuth => SavedAuth::OAuth,
                    DiskAuth::Bearer { token } => SavedAuth::Bearer(SecretString::from(token)),
                    DiskAuth::Headers { headers } => {
                        let mut parsed = Vec::new();
                        for pair in headers {
                            let name = HeaderName::from_bytes(pair.name.as_bytes()).ok()?;
                            parsed.push(SavedHeader {
                                name,
                                value: SecretString::from(pair.value),
                            });
                        }
                        SavedAuth::Headers(parsed)
                    }
                    DiskAuth::Basic { user, password } => SavedAuth::Basic {
                        user,
                        password: SecretString::from(password),
                    },
                };
                LocalTransport::Http {
                    url,
                    auth,
                    proxy: proxy.map(SecretString::from),
                    sign_in,
                    credentials,
                }
            }
            DiskTransport::Stdio { command, args, env } => LocalTransport::Stdio {
                command,
                args,
                env: env
                    .into_iter()
                    .map(|p| SavedPair {
                        name: p.name,
                        value: SecretString::from(p.value),
                    })
                    .collect(),
            },
        };
        let level = self
            .level
            .parse::<PermissionLevel>()
            .unwrap_or(PermissionLevel::Ask {});

        Some(LocalEntry {
            id: self.id,
            name: self.name,
            transport,
            icon_url: self.icon_url,
            cached_tools: self.cached_tools,
            instructions: self.instructions,
            tools_off: self.tools_off,
            level,
            allowed: self.allowed,
            connected: self.connected,
        })
    }
}
