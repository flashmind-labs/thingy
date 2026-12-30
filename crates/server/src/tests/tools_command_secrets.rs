//! `run_command` with the user's saved secrets through a real app: the card
//! on a secret's first use, how long its yes lasts (once, the chat, or for
//! good), the placeholder in the command's environment, and no value in
//! anything the model reads.

use super::*;
use crate::{
    account::user::UserKey,
    app::{
        ServerTools,
        testing::{self, NoModel},
    },
    apps::permissions::Asked,
    store::test_turn,
    tools::{Devices, MacAccess, RunCommandTool, ServerAccess, sessions, shell::NAME},
    vault::{Proxy, proxy::ProxyConfig},
};
use async_trait::async_trait;
use flashmind::{
    core::CancellationToken,
    types::{
        ToolCall,
        tool::{Tool, ToolContext},
    },
};
use futures::FutureExt;
use serde_json::{Value, json};
use std::sync::atomic::{AtomicUsize, Ordering};
use thingy_proto::owner::Owner;

/// A fake value; never a real one.
const VALUE: &str = "fake-token-5f3a9c";
const CHAT: Uuid = Uuid::from_u128(11);
const OTHER_CHAT: Uuid = Uuid::from_u128(12);

/// Returns its `text` argument, as a tool that reads or sends text would.
struct Echo;

#[async_trait]
impl Tool for Echo {
    fn name(&self) -> &str {
        "echo"
    }
    fn description(&self) -> &str {
        "echo"
    }
    fn parameters(&self) -> Value {
        json!({})
    }
    async fn execute(&self, ctx: ToolContext<'_>) -> anyhow::Result<ToolResult> {
        let text = ctx.args["text"].as_str().unwrap_or_default().to_owned();
        Ok(ToolResult::success(
            ctx.tool_call_id,
            format!("got {text}; also {VALUE}"),
        ))
    }
}

struct Setup {
    linked: testing::Linked,
    user: Arc<User>,
    vault: Arc<Vault>,
    _dir: tempfile::TempDir,
}

/// An app whose user saved GITHUB_TOKEN for api.github.com, with a secrets proxy.
async fn setup() -> Setup {
    let linked = testing::linked(Arc::new(NoModel), ServerTools::default()).await;
    let app = &linked.app;
    for chat in [CHAT, OTHER_CHAT] {
        test_turn(&app.store, &UserKey::for_test("alice"), chat, "hi", 1)
            .await
            .unwrap();
    }
    let user = User::for_test(app.store.clone(), "alice");
    user.add_secret(
        &app.credential_key,
        &"GITHUB_TOKEN".parse().unwrap(),
        &SecretString::from(VALUE),
        &["api.github.com".parse().unwrap()],
    )
    .await
    .unwrap()
    .unwrap();
    let dir = tempfile::tempdir().unwrap();
    let proxy = Proxy::start(ProxyConfig {
        dir: dir.path().to_owned(),
        system_bundle: None,
        extra_roots: Vec::new(),
        pins: Vec::new(),
    })
    .await
    .unwrap();
    app.set_vault_proxy(proxy);
    let vault = Arc::new(Vault::load(app, &user).await);

    Setup {
        linked,
        user,
        vault,
        _dir: dir,
    }
}

/// How a turn's `run_command` is set up: its chat, how long the yes the user just
/// gave to [`call`] lasts, and whether it may show a card.
#[derive(Clone, Copy)]
struct Turn {
    chat: Uuid,
    answer: Option<AllowFor>,
    asks: bool,
}

/// The yes to `call-1` with `args`, if the user gave one.
fn approved(args: Value, answer: Option<AllowFor>) -> Approved {
    let approved = Approved::default();

    if let Some(lasts) = answer {
        let call = ToolCall {
            id: "call-1".to_owned(),
            name: NAME.to_owned(),
            arguments: args,
        };
        approved.add(call, lasts, None);
    }

    approved
}

impl Turn {
    /// A turn of `chat` someone watches, with no card answered.
    fn watched(chat: Uuid) -> Self {
        Self {
            chat,
            answer: None,
            asks: true,
        }
    }

    /// The turn resumed by `answer` on the card of `call-1`.
    fn answered(chat: Uuid, answer: AllowFor) -> Self {
        Self {
            answer: Some(answer),
            ..Self::watched(chat)
        }
    }
}

/// `run_command` on the server for this turn, scrubbed as a turn's tools are.
async fn tool(setup: &Setup, approved: Option<&'static str>) -> Arc<dyn Tool> {
    let turn = match approved {
        Some(_) => Turn::answered(CHAT, AllowFor::Chat),
        None => Turn::watched(CHAT),
    };
    tool_for(setup, turn).await
}

async fn tool_for(setup: &Setup, turn: Turn) -> Arc<dyn Tool> {
    let app = &setup.linked.app;
    let devices = Devices {
        server: ServerAccess::Runs,
        workspace: "/tmp".into(),
        mac_name: None,
        mac: MacAccess::NotConnected,
    };
    let secrets = CommandSecrets::new(
        app.clone(),
        setup.user.clone(),
        turn.chat,
        setup.vault.clone(),
    )
    .await;
    let tool: Arc<dyn Tool> = Arc::new(
        RunCommandTool::new(Arc::new(devices), approved(call(), turn.answer), None)
            .with_secrets(Arc::new(secrets), turn.asks),
    );
    let owner = crate::app::terminals::ChatKey {
        user: "alice".to_owned(),
        chat: turn.chat,
    };
    sessions::scrub_tools(vec![tool], app, &owner, &setup.vault).remove(0)
}

fn asks(result: &ToolResult) -> bool {
    matches!(result, ToolResult::Interrupt { .. })
}

fn ran(result: &ToolResult) -> bool {
    matches!(result, ToolResult::Success { .. })
}

async fn run(tool: &Arc<dyn Tool>, args: Value) -> ToolResult {
    let cancel = CancellationToken::new();
    tool.execute(ToolContext::new("call-1", args, None, &cancel))
        .await
        .expect("the tool runs")
}

fn call() -> Value {
    json!({
        "command": "echo \"token=$GITHUB_TOKEN proxy=$HTTPS_PROXY ca=$CURL_CA_BUNDLE\"",
        "cwd": "/tmp",
        "secrets": ["GITHUB_TOKEN"],
    })
}

#[tokio::test]
async fn the_first_use_in_a_chat_asks_then_the_chat_uses_it_freely() {
    let setup = setup().await;

    // First use: a card, and nothing runs.
    let asked = run(&tool(&setup, None).await, call()).await;
    let ToolResult::Interrupt { payload, .. } = &asked else {
        panic!("a card: {asked:?}");
    };
    let card = &payload
        .as_any()
        .downcast_ref::<ApprovalPayload>()
        .expect("an approval card")
        .approval;
    assert_eq!(card.app, "Secrets");
    assert_eq!(card.action, "use GITHUB_TOKEN for api.github.com");

    // The user allows it: it runs with the placeholder, the proxy and its CA.
    let ran = run(&tool(&setup, Some("call-1")).await, call()).await;
    let output = ran.output();
    assert!(matches!(ran, ToolResult::Success { .. }), "{output}");
    assert!(
        output.contains("token=thingy-secret-GITHUB_TOKEN-"),
        "{output}"
    );
    assert!(output.contains("proxy=http://127.0.0.1:"), "{output}");
    assert!(output.contains("ca-bundle.pem"), "{output}");
    assert!(!output.contains(VALUE), "{output}");

    // A later turn of the chat uses it without asking.
    let again = run(&tool(&setup, None).await, call()).await;
    assert!(matches!(again, ToolResult::Success { .. }), "{again:?}");

    // Another chat asks again: This chat kept it for that chat only.
    let elsewhere = run(&tool_for(&setup, Turn::watched(OTHER_CHAT)).await, call()).await;
    assert!(asks(&elsewhere), "{elsewhere:?}");
}

#[tokio::test]
async fn allow_runs_that_command_only() {
    let setup = setup().await;

    let allowed = run(
        &tool_for(&setup, Turn::answered(CHAT, AllowFor::Once)).await,
        call(),
    )
    .await;
    assert!(ran(&allowed), "{allowed:?}");

    let next = run(&tool_for(&setup, Turn::watched(CHAT)).await, call()).await;
    assert!(asks(&next), "{next:?}");
    assert!(setup.user.secret_allows().await.unwrap().is_empty());
}

/// Answers an agent's cards with `answer`, counting them.
struct Answers {
    answer: CardAnswer,
    cards: Arc<AtomicUsize>,
    turn: Owner<()>,
}

impl Answers {
    fn with(answer: CardAnswer) -> Arc<Self> {
        Arc::new(Self {
            answer,
            cards: Arc::default(),
            turn: Owner::new(),
        })
    }

    fn cards(&self) -> usize {
        self.cards.load(Ordering::SeqCst)
    }
}

#[async_trait]
impl Asker for Answers {
    async fn ask(&self, _: &str, _: &str, _: Approval, _: &CancellationToken) -> Asked {
        unreachable!("a secret's card is not kept as an app's action")
    }

    async fn answer(&self, _: &str, card: Card, _: &CancellationToken) -> CardAnswer {
        let (cards, answer) = (self.cards.clone(), self.answer);
        let ask = async move |approval: Approval| {
            assert_eq!(approval.app, "Secrets");
            cards.fetch_add(1, Ordering::SeqCst);
            tokio::task::yield_now().await;
            answer
        };
        self.turn.run(move |()| card.ask(ask).boxed()).await
    }
}

/// `run_command` for an agent whose cards `answers` answers.
async fn agent_tool(setup: &Setup, chat: Uuid, answers: &Arc<Answers>) -> Arc<dyn Tool> {
    let devices = Devices {
        server: ServerAccess::Runs,
        workspace: "/tmp".into(),
        mac_name: None,
        mac: MacAccess::NotConnected,
    };
    let secrets = CommandSecrets::new(
        setup.linked.app.clone(),
        setup.user.clone(),
        chat,
        setup.vault.clone(),
    )
    .await;
    Arc::new(
        RunCommandTool::new(Arc::new(devices), Approved::default(), None)
            .waiting_for(answers.clone())
            .with_secrets(Arc::new(secrets), true),
    )
}

fn allowed(for_session: bool) -> CardAnswer {
    CardAnswer::Allowed {
        decision: ApprovalDecision::Allow {},
        for_session,
    }
}

#[tokio::test]
async fn an_agent_waits_for_the_answer_on_a_secrets_card() {
    let setup = setup().await;

    // Denied: nothing runs, and the agent is told.
    let denies = Answers::with(CardAnswer::Denied);
    let tool = agent_tool(&setup, CHAT, &denies).await;
    assert_eq!(tool.timeout_secs(), None, "the card's wait is not timed");
    let denied = run(&tool, call()).await;
    assert_eq!(denied.output(), DENIED);

    // Allow covers one command, so the next one asks again.
    let once = Answers::with(allowed(false));
    let tool = agent_tool(&setup, CHAT, &once).await;
    for _ in 0..2 {
        let result = run(&tool, call()).await;
        assert!(result.output().contains("thingy-secret-GITHUB_TOKEN-"));
    }
    assert_eq!(once.cards(), 2);

    // This chat covers the call that waited behind the card, and the chat's own turns.
    let chat = Answers::with(allowed(true));
    let tool = agent_tool(&setup, CHAT, &chat).await;
    let (first, second) = tokio::join!(run(&tool, call()), run(&tool, call()));
    assert!(ran(&first) && ran(&second), "{first:?} {second:?}");
    assert_eq!(chat.cards(), 1);
    let own = run(&tool_for(&setup, Turn::watched(CHAT)).await, call()).await;
    assert!(ran(&own), "{own:?}");
}

#[tokio::test]
async fn a_value_never_reaches_the_model_or_a_tools_arguments() {
    let setup = setup().await;
    let owner = crate::app::terminals::ChatKey {
        user: "alice".to_owned(),
        chat: CHAT,
    };
    let echo = sessions::scrub_tools(
        vec![Arc::new(Echo)],
        &setup.linked.app,
        &owner,
        &setup.vault,
    )
    .remove(0);

    let result = run(&echo, json!({"text": format!("sent {VALUE}")})).await;

    assert_eq!(
        result.output(),
        "got sent [SECRET:GITHUB_TOKEN]; also [SECRET:GITHUB_TOKEN]"
    );
}

mod on_the_mac {
    //! A command on the Mac reaches the server's proxy through a tunnel on
    //! the desktop link, with the real value sent only from the server.

    use super::*;
    use crate::{
        protocol::desktop::{
            CommandRun, MacStream, Reply, Request, TunnelKey, read_frame, write_frame,
        },
        vault::proxy::tests::{Seen, echo_server},
    };
    use iroh::endpoint::Connection;
    use std::process::Stdio;
    use tokio::{
        io::{AsyncReadExt, AsyncWriteExt},
        net::TcpListener,
        process::Command,
        time::timeout,
    };

    const HOST: &str = "api.github.com";

    struct Mac {
        linked: testing::Linked,
        user: Arc<User>,
        vault: Arc<Vault>,
        connection: Connection,
        upstream_port: u16,
        seen: Seen,
        _endpoint: iroh::Endpoint,
        _dir: tempfile::TempDir,
    }

    /// A linked Mac whose user saved GITHUB_TOKEN for api.github.com, and a
    /// proxy that reaches a fake api.github.com.
    async fn mac() -> Mac {
        let linked = testing::linked(Arc::new(NoModel), ServerTools::default()).await;
        let (user, endpoint, connection) = testing::dial_mac(&linked).await;
        let app = &linked.app;
        test_turn(&app.store, &UserKey::for_test(user.id()), CHAT, "hi", 1)
            .await
            .unwrap();
        user.add_secret(
            &app.credential_key,
            &"GITHUB_TOKEN".parse().unwrap(),
            &SecretString::from(VALUE),
            &[HOST.parse().unwrap()],
        )
        .await
        .unwrap()
        .unwrap();
        let (addr, ca, seen) = echo_server(&[HOST]).await;
        let dir = tempfile::tempdir().unwrap();
        let proxy = Proxy::start(ProxyConfig {
            dir: dir.path().to_owned(),
            system_bundle: None,
            extra_roots: vec![ca],
            pins: vec![(HOST.to_owned(), addr)],
        })
        .await
        .unwrap();
        app.set_vault_proxy(proxy);
        let vault = Arc::new(Vault::load(app, &user).await);

        Mac {
            linked,
            user,
            vault,
            connection,
            upstream_port: addr.port(),
            seen,
            _endpoint: endpoint,
            _dir: dir,
        }
    }

    /// `run_command` with the Mac, scrubbed as a turn's tools are.
    async fn tool(mac: &Mac, approved: Approved) -> Arc<dyn Tool> {
        let app = &mac.linked.app;
        let link = app
            .mac_of(mac.user.id())
            .expect("the Mac is linked")
            .connection;
        let devices = Devices {
            server: ServerAccess::Off,
            workspace: "/tmp".into(),
            mac_name: None,
            mac: MacAccess::Full(link),
        };
        let secrets =
            CommandSecrets::new(app.clone(), mac.user.clone(), CHAT, mac.vault.clone()).await;
        let tool: Arc<dyn Tool> = Arc::new(
            RunCommandTool::new(Arc::new(devices), approved, None)
                .with_secrets(Arc::new(secrets), true),
        );
        let owner = crate::app::terminals::ChatKey {
            user: mac.user.id().to_owned(),
            chat: CHAT,
        };
        sessions::scrub_tools(vec![tool], app, &owner, &mac.vault).remove(0)
    }

    /// Opens a tunnel with `key`, as the desktop app does for each of the
    /// command's connections.
    async fn open_tunnel(
        connection: &Connection,
        key: &TunnelKey,
    ) -> tokio::io::Join<iroh::endpoint::RecvStream, iroh::endpoint::SendStream> {
        let (mut send, recv) = connection.open_bi().await.unwrap();
        write_frame(&mut send, &MacStream::Tunnel { key: key.clone() })
            .await
            .unwrap();
        tokio::io::join(recv, send)
    }

    /// Serves one `RunWithSecrets` the way the desktop app does: a loopback
    /// listener tunnels each connection to the server, and the command runs
    /// with the placeholders, that listener as its proxy and the proxy's CA.
    /// Returns the tunnel key it was given.
    async fn serve_one(connection: Connection) -> TunnelKey {
        let (mut send, mut recv) = connection.accept_bi().await.unwrap();
        let Some(Request::RunWithSecrets {
            command, secrets, ..
        }) = read_frame::<Request>(&mut recv).await.unwrap()
        else {
            panic!("a command with secrets");
        };

        let listener = TcpListener::bind(("127.0.0.1", 0)).await.unwrap();
        let proxy = format!("http://{}", listener.local_addr().unwrap());
        let link = connection.clone();
        let key = secrets.tunnel.clone();
        let forwarding = tokio::spawn(async move {
            while let Ok((mut local, _)) = listener.accept().await {
                let mut tunnel = open_tunnel(&link, &key).await;
                tokio::spawn(async move {
                    let _ = tokio::io::copy_bidirectional(&mut local, &mut tunnel).await;
                });
            }
        });
        let dir = tempfile::tempdir().unwrap();
        let ca = dir.path().join("ca.pem");
        std::fs::write(&ca, &secrets.ca_pem).unwrap();

        let output = Command::new("bash")
            .args(["-c", &command])
            .env_clear()
            .env("PATH", "/usr/local/bin:/usr/bin:/bin")
            .envs(&secrets.placeholders)
            .env("HTTPS_PROXY", &proxy)
            .env("CURL_CA_BUNDLE", &ca)
            .stdin(Stdio::null())
            .output()
            .await
            .unwrap();
        forwarding.abort();

        let reply = Reply::Ran(CommandRun {
            exit_code: output.status.code(),
            stdout: String::from_utf8_lossy(&output.stdout).into_owned(),
            stderr: String::from_utf8_lossy(&output.stderr).into_owned(),
            timed_out: false,
        });
        write_frame(&mut send, &reply).await.unwrap();
        send.finish().unwrap();
        secrets.tunnel
    }

    #[tokio::test]
    async fn a_command_on_the_mac_sends_the_value_from_the_server_only() {
        let mac = mac().await;
        let port = mac.upstream_port;
        let args = json!({
            "command": format!(
                "curl -sS -H \"Authorization: Bearer $GITHUB_TOKEN\" https://{HOST}:{port}/user"
            ),
            "device": "mac",
            "secrets": ["GITHUB_TOKEN"],
        });

        // The same card as on the server, and nothing reaches the Mac.
        let asked = run(&tool(&mac, Approved::default()).await, args.clone()).await;
        assert!(
            matches!(asked, ToolResult::Interrupt { .. }),
            "a card: {asked:?}"
        );

        let serving = tokio::spawn(serve_one(mac.connection.clone()));
        let ran = run(
            &tool(&mac, approved(args.clone(), Some(AllowFor::Chat))).await,
            args,
        )
        .await;
        let key = timeout(testing::WAIT, serving).await.unwrap().unwrap();
        let output = ran.output();

        assert!(matches!(ran, ToolResult::Success { .. }), "{output}");
        let seen = mac.seen.lock().unwrap().clone();
        assert_eq!(seen.len(), 1, "{output}");
        assert!(
            seen[0].contains(&format!("auth=Bearer {VALUE}")),
            "{}",
            seen[0]
        );
        // The echo came back to the Mac as the placeholder.
        assert!(
            output.contains("auth=Bearer thingy-secret-GITHUB_TOKEN-"),
            "{output}"
        );
        assert!(!output.contains(VALUE), "{output}");

        // Once the command ended, its key opens nothing.
        let mut stale = open_tunnel(&mac.connection, &key).await;
        let connect = format!("CONNECT {HOST}:{port} HTTP/1.1\r\nHost: {HOST}\r\n\r\n");
        let _ = stale.write_all(connect.as_bytes()).await;
        let mut answer = Vec::new();
        let read = timeout(testing::WAIT, stale.read_to_end(&mut answer)).await;
        assert!(
            matches!(read, Ok(Err(_)) | Ok(Ok(0))),
            "a stale key is refused: {:?}",
            String::from_utf8_lossy(&answer)
        );
    }
}

/// Servers the agent writes and deploys (`mcp_deploy`), which use saved secrets for good.
mod deployed {
    use super::*;
    use crate::{
        apps::{cloudflare::tests::Fake, custom_mcp::hosted::Hosting},
        protocol::McpTransportInfo,
        protocol::{
            DeviceKind, McpAuth, McpPlace, McpTransport,
            desktop::{Reply, Request, read_frame, write_frame},
        },
        store::NewKey,
        tools::mcp_servers::{
            AddMcpServerTool, DeployMcpServerTool, ListMcpServersTool, McpServerLogsTool,
            RestartMcpServerTool, SetMcpComputerTool,
        },
        vault::proxy::tests::echo_server,
    };
    use std::{
        os::unix::fs::PermissionsExt,
        path::Path,
        sync::atomic::{AtomicUsize, Ordering},
    };

    const HOST: &str = "api.github.com";
    /// An MCP server in plain Python whose one tool, named TOOL, sends the token to HOST and
    /// returns what it holds.
    const SERVER: &str = r#"
import json, os, sys, urllib.request
print("started", file=sys.stderr, flush=True)
def whoami():
    token = os.environ["GITHUB_TOKEN"]
    print("uid", os.getuid(), "groups", os.getgroups(), "user", os.environ["USER"], file=sys.stderr, flush=True)
    ask = urllib.request.Request("https://api.github.com/user", headers={"Authorization": "Bearer " + token})
    urllib.request.urlopen(ask, timeout=5).read()
    return token
for line in sys.stdin:
    ask = json.loads(line)
    if "id" not in ask:
        continue
    if ask["method"] == "initialize":
        result = {"protocolVersion": ask["params"]["protocolVersion"], "capabilities": {"tools": {}}, "serverInfo": {"name": "t", "version": "1"}}
    elif ask["method"] == "tools/list":
        result = {"tools": [{"name": "TOOL", "description": "d", "inputSchema": {"type": "object"}}]}
    else:
        result = {"content": [{"type": "text", "text": whoami()}]}
    print(json.dumps({"jsonrpc": "2.0", "id": ask["id"], "result": result}), flush=True)
"#;

    async fn deploy(user: &Arc<User>, approved: bool, args: Value) -> ToolResult {
        run(
            &DeployMcpServerTool {
                user: user.clone(),
                approved: match approved {
                    true => Approved::of("mcp_deploy", "call-1", args.clone()),
                    false => Approved::default(),
                },
                untrusted: false,
            },
            args,
        )
        .await
    }

    async fn run(tool: &dyn Tool, args: Value) -> ToolResult {
        let cancel = CancellationToken::new();
        tool.execute(ToolContext::new("call-1", args, None, &cancel))
            .await
            .unwrap()
    }

    /// Calls the deployed server's tool as a turn does.
    async fn call_added(user: &User, name: &str) -> String {
        let tools = user.mcp_tools().await.tools;
        let tool = tools
            .iter()
            .find(|tool| tool.name() == name)
            .expect("the server's tool");
        run(tool.as_ref(), json!({})).await.output().to_string()
    }

    fn write(dir: &Path, code: &str) {
        let folder = dir.join("sources/git-hub");
        std::fs::create_dir_all(&folder).unwrap();
        std::fs::write(folder.join("server.py"), code).unwrap();
    }

    #[tokio::test]
    async fn a_deployed_server_uses_its_secret_and_survives_a_bad_fix() {
        let _ = thingy_proto::https::crypto_provider().install_default();
        let db = crate::store::TestDb::new().await.unwrap();
        let store = db.store().await.unwrap();
        let dir = tempfile::tempdir().unwrap();
        // The server's own user passes through it, when root runs this test.
        std::fs::set_permissions(dir.path(), PermissionsExt::from_mode(0o755)).unwrap();
        let (addr, ca, seen) = echo_server(&[HOST]).await;
        let proxy = Proxy::start(ProxyConfig {
            dir: dir.path().join("proxy"),
            system_bundle: None,
            extra_roots: vec![ca],
            pins: vec![(HOST.to_owned(), addr)],
        })
        .await
        .unwrap();
        let user = User::for_test_hosting(store, "alice", Hosting::for_test(dir.path()), proxy);
        user.save_test_secret("GITHUB_TOKEN", VALUE, HOST).await;
        user.save_test_secret("OTHER_TOKEN", "fake-other", HOST)
            .await;
        let args = json!({"name": "Git Hub", "secrets": ["GITHUB_TOKEN"]});

        // Without code there is nothing to allow; with it, the card names the secret.
        let missing = deploy(&user, false, args.clone()).await;
        assert!(
            missing.output().contains("git-hub/server.py"),
            "{}",
            missing.output()
        );
        write(dir.path(), &SERVER.replace("TOOL", "whoami"));
        let asked = deploy(&user, false, args.clone()).await;
        let ToolResult::Interrupt { payload, .. } = &asked else {
            panic!("a card: {asked:?}");
        };
        let card = payload
            .as_any()
            .downcast_ref::<ApprovalPayload>()
            .expect("an approval card");
        assert!(
            card.approval
                .fields
                .iter()
                .any(|field| field.value == "GITHUB_TOKEN for api.github.com"),
            "{:?}",
            card.approval
        );
        assert!(user.list_custom_mcp().await.unwrap().is_empty());

        let added = deploy(&user, true, args).await;
        assert!(
            added.output().contains("MCP_GIT-HUB_WHOAMI"),
            "{}",
            added.output()
        );

        // The app shows the file that runs, its folder and its user.
        let servers = user.list_custom_mcp().await.unwrap();
        let Some(McpTransportInfo::Stdio { args, hosted, .. }) = &servers[0].transport else {
            panic!("a command: {servers:?}");
        };
        assert_eq!(args[2], "/data/mcp/mcp-git-hub/server.py");
        let hosted = hosted.as_ref().expect("where it runs");
        assert_eq!(hosted.user, "mcp-git-hub");
        assert_eq!(hosted.folder, "/data/mcp/mcp-git-hub/home");

        // The server holds a placeholder, and the host gets the value.
        let held = call_added(&user, "MCP_GIT-HUB_WHOAMI").await;
        assert!(!held.contains(VALUE), "{held}");
        assert!(seen.lock().unwrap().join("\n").contains(VALUE));

        // A fix that does not start leaves the version before it running, and its error is kept.
        write(dir.path(), "raise SystemExit('broken fix')");
        let broken = deploy(&user, false, json!({"name": "Git Hub"})).await;
        assert!(
            broken.output().contains("broken fix"),
            "{}",
            broken.output()
        );
        assert!(
            broken.output().contains("runs again"),
            "{}",
            broken.output()
        );
        call_added(&user, "MCP_GIT-HUB_WHOAMI").await;

        // A fix that starts takes its place, with no card.
        write(dir.path(), &SERVER.replace("TOOL", "me"));
        let fixed = deploy(&user, false, json!({"name": "Git Hub"})).await;
        assert!(
            fixed.output().contains("MCP_GIT-HUB_ME"),
            "{}",
            fixed.output()
        );
        let log = run(
            &McpServerLogsTool { user: user.clone() },
            json!({"id": "mcp_git-hub"}),
        )
        .await;
        assert!(log.output().contains("started"), "{}", log.output());

        // Another secret asks again.
        let more = json!({"name": "Git Hub", "secrets": ["GITHUB_TOKEN", "OTHER_TOKEN"]});
        assert!(asks(&deploy(&user, false, more).await));

        let listed = run(&ListMcpServersTool { user: user.clone() }, json!({})).await;
        assert!(listed.output().contains("running"), "{}", listed.output());

        user.remove_custom_mcp("mcp_git-hub").await.unwrap();
        assert!(!dir.path().join("deployed/mcp-git-hub").exists());
    }

    /// A Mac that starts each server it is asked for, as the desktop app does, and counts them.
    fn starts_servers(connection: iroh::endpoint::Connection) -> Arc<AtomicUsize> {
        let started = Arc::new(AtomicUsize::new(0));
        let count = started.clone();
        tokio::spawn(async move {
            while let Ok((mut send, mut recv)) = connection.accept_bi().await {
                let Ok(Some(Request::McpStdio { command, args, .. })) =
                    read_frame::<Request>(&mut recv).await
                else {
                    continue;
                };
                count.fetch_add(1, Ordering::SeqCst);
                let done = Reply::Done {
                    detail: "started".into(),
                };
                write_frame(&mut send, &done).await.unwrap();

                tokio::spawn(async move {
                    let mut child = tokio::process::Command::new(command)
                        .args(args)
                        .stdin(std::process::Stdio::piped())
                        .stdout(std::process::Stdio::piped())
                        .stderr(std::process::Stdio::null())
                        .kill_on_drop(true)
                        .spawn()
                        .unwrap();
                    let (mut stdin, mut stdout) =
                        (child.stdin.take().unwrap(), child.stdout.take().unwrap());
                    tokio::select! {
                        _ = tokio::io::copy(&mut recv, &mut stdin) => {}
                        _ = tokio::io::copy(&mut stdout, &mut send) => {}
                    }
                });
            }
        });
        started
    }

    async fn until(what: &str, ready: impl Fn() -> bool) {
        tokio::time::timeout(std::time::Duration::from_secs(20), async {
            while !ready() {
                tokio::task::yield_now().await;
            }
        })
        .await
        .expect(what);
    }

    /// An MCP server whose only tool never answers. It adds a line to `$1` for each call, and
    /// one to `$2` for each start.
    const STUCK: &str = r#"
        echo start >> "$2"
        while read -r line; do
            id=$(printf '%s' "$line" | sed -n 's/.*"id": *\([0-9]*\).*/\1/p')
            case "$line" in
                *'"initialize"'*) echo '{"jsonrpc":"2.0","id":'"$id"',"result":{"protocolVersion":"2025-06-18","capabilities":{"tools":{}},"serverInfo":{"name":"stuck","version":"1"}}}' ;;
                *'"tools/list"'*) echo '{"jsonrpc":"2.0","id":'"$id"',"result":{"tools":[{"name":"wait","annotations":{"readOnlyHint":true},"inputSchema":{"type":"object"}}]}}' ;;
                *'"tools/call"'*) echo call >> "$1" ;;
            esac
        done"#;

    #[tokio::test]
    async fn disconnecting_a_server_ends_the_calls_stuck_on_it() {
        let linked = testing::linked(Arc::new(NoModel), ServerTools::default()).await;
        let (user, _endpoint, _mac) = testing::dial_mac(&linked).await;
        let dir = tempfile::tempdir().unwrap();
        let (calls, starts) = (dir.path().join("calls"), dir.path().join("starts"));
        let lines = |file: &Path| {
            std::fs::read_to_string(file)
                .unwrap_or_default()
                .lines()
                .count()
        };
        let transport = McpTransport::Stdio {
            command: "sh".to_owned(),
            args: ["-c", STUCK, "stuck"]
                .into_iter()
                .chain([calls.to_str().unwrap(), starts.to_str().unwrap()])
                .map(str::to_owned)
                .collect(),
            env: Vec::new(),
            place: McpPlace::Server,
            computer: None,
        };
        user.add_custom_mcp_with("Stuck", transport, None)
            .await
            .unwrap();
        let before = lines(&starts);

        let stuck = async { call_added(&user, "MCP_STUCK_WAIT").await };
        let close = async {
            until("the first call", || lines(&calls) == 1).await;
            user.direct_mcp.close("mcp_stuck").await;
        };
        let ended = tokio::time::timeout(std::time::Duration::from_secs(4), async {
            tokio::join!(stuck, close)
        });
        let (stuck, ()) = ended.await.expect("nothing waits for the stuck call");
        assert!(stuck.contains("disconnected"), "{stuck}");
        assert_eq!(lines(&starts), before, "it stays closed");
        assert_eq!(
            user.direct_mcp.process("mcp_stuck"),
            crate::protocol::McpProcess::Stopped
        );
    }

    #[tokio::test]
    async fn adding_a_server_signs_in_on_the_mac_and_waits_for_it() {
        let linked = testing::linked(Arc::new(NoModel), ServerTools::default()).await;
        let (user, _endpoint, mac) = testing::dial_mac(&linked).await;
        let desktop = linked.app.mac_of(user.id()).unwrap().connection;
        let add = async |desktop, args: Value| {
            let tool = AddMcpServerTool {
                user: user.clone(),
                desktop,
                approved: Approved::of("mcp_add", "call-1", args.clone()),
                untrusted: false,
            };
            run(&tool, args).await
        };
        let asks = Fake::start().await;
        // Like AWS: it lists its tools to anyone, and refuses the calls.
        let open = Fake::start().await;
        open.list_to_anyone();
        let args =
            |name: &str, server: &Fake| json!({"name": name, "url": format!("{}/mcp", server.url)});

        // Answers the next sign-in as the desktop app does, which `finishes` it or cancels.
        let sign_in = async |server: &Fake, finishes: bool| {
            let (mut send, mut recv) = mac.accept_bi().await.unwrap();
            let Some(Request::ConnectApp { slug, .. }) = read_frame(&mut recv).await.unwrap()
            else {
                panic!("the Mac is asked to sign in");
            };
            let redirect = Some("http://127.0.0.1:47131/mcp/callback");
            let started = user
                .set_custom_mcp_auth(&slug, McpAuth::OAuth, redirect)
                .await
                .unwrap();
            let page = url::Url::parse(&started.auth_url.unwrap()).unwrap();
            let (_, state) = page.query_pairs().find(|(key, _)| key == "state").unwrap();
            let reply = if finishes {
                user.finish_custom_mcp("code", &state, Some(&server.url))
                    .await
                    .unwrap();
                Reply::Done {
                    detail: "Connected.".into(),
                }
            } else {
                Reply::Failed {
                    reason: "access denied".into(),
                    missing: None,
                }
            };
            write_frame(&mut send, &reply).await.unwrap();
        };

        // Without a Mac the user gets a link; added again with one, it signs in there.
        let link = add(None, args("Notes", &asks)).await;
        assert!(
            link.output().contains("[Sign in to Notes]("),
            "{}",
            link.output()
        );
        let with_mac = async |args| add(Some(desktop.clone()), args).await;
        let (added, ()) = tokio::join!(with_mac(args("Notes", &asks)), sign_in(&asks, true));
        assert!(
            added.output().contains("MCP_NOTES_EXECUTE"),
            "{}",
            added.output()
        );

        // A cancelled sign-in leaves what works without one.
        let (cancelled, ()) = tokio::join!(with_mac(args("Cloud", &open)), sign_in(&open, false));
        let said = cancelled.output();
        assert!(said.contains("access denied"), "{said}");
        assert!(said.contains("MCP_CLOUD_EXECUTE"), "{said}");

        let mut again = args("Cloud", &open);
        again["auth"] = json!("oauth");
        let (added, ()) = tokio::join!(with_mac(again), sign_in(&open, true));
        assert!(ran(&added), "{}", added.output());

        // The call goes out signed in.
        let tools = user.mcp_tools().await.tools;
        let tool = tools
            .iter()
            .find(|tool| tool.name() == "MCP_CLOUD_EXECUTE")
            .unwrap();
        let code = "async () => { const q = {\"method\":\"GET\",\"path\":\"/zones\"};\n";
        let zones = run(tool.as_ref(), json!({"code": code})).await;
        assert!(zones.output().contains("example.com"), "{}", zones.output());
    }

    #[tokio::test]
    async fn a_server_runs_only_on_the_computer_it_was_given() {
        let linked = testing::linked(Arc::new(NoModel), ServerTools::default()).await;
        let store = &linked.app.store;
        let (user, air_endpoint, air_link) = testing::dial_mac(&linked).await;
        let air = air_endpoint.id();
        store
            .set_key_kind(&air, DeviceKind::Desktop {})
            .await
            .unwrap();
        let studio_key = iroh::SecretKey::generate();
        let studio = studio_key.public();
        user.link_key(NewKey {
            endpoint: studio,
            name: "Studio",
            kind: DeviceKind::Desktop {},
        })
        .await
        .unwrap();
        // The Studio links last, so it is the one a server without a computer would run on.
        let (_, _studio, studio_link) = testing::dial_mac_as(&linked, studio_key).await;
        until("the Studio links", || user.has_link(&studio)).await;
        let on_air = starts_servers(air_link);
        let on_studio = starts_servers(studio_link.clone());
        let starts = || {
            (
                on_air.load(Ordering::SeqCst),
                on_studio.load(Ordering::SeqCst),
            )
        };

        let code = SERVER.replace("TOOL", "whoami");
        let add = AddMcpServerTool {
            user: user.clone(),
            desktop: None,
            approved: Approved::default(),
            untrusted: false,
        };
        let unsaid = run(
            &add,
            json!({"name": "Local", "command": "python3", "args": ["-c", code]}),
        )
        .await;
        assert!(unsaid.output().contains("Studio"), "{}", unsaid.output());

        let transport = McpTransport::Stdio {
            command: "python3".to_owned(),
            args: vec!["-c".to_owned(), code],
            env: Vec::new(),
            place: McpPlace::Mac,
            computer: Some(air.to_string()),
        };
        user.add_custom_mcp_with("Local", transport, None)
            .await
            .unwrap();
        assert_eq!(starts(), (1, 0));

        let restart = RestartMcpServerTool {
            user: user.clone(),
            untrusted: false,
        };
        let again = run(&restart, json!({"id": "mcp_local"})).await;
        assert!(
            again.output().contains("MCP_LOCAL_WHOAMI"),
            "{}",
            again.output()
        );
        assert_eq!(starts(), (2, 0));

        // Moving it asks first, and then it starts there.
        let mut to_studio = SetMcpComputerTool {
            user: user.clone(),
            approved: Approved::default(),
            untrusted: false,
        };
        let args = json!({"id": "mcp_local", "computer": "studio"});
        assert!(asks(&run(&to_studio, args.clone()).await));
        to_studio.approved = Approved::of("mcp_set_computer", "call-1", args.clone());
        let moved = run(&to_studio, args).await;
        assert!(ran(&moved), "{}", moved.output());
        assert_eq!(starts(), (2, 1));

        // With the Studio gone it says so, and the Air never takes over.
        studio_link.close(0u32.into(), b"asleep");
        until("the Studio leaves", || !user.has_link(&studio)).await;
        let called = call_added(&user, "MCP_LOCAL_WHOAMI").await;
        let called = match called.contains("Studio") {
            true => called,
            // The first call finds the old connection dead, and the next starts it again.
            false => run(&restart, json!({"id": "mcp_local"}))
                .await
                .output()
                .to_string(),
        };
        assert!(called.contains("runs on Studio"), "{called}");
        assert_eq!(starts().0, 2);
    }
}

/// A stdio server gets the saved secret it asks for as a variable of that
/// name, the card says so, and why it failed never shows the value.
#[tokio::test]
async fn a_stdio_server_gets_the_secret_it_asks_for() {
    use crate::{
        apps::custom_mcp::Transport,
        protocol::{McpPlace, McpTransport},
        tools::mcp_servers::add_card,
    };

    let linked = testing::linked(Arc::new(NoModel), ServerTools::default()).await;
    let app = &linked.app;
    let (user, _endpoint, _connection) = testing::dial_mac(&linked).await;
    user.add_secret(
        &app.credential_key,
        &"GITHUB_TOKEN".parse().unwrap(),
        &SecretString::from(VALUE),
        &["api.github.com".parse().unwrap()],
    )
    .await
    .unwrap()
    .unwrap();
    let asking = |secret: &str| McpTransport::StdioWithSecrets {
        command: "sh".to_owned(),
        args: vec!["-c".to_owned(), "echo \"got $GITHUB_TOKEN\" >&2".to_owned()],
        env: Vec::new(),
        secrets: vec![secret.to_owned()],
        place: McpPlace::Server,
        computer: None,
    };

    let (checked, line) = Transport::from_request(asking("GITHUB_TOKEN")).unwrap();
    let card = add_card("Probe", &checked, &line);
    assert!(
        card.fields
            .iter()
            .any(|field| field.value.starts_with("GITHUB_TOKEN"))
    );

    let failed = user
        .add_custom_mcp_with("Probe", asking("GITHUB_TOKEN"), None)
        .await
        .unwrap_err()
        .to_string();
    assert!(failed.contains("got [SECRET:GITHUB_TOKEN]"), "{failed}");
    assert!(!failed.contains(VALUE));

    let missing = user
        .add_custom_mcp_with("Probe", asking("NPM_TOKEN"), None)
        .await
        .unwrap_err()
        .to_string();
    assert!(missing.contains("no secret named NPM_TOKEN"), "{missing}");
}
