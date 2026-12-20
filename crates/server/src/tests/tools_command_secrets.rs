//! `run_command` with the user's saved secrets through a real app: the card
//! on a secret's first use in a chat, the placeholder in the command's
//! environment, and no value in anything the model reads.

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
    test_turn(&app.store, &UserKey::for_test("alice"), CHAT, "hi", 1)
        .await
        .unwrap();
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

/// `run_command` on the server for this turn, scrubbed as a turn's tools are.
async fn tool(setup: &Setup, approved: Option<&str>) -> Arc<dyn Tool> {
    let app = &setup.linked.app;
    let devices = Devices {
        server: ServerAccess::Runs,
        workspace: "/tmp".into(),
        mac_name: None,
        mac: MacAccess::NotConnected,
    };
    let secrets =
        CommandSecrets::new(app.clone(), setup.user.clone(), CHAT, setup.vault.clone()).await;
    let tool: Arc<dyn Tool> = Arc::new(
        RunCommandTool::new(Arc::new(devices), approved.map(str::to_owned), None)
            .with_secrets(Arc::new(secrets)),
    );
    let owner = crate::app::terminals::ChatKey {
        user: "alice".to_owned(),
        chat: CHAT,
    };
    sessions::scrub_tools(vec![tool], app, &owner, &setup.vault).remove(0)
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
}

#[tokio::test]
async fn an_unknown_secret_or_the_mac_is_refused() {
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
