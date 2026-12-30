//! Official Telegram app backed by `tgcli-mcp --human` over stdio on the server.
//! Each connected account gets its own store directory (`/data/workspace/telegram1`,
//! `/data/workspace/telegram2`, ...) and its own supervised `tgcli-mcp` process.

use crate::{
    apps::{
        custom_mcp::{self, Direct, Target, transport::Stdio},
        kept,
        permissions::{ServerHints, ServerTool, ToolSlug},
    },
    protocol::McpPlace,
    store::McpServerRow,
    tools::server_shell,
};
use anyhow::{Context, Result, anyhow, bail};
use async_trait::async_trait;
use flashmind::{
    tools::mcp::{McpContent, McpServerConfig, McpToolDef},
    types::tool::{Tool, ToolContext, ToolResult},
};
use futures::FutureExt;
use serde::Deserialize;
use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use std::{
    path::{Path, PathBuf},
    process::Stdio as ProcessStdio,
    sync::Arc,
    time::Duration,
};
use thingy_proto::owner::Owner;
use tokio::{io::AsyncWriteExt, process::Command, sync::oneshot, time::timeout};

pub const TELEGRAM: &str = "telegram";

/// The argument that picks the Telegram account when there are several.
const ACCOUNT: &str = "account";

/// Timeout for one `tgcli auth ...` CLI step.
const AUTH_TIMEOUT: Duration = Duration::from_secs(30);

/// Timeout for downloading a `tgcli` or `tgcli-mcp` release binary.
const DOWNLOAD_TIMEOUT: Duration = Duration::from_secs(120);

/// Base URL for downloading `tgcli` and `tgcli-mcp` binaries on demand.
const RELEASE_DOWNLOAD_BASE: &str = "https://github.com/dgrr/tgcli/releases/latest/download";

/// The newest release, with the SHA-256 of each file.
const LATEST_RELEASE: &str = "https://api.github.com/repos/dgrr/tgcli/releases/latest";

/// Downloads and updates `tgcli` and `tgcli-mcp` on demand, one time at once.
static INSTALLS: Owner<()> = Owner::new();

/// MCP tools from `tgcli-mcp` that only exist for manual chat login and are
/// replaced by the Settings > Apps login flow.
const HIDDEN_TOOLS: &[&str] = &["auth_start", "auth_code"];

/// Whether `name` is the server row name of a Telegram account (`telegram-1`, `telegram-2`, ...).
pub(crate) fn is_telegram(name: &str) -> bool {
    telegram_offset(name).is_some()
}

/// The 1-based account offset for a Telegram server row name, e.g. `telegram-1` -> `Some(1)`.
pub(crate) fn telegram_offset(name: &str) -> Option<usize> {
    name.strip_prefix("telegram-")
        .and_then(|n| n.parse::<usize>().ok())
        .filter(|&n| n >= 1)
}

/// The server row name for the `offset`-th Telegram account (1-based).
pub(crate) fn telegram_name(offset: usize) -> String {
    format!("{TELEGRAM}-{offset}")
}

/// Whether this server can run `tgcli` and `tgcli-mcp` locally.
pub(crate) fn available() -> bool {
    custom_mcp::direct::runs_commands()
}

/// Base directory where `telegram1`, `telegram2`, ... folders live.
fn base_dir() -> PathBuf {
    if let Ok(dir) = std::env::var("THINGY_TELEGRAM_DIR")
        && !dir.trim().is_empty()
    {
        return PathBuf::from(dir);
    }

    if server_shell::available() {
        return PathBuf::from(server_shell::WORKSPACE);
    }

    std::env::temp_dir()
}

/// The store directory for account `offset` (1-based): `/data/workspace/telegram1`, etc.
pub(crate) fn store_dir(offset: usize) -> PathBuf {
    base_dir().join(format!("{TELEGRAM}{offset}"))
}

/// Directory where on-demand `tgcli` and `tgcli-mcp` binaries are stored.
fn bin_dir() -> PathBuf {
    base_dir().join(".tgcli-bin")
}

fn resolve_binary(env_var: &str, name: &str) -> String {
    if let Ok(path) = std::env::var(env_var)
        && !path.trim().is_empty()
    {
        return path;
    }

    let local = bin_dir().join(name);

    if local.is_file() {
        return local.to_string_lossy().into_owned();
    }

    name.to_owned()
}

fn binary_present(env_var: &str, name: &str) -> bool {
    if std::env::var(env_var)
        .ok()
        .is_some_and(|path| !path.trim().is_empty())
    {
        return true;
    }

    if bin_dir().join(name).is_file() {
        return true;
    }

    server_shell::command_env()
        .into_iter()
        .find_map(|(key, value)| (key == "PATH").then_some(value))
        .is_some_and(|path| std::env::split_paths(&path).any(|dir| dir.join(name).is_file()))
}

fn cli_binary() -> String {
    resolve_binary("THINGY_TGCLI_BIN", "tgcli")
}

fn mcp_binary() -> String {
    resolve_binary("THINGY_TGCLI_MCP_BIN", "tgcli-mcp")
}

fn release_platform() -> Result<(&'static str, &'static str)> {
    let os = match std::env::consts::OS {
        "linux" => "linux",
        "macos" => "darwin",
        other => bail!("Telegram binaries are not available for OS {other}."),
    };
    let arch = match std::env::consts::ARCH {
        "x86_64" => "amd64",
        "aarch64" => "arm64",
        other => bail!("Telegram binaries are not available for architecture {other}."),
    };
    Ok((os, arch))
}

/// Ensures `tgcli` and `tgcli-mcp` are available, downloading them from GitHub releases
/// into `<workspace>/.tgcli-bin` if they are not already installed.
pub(crate) async fn ensure_installed() -> Result<()> {
    if binary_present("THINGY_TGCLI_BIN", "tgcli")
        && binary_present("THINGY_TGCLI_MCP_BIN", "tgcli-mcp")
    {
        return Ok(());
    }

    INSTALLS.run(|()| install().boxed()).await
}

async fn install() -> Result<()> {
    let need_cli = !binary_present("THINGY_TGCLI_BIN", "tgcli");
    let need_mcp = !binary_present("THINGY_TGCLI_MCP_BIN", "tgcli-mcp");

    if !need_cli && !need_mcp {
        return Ok(());
    }

    let (os, arch) = release_platform()?;
    let dir = bin_dir();
    std::fs::create_dir_all(&dir).with_context(|| format!("could not create {}", dir.display()))?;
    let http = thingy_proto::https::client()
        .timeout(DOWNLOAD_TIMEOUT)
        .build()
        .context("could not build HTTP client for tgcli download")?;

    for (name, needed) in [("tgcli", need_cli), ("tgcli-mcp", need_mcp)] {
        if !needed {
            continue;
        }

        let url = format!("{RELEASE_DOWNLOAD_BASE}/{name}-{os}-{arch}");
        log::info!("telegram: downloading {name} from {url}");
        download_binary(&http, &url, &dir.join(name)).await?;
    }

    Ok(())
}

#[derive(Deserialize)]
struct Release {
    tag_name: String,
    assets: Vec<ReleaseAsset>,
}

#[derive(Deserialize)]
struct ReleaseAsset {
    name: String,
    browser_download_url: String,
    /// `sha256:` and the hash in hex.
    digest: Option<String>,
}

/// Newer binaries put in place, with the ones they replaced kept until `keep` or `undo`.
pub(crate) struct Update {
    pub(crate) version: String,
    replaced: Vec<PathBuf>,
    _done: oneshot::Sender<()>,
}

impl Update {
    /// Deletes the binaries the update replaced.
    pub(crate) fn keep(self) {
        for path in &self.replaced {
            if let Err(error) = std::fs::remove_file(old_binary(path)) {
                log::warn!("telegram: unable to delete an old binary: {error}");
            }
        }
    }

    /// Puts back the binaries the update replaced.
    pub(crate) fn undo(self) -> Result<()> {
        for path in &self.replaced {
            std::fs::rename(old_binary(path), path)
                .with_context(|| format!("could not restore {}", path.display()))?;
        }

        Ok(())
    }
}

fn old_binary(path: &Path) -> PathBuf {
    path.with_extension("old")
}

/// Puts the newest release in place of the binaries Thingy downloaded; `None` when they are
/// the newest, or when none of them is Thingy's to replace.
pub(crate) async fn update() -> Result<Option<Update>> {
    let (mut ready_tx, ready_rx) = oneshot::channel();
    tokio::spawn(async move {
        INSTALLS
            .run(|()| {
                async move {
                    if ready_tx.is_closed() {
                        return;
                    }

                    let (done_tx, done_rx) = oneshot::channel();
                    let result = tokio::select! {
                        biased;
                        () = ready_tx.closed() => return,
                        result = update_binaries(done_tx) => result,
                    };

                    if ready_tx.send(result).is_ok() {
                        let _ = done_rx.await;
                    }
                }
                .boxed()
            })
            .await;
    });

    ready_rx
        .await
        .context("tgcli update task stopped before answering")?
}

async fn update_binaries(done: oneshot::Sender<()>) -> Result<Option<Update>> {
    let installed: Vec<(&str, PathBuf)> = ["tgcli", "tgcli-mcp"]
        .into_iter()
        .map(|name| (name, bin_dir().join(name)))
        .filter(|(_, path)| path.is_file())
        .collect();

    if installed.is_empty() {
        return Ok(None);
    }

    let (os, arch) = release_platform()?;
    let http = thingy_proto::https::client()
        .timeout(DOWNLOAD_TIMEOUT)
        .user_agent("tgcli-updater")
        .build()
        .context("could not build HTTP client for the tgcli update")?;
    let release: Release = http
        .get(LATEST_RELEASE)
        .send()
        .await
        .and_then(reqwest::Response::error_for_status)
        .context("could not look for a newer tgcli")?
        .json()
        .await
        .context("could not read the newest tgcli release")?;
    let mut newer = Vec::new();

    for (name, path) in installed {
        let file = format!("{name}-{os}-{arch}");
        let asset = release
            .assets
            .iter()
            .find(|asset| asset.name == file)
            .with_context(|| format!("tgcli {} has no {file}", release.tag_name))?;
        let wanted = asset
            .digest
            .as_deref()
            .and_then(|digest| digest.strip_prefix("sha256:"))
            .with_context(|| format!("{file} has no checksum"))?;

        if sha256_of(&path).await? == wanted {
            continue;
        }

        let new = path.with_extension("new");
        download_binary(&http, &asset.browser_download_url, &new).await?;

        if sha256_of(&new).await? != wanted {
            let _ = tokio::fs::remove_file(&new).await;
            bail!("{file} does not match its checksum");
        }

        newer.push((new, path));
    }

    if newer.is_empty() {
        return Ok(None);
    }

    let mut update = Update {
        version: release.tag_name,
        replaced: Vec::new(),
        _done: done,
    };

    // Every file is checked by now, so the two change together.
    for (new, path) in newer {
        let swapped = std::fs::copy(&path, old_binary(&path))
            .and_then(|_| std::fs::rename(&new, &path))
            .with_context(|| format!("could not replace {}", path.display()));

        if let Err(error) = swapped {
            update.undo()?;
            return Err(error);
        }

        update.replaced.push(path);
    }

    Ok(Some(update))
}

async fn sha256_of(path: &Path) -> Result<String> {
    let bytes = tokio::fs::read(path)
        .await
        .with_context(|| format!("could not read {}", path.display()))?;
    Ok(hex::encode(Sha256::digest(&bytes)))
}

async fn download_binary(http: &reqwest::Client, url: &str, dest: &Path) -> Result<()> {
    let response = http
        .get(url)
        .send()
        .await
        .with_context(|| format!("could not download {url}"))?
        .error_for_status()
        .with_context(|| format!("download failed for {url}"))?;
    let bytes = response
        .bytes()
        .await
        .with_context(|| format!("could not read response from {url}"))?;
    let tmp = dest.with_extension("part");
    tokio::fs::write(&tmp, &bytes)
        .await
        .with_context(|| format!("could not write {}", tmp.display()))?;

    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        std::fs::set_permissions(&tmp, std::fs::Permissions::from_mode(0o755))
            .with_context(|| format!("could not chmod {}", tmp.display()))?;
    }

    tokio::fs::rename(&tmp, dest)
        .await
        .with_context(|| format!("could not install {}", dest.display()))?;
    Ok(())
}

/// The `Direct` stdio target for `tgcli-mcp --store <store_dir> --human`.
pub(crate) fn target(store_dir: &Path) -> Target {
    Target::Stdio(Stdio {
        command: mcp_binary(),
        args: vec![
            "--store".to_owned(),
            store_dir.to_string_lossy().into_owned(),
            "--human".to_owned(),
        ],
        env: Vec::new(),
        secrets: Vec::new(),
        place: McpPlace::Server,
        computer: None,
    })
}

#[derive(Debug, Clone, PartialEq)]
pub(crate) struct TelegramAccount {
    /// Its server row name, e.g. `telegram-1`.
    pub(crate) name: String,
    /// 1-based account offset (`1`, `2`, ...).
    pub(crate) offset: usize,
    /// Store directory (`/data/workspace/telegram1`, ...).
    pub(crate) store_dir: PathBuf,
    /// Human label such as `Alice (+15550001111)` or `+15550001111`.
    pub(crate) label: Option<String>,
}

impl TelegramAccount {
    pub(crate) fn display_label(&self) -> &str {
        self.label.as_deref().unwrap_or(&self.name)
    }
}

/// Extracts connected Telegram accounts from `mcp_servers` rows, oldest first.
pub(crate) fn accounts_from_rows(rows: &[McpServerRow]) -> Vec<TelegramAccount> {
    rows.iter()
        .filter(|row| row.credentials.is_some() && row.custom.is_none())
        .filter_map(|row| {
            let offset = telegram_offset(&row.name)?;
            let stored_dir = row
                .credentials
                .as_ref()
                .and_then(|c| c.get("store"))
                .and_then(Value::as_str)
                .filter(|s| !s.is_empty())
                .map(PathBuf::from)
                .unwrap_or_else(|| store_dir(offset));
            Some(TelegramAccount {
                name: row.name.clone(),
                offset,
                store_dir: stored_dir,
                label: row.address.clone().filter(|s| !s.is_empty()),
            })
        })
        .collect()
}

/// Picks the account `wanted` names by label or row name, else the first.
pub(crate) fn pick_account<'a>(
    accounts: &'a [TelegramAccount],
    wanted: Option<&str>,
) -> Result<&'a TelegramAccount, String> {
    let wanted = wanted.map(str::trim).filter(|w| !w.is_empty());
    let found = match wanted {
        None => accounts.first(),
        Some(wanted) => accounts.iter().find(|account| {
            account.name.eq_ignore_ascii_case(wanted)
                || account
                    .label
                    .as_deref()
                    .is_some_and(|label| label.eq_ignore_ascii_case(wanted))
        }),
    };
    found.ok_or_else(|| {
        if accounts.is_empty() {
            return "Telegram is not connected.".to_owned();
        }

        let known: Vec<&str> = accounts
            .iter()
            .map(TelegramAccount::display_label)
            .collect();
        format!(
            "No Telegram account {}. Use one of: {}.",
            wanted.unwrap_or_default(),
            known.join(", ")
        )
    })
}

/// Cached tools and instructions from the first connected Telegram account row.
pub(crate) fn cached_config(rows: &[McpServerRow]) -> Option<McpServerConfig> {
    rows.iter()
        .find(|row| row.credentials.is_some() && row.custom.is_none() && is_telegram(&row.name))
        .and_then(|row| serde_json::from_value::<McpServerConfig>(row.config.clone()).ok())
}

/// The Telegram tools as `ServerTool`s for Settings > Apps permissions.
pub(crate) fn server_tools(rows: &[McpServerRow]) -> Vec<ServerTool> {
    let Some(config) = cached_config(rows) else {
        return Vec::new();
    };
    config
        .cached_tools
        .iter()
        .filter(|def| !HIDDEN_TOOLS.contains(&def.name.as_str()))
        .map(|def| ServerTool {
            name: def.name.clone(),
            slug: ToolSlug::new(&custom_mcp::tool_name(TELEGRAM, &def.name)),
            hint: custom_mcp::hint_of(def),
        })
        .collect()
}

/// Builds the agent tools and server hints for all connected Telegram accounts.
pub(crate) fn telegram_tools(
    direct: &Arc<Direct>,
    accounts: &[TelegramAccount],
    defs: &[McpToolDef],
) -> (Vec<Arc<dyn Tool>>, ServerHints) {
    if accounts.is_empty() || defs.is_empty() {
        return (Vec::new(), ServerHints::new());
    }

    let mut tools: Vec<Arc<dyn Tool>> = Vec::with_capacity(defs.len());
    let mut said = ServerHints::new();

    for def in defs {
        if HIDDEN_TOOLS.contains(&def.name.as_str()) {
            continue;
        }

        let agent_name = custom_mcp::tool_name(TELEGRAM, &def.name);

        if let Some(hint) = custom_mcp::hint_of(def) {
            said.insert(ToolSlug::new(&agent_name), hint);
        }

        let mut description = def.description.clone().unwrap_or_default();
        let mut schema = def.input_schema.clone();

        if accounts.len() > 1 {
            add_account_arg(&mut schema, accounts);
            description.push_str(
                " Pass `account` to pick the Telegram account; IDs from one account only work in that account.",
            );
        }

        tools.push(Arc::new(TelegramTool {
            direct: direct.clone(),
            accounts: accounts.to_vec(),
            tool: def.name.clone(),
            name: agent_name,
            description,
            schema,
        }));
    }

    (tools, said)
}

fn add_account_arg(schema: &mut Value, accounts: &[TelegramAccount]) {
    let labels: Vec<&str> = accounts
        .iter()
        .map(TelegramAccount::display_label)
        .collect();
    let property = json!({
        "type": "string",
        "enum": labels,
        "description": format!(
            "Which Telegram account to use. Defaults to {}.",
            labels.first().copied().unwrap_or_default()
        ),
    });

    if !schema.is_object() {
        *schema = json!({"type": "object"});
    }

    let Some(object) = schema.as_object_mut() else {
        return;
    };
    let properties = object.entry("properties").or_insert_with(|| json!({}));

    if let Some(properties) = properties.as_object_mut() {
        properties.insert(ACCOUNT.to_owned(), property);
    }
}

struct TelegramTool {
    direct: Arc<Direct>,
    accounts: Vec<TelegramAccount>,
    tool: String,
    name: String,
    description: String,
    schema: Value,
}

#[async_trait]
impl Tool for TelegramTool {
    fn name(&self) -> &str {
        &self.name
    }

    fn description(&self) -> &str {
        &self.description
    }

    fn parameters(&self) -> Value {
        self.schema.clone()
    }

    async fn execute(&self, ctx: ToolContext<'_>) -> anyhow::Result<ToolResult> {
        let mut args = match ctx.args {
            Value::Object(map) => Value::Object(map),
            _ => json!({}),
        };
        let wanted = args
            .as_object_mut()
            .and_then(|map| map.remove(ACCOUNT))
            .and_then(|value| value.as_str().map(str::to_owned));
        let account = match pick_account(&self.accounts, wanted.as_deref()) {
            Ok(account) => account,
            Err(message) => return Ok(ToolResult::failure(ctx.tool_call_id, message)),
        };
        let from = if self.accounts.len() > 1 {
            format!("Account: {}\n", account.display_label())
        } else {
            String::new()
        };
        if let Err(error) = ensure_installed().await {
            log::warn!("telegram: unable to install tgcli-mcp: {error:#}");
            return Ok(ToolResult::failure(
                ctx.tool_call_id,
                format!("{from}Could not download Telegram support: {error}"),
            ));
        }

        let target = target(&account.store_dir);

        match self
            .direct
            .call(&account.name, &target, || None, &self.tool, args)
            .await
        {
            Ok(mut result) => {
                if !from.is_empty() {
                    result
                        .content
                        .insert(0, McpContent::Text(from.trim_end().to_owned()));
                }

                Ok(kept::tool_result(result, ctx.tool_call_id))
            }
            Err(error) => {
                log::warn!("telegram: {}/{} failed: {error:#}", account.name, self.tool);
                Ok(ToolResult::failure(
                    ctx.tool_call_id,
                    format!("{from}Telegram call failed: {error}"),
                ))
            }
        }
    }

    fn max_output_bytes(&self) -> usize {
        usize::MAX
    }

    fn max_output_lines(&self) -> usize {
        usize::MAX
    }

    fn humanize(&self, args: &Value) -> String {
        let tool = self.tool.replace('_', " ");

        if self.accounts.len() < 2 {
            return format!("Telegram: {tool}");
        }

        let wanted = args.get(ACCOUNT).and_then(Value::as_str);

        match pick_account(&self.accounts, wanted) {
            Ok(account) => format!("Telegram ({}): {tool}", account.display_label()),
            Err(_) => format!("Telegram: {tool}"),
        }
    }
}

// ---------- tgcli auth runner ----------

/// Outcome of `tgcli auth code`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum CodeOutcome {
    LoggedIn { user: Option<String> },
    PasswordRequired { hint: Option<String> },
}

#[derive(Deserialize)]
struct AuthResponse {
    status: Option<String>,
    user: Option<String>,
    hint: Option<String>,
}

/// Ensures `dir` exists with 0700 permissions on Unix.
pub(crate) fn ensure_store_dir(dir: &Path) -> Result<()> {
    std::fs::create_dir_all(dir).with_context(|| {
        format!(
            "could not create Telegram store directory {}",
            dir.display()
        )
    })?;

    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let _ = std::fs::set_permissions(dir, std::fs::Permissions::from_mode(0o700));
    }

    Ok(())
}

/// Step 1: request a login code for `phone`.
pub(crate) async fn cli_auth_start(store_dir: &Path, phone: &str) -> Result<()> {
    ensure_store_dir(store_dir)?;
    run_cli(store_dir, &["auth", "start", "--phone", phone], None).await?;
    Ok(())
}

/// Step 2: submit the login `code`.
pub(crate) async fn cli_auth_code(store_dir: &Path, code: &str) -> Result<CodeOutcome> {
    let stdout = run_cli(store_dir, &["auth", "code", code], None).await?;
    let parsed: AuthResponse =
        serde_json::from_str(stdout.trim()).context("unexpected response from tgcli auth code")?;

    match parsed.status.as_deref() {
        Some("password_required") => Ok(CodeOutcome::PasswordRequired {
            hint: parsed.hint.filter(|h| !h.trim().is_empty()),
        }),
        Some("logged_in") => Ok(CodeOutcome::LoggedIn {
            user: parsed.user.filter(|u| !u.trim().is_empty()),
        }),
        other => bail!(
            "unexpected Telegram login status: {}",
            other.unwrap_or("unknown")
        ),
    }
}

/// Step 3: submit the 2FA `password` via stdin.
pub(crate) async fn cli_auth_password(store_dir: &Path, password: &str) -> Result<Option<String>> {
    let stdout = run_cli(store_dir, &["auth", "password"], Some(password)).await?;
    let parsed: AuthResponse = serde_json::from_str(stdout.trim())
        .context("unexpected response from tgcli auth password")?;

    if parsed.status.as_deref() != Some("logged_in") {
        bail!(
            "unexpected Telegram 2FA status: {}",
            parsed.status.as_deref().unwrap_or("unknown")
        );
    }

    Ok(parsed.user.filter(|u| !u.trim().is_empty()))
}

/// Best-effort logout when removing an account.
pub(crate) async fn cli_auth_logout(store_dir: &Path) {
    if !store_dir.exists() {
        return;
    }

    if let Err(error) = run_cli(store_dir, &["auth", "logout"], None).await {
        log::debug!(
            "telegram: logout failed for {}: {error:#}",
            store_dir.display()
        );
    }
}

/// Formats the account display label from the Telegram user name and phone.
pub(crate) fn format_label(user: Option<&str>, phone: Option<&str>) -> Option<String> {
    let user = user.map(str::trim).filter(|s| !s.is_empty());
    let phone = phone.map(str::trim).filter(|s| !s.is_empty());

    match (user, phone) {
        (Some(user), Some(phone)) => Some(format!("{user} ({phone})")),
        (Some(user), None) => Some(user.to_owned()),
        (None, Some(phone)) => Some(phone.to_owned()),
        (None, None) => None,
    }
}

async fn run_cli(store_dir: &Path, args: &[&str], stdin_line: Option<&str>) -> Result<String> {
    let bin = cli_binary();
    let mut command = Command::new(&bin);
    command
        .arg("--store")
        .arg(store_dir)
        .arg("--json")
        .args(args)
        .env_clear()
        .envs(server_shell::command_env())
        .stdin(if stdin_line.is_some() {
            ProcessStdio::piped()
        } else {
            ProcessStdio::null()
        })
        .stdout(ProcessStdio::piped())
        .stderr(ProcessStdio::piped())
        .kill_on_drop(true);
    let mut child = command
        .spawn()
        .map_err(|error| anyhow!("{bin} could not start: {error}"))?;

    if let Some(line) = stdin_line
        && let Some(mut stdin) = child.stdin.take()
    {
        stdin.write_all(line.as_bytes()).await?;
        stdin.write_all(b"\n").await?;
        stdin.shutdown().await?;
    }

    let output = timeout(AUTH_TIMEOUT, child.wait_with_output())
        .await
        .map_err(|_| anyhow!("Telegram sign-in timed out."))??;
    let stdout = String::from_utf8_lossy(&output.stdout).into_owned();
    let stderr = String::from_utf8_lossy(&output.stderr).into_owned();

    if !output.status.success() {
        let message = extract_cli_error(&stderr)
            .or_else(|| extract_cli_error(&stdout))
            .unwrap_or_else(|| "Telegram sign-in failed.".to_owned());
        bail!("{message}");
    }

    Ok(stdout)
}

fn extract_cli_error(raw: &str) -> Option<String> {
    let trimmed = raw.trim();

    if trimmed.is_empty() {
        return None;
    }

    if let Ok(value) = serde_json::from_str::<Value>(trimmed)
        && let Some(msg) = value
            .get("error")
            .and_then(Value::as_str)
            .or_else(|| value.get("message").and_then(Value::as_str))
            .map(str::trim)
            .filter(|s| !s.is_empty())
    {
        return Some(msg.to_owned());
    }

    trimmed
        .lines()
        .rev()
        .find(|line| !line.trim().is_empty())
        .map(|line| {
            let line = line.trim();
            line.strip_prefix("Error:")
                .map(str::trim)
                .unwrap_or(line)
                .to_owned()
        })
}
