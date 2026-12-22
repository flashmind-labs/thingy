//! `run_command` with the user's saved secrets through a real app: the card
//! on a secret's first use, how long its yes lasts (once, the chat, or for
//! good), the placeholder in the command's environment, and no value in
//! anything the model reads.

use super::*;
use crate::{
    account::user::UserKey,
    app::{ServerTools, testing},
    store::test_turn,
    tools::{Devices, MacAccess, RunCommandTool, ServerAccess, sessions},
    vault::{Proxy, proxy::ProxyConfig},
};
use async_trait::async_trait;
use flashmind::{
    core::CancellationToken,
    types::{
        CompletionRequest, CompletionStream, LlmProvider, Provider,
        tool::{Tool, ToolContext},
    },
};
use serde_json::{Value, json};

/// A fake value; never a real one.
const VALUE: &str = "fake-token-5f3a9c";
const CHAT: Uuid = Uuid::from_u128(11);
const OTHER_CHAT: Uuid = Uuid::from_u128(12);

struct NoModel;

#[async_trait]
impl LlmProvider for NoModel {
    fn name(&self) -> &str {
        "none"
    }
    fn provider(&self) -> Provider {
        Provider::OpenAi
    }
    fn complete(&self, _request: CompletionRequest) -> CompletionStream {
        unreachable!("these tests make no model calls")
    }
}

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

/// How a turn's `run_command` is set up: its chat, the call the user just
/// allowed and how long that yes lasts, and whether it may show a card.
#[derive(Clone, Copy)]
struct Turn {
    chat: Uuid,
    approved: Option<&'static str>,
    answer: AllowFor,
    asks: bool,
}

impl Turn {
    /// A turn of `chat` someone watches, with no card answered.
    fn watched(chat: Uuid) -> Self {
        Self {
            chat,
            approved: None,
            answer: AllowFor::Once,
            asks: true,
        }
    }

    /// The turn resumed by `answer` on the card of `call-1`.
    fn answered(chat: Uuid, answer: AllowFor) -> Self {
        Self {
            approved: Some("call-1"),
            answer,
            ..Self::watched(chat)
        }
    }

    /// A routine's run or an agent, which shows no card.
    fn unwatched(chat: Uuid) -> Self {
        Self {
            asks: false,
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
        turn.answer,
    )
    .await;
    let tool: Arc<dyn Tool> = Arc::new(
        RunCommandTool::new(Arc::new(devices), turn.approved.map(str::to_owned), None)
            .with_secrets(Arc::new(secrets), turn.asks),
    );
    let owner = crate::app::terminals::ChatKey {
        user: "alice".to_owned(),
        chat: turn.chat,
    };
    sessions::scrub_tools(vec![tool], app, &owner, &setup.vault).remove(0)
}

/// Gives GITHUB_TOKEN `hosts` and loads the turn's secrets again.
async fn rehost(setup: &mut Setup, hosts: &[&str]) {
    let app = setup.linked.app.clone();
    let hosts: Vec<_> = hosts.iter().map(|host| host.parse().unwrap()).collect();
    setup
        .user
        .update_secret(
            &app.credential_key,
            "GITHUB_TOKEN",
            crate::store::SecretChange {
                hosts: Some(&hosts),
                value: None,
            },
        )
        .await
        .unwrap()
        .unwrap();
    setup.vault = Arc::new(Vault::load(&app, &setup.user).await);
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
async fn the_model_reads_names_and_hosts_never_values() {
    let setup = setup().await;
    let tool = tool(&setup, None).await;
    let told = format!("{}{}", tool.description(), tool.parameters());

    assert!(told.contains("GITHUB_TOKEN (api.github.com)"), "{told}");
    assert!(told.contains("\"secrets\""), "{told}");
    assert!(told.contains("Never print, save or send"), "{told}");
    assert!(!told.contains(VALUE));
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

#[tokio::test]
async fn always_lets_every_chat_routine_and_agent_use_it_until_taken_back() {
    let mut setup = setup().await;

    // Without an Always, a routine or an agent is refused, never asked.
    let refused = run(&tool_for(&setup, Turn::unwatched(CHAT)).await, call()).await;
    assert!(matches!(refused, ToolResult::Failure { .. }), "{refused:?}");
    assert!(
        refused.output().contains("GITHUB_TOKEN for api.github.com"),
        "{refused:?}"
    );

    // The user answers the card with Always.
    let allowed = run(
        &tool_for(&setup, Turn::answered(CHAT, AllowFor::Always)).await,
        call(),
    )
    .await;
    assert!(ran(&allowed), "{allowed:?}");
    let saved = setup.user.secret_allows().await.unwrap();
    assert_eq!(
        saved
            .iter()
            .map(|allow| (allow.name.as_str(), allow.host.as_str()))
            .collect::<Vec<_>>(),
        [("GITHUB_TOKEN", "api.github.com")]
    );

    // A second chat, a routine and an agent use it without asking.
    let other = run(&tool_for(&setup, Turn::watched(OTHER_CHAT)).await, call()).await;
    assert!(ran(&other), "{other:?}");
    let routine = run(&tool_for(&setup, Turn::unwatched(OTHER_CHAT)).await, call()).await;
    assert!(ran(&routine), "{routine:?}");

    // A host added to the secret since asks again for the new host.
    rehost(&mut setup, &["api.github.com", "uploads.github.com"]).await;
    let asked = run(&tool_for(&setup, Turn::watched(OTHER_CHAT)).await, call()).await;
    assert!(asks(&asked), "{asked:?}");

    // Back to its first host it runs; taken back in Settings, it asks again.
    rehost(&mut setup, &["api.github.com"]).await;
    let back = run(&tool_for(&setup, Turn::watched(OTHER_CHAT)).await, call()).await;
    assert!(ran(&back), "{back:?}");
    assert!(
        setup
            .user
            .forget_secret_allow("GITHUB_TOKEN", "api.github.com")
            .await
            .unwrap()
    );
    let forgotten = run(&tool_for(&setup, Turn::watched(OTHER_CHAT)).await, call()).await;
    assert!(asks(&forgotten), "{forgotten:?}");
}

#[tokio::test]
async fn an_unknown_secret_or_a_session_is_refused() {
    let setup = setup().await;
    let tool = tool(&setup, None).await;

    let unknown = run(
        &tool,
        json!({"command": "true", "cwd": "/tmp", "secrets": ["NOPE"]}),
    )
    .await;
    assert!(
        unknown.output().contains("no secret named NOPE"),
        "{unknown:?}"
    );

    let interactive = run(
        &tool,
        json!({"command": "true", "secrets": ["GITHUB_TOKEN"], "interactive": true}),
    )
    .await;
    assert!(
        interactive.output().contains("leave out interactive"),
        "{interactive:?}"
    );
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
    async fn tool(mac: &Mac, approved: Option<&str>) -> Arc<dyn Tool> {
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
        let answer = match approved {
            Some(_) => AllowFor::Chat,
            None => AllowFor::Once,
        };
        let secrets = CommandSecrets::new(
            app.clone(),
            mac.user.clone(),
            CHAT,
            mac.vault.clone(),
            answer,
        )
        .await;
        let tool: Arc<dyn Tool> = Arc::new(
            RunCommandTool::new(Arc::new(devices), approved.map(str::to_owned), None)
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
        let asked = run(&tool(&mac, None).await, args.clone()).await;
        assert!(
            matches!(asked, ToolResult::Interrupt { .. }),
            "a card: {asked:?}"
        );

        let serving = tokio::spawn(serve_one(mac.connection.clone()));
        let ran = run(&tool(&mac, Some("call-1")).await, args).await;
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

    #[tokio::test]
    async fn a_brew_install_or_a_session_takes_no_secrets_on_the_mac() {
        let mac = mac().await;
        let tool = tool(&mac, Some("call-1")).await;

        let brew = run(
            &tool,
            json!({"command": "brew install gh", "device": "mac", "secrets": ["GITHUB_TOKEN"]}),
        )
        .await;
        assert!(brew.output().contains("does not take secrets"), "{brew:?}");

        let interactive = run(
            &tool,
            json!({
                "command": "gh auth login",
                "device": "mac",
                "secrets": ["GITHUB_TOKEN"],
                "interactive": true,
            }),
        )
        .await;
        assert!(
            interactive.output().contains("leave out interactive"),
            "{interactive:?}"
        );
    }
}
