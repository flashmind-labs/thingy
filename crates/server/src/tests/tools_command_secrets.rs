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
    store::test_turn,
    tools::sessions,
    vault::{Proxy, proxy::ProxyConfig},
};
use async_trait::async_trait;
use flashmind::{
    core::CancellationToken,
    types::tool::{Tool, ToolContext},
};
use serde_json::{Value, json};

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
    _user: Arc<User>,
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
        _user: user,
        vault,
        _dir: dir,
    }
}

async fn run(tool: &Arc<dyn Tool>, args: Value) -> ToolResult {
    let cancel = CancellationToken::new();
    tool.execute(ToolContext::new("call-1", args, None, &cancel))
        .await
        .expect("the tool runs")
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
}

/// Servers the agent writes and deploys (`mcp_deploy`), which use saved secrets for good.
mod deployed {}
