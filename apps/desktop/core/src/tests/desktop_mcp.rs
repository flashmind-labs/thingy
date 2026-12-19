use super::*;
use std::collections::BTreeMap;
use thingy_proto::desktop::read_frame;
use tokio::io::{AsyncBufReadExt, AsyncWriteExt, BufReader};

/// A tiny stdio MCP server: it answers `initialize` and greets on any tool
/// call with `$GREETING`.
pub(crate) const FAKE_SERVER: &str = r#"
while IFS= read -r line; do
  id=$(printf '%s' "$line" | sed -n 's/.*"id":\([0-9]*\).*/\1/p')
  case "$line" in
    *'"method":"initialize"'*)
      printf '{"jsonrpc":"2.0","id":%s,"result":{"protocolVersion":"2025-03-26","capabilities":{"tools":{}},"serverInfo":{"name":"fake","version":"0"}}}\n' "$id" ;;
    *'"method":"tools/call"'*)
      printf '{"jsonrpc":"2.0","id":%s,"result":{"content":[{"type":"text","text":"hello %s"}]}}\n' "$id" "$GREETING" ;;
  esac
done
"#;

pub(crate) fn fake_env() -> StdioEnv {
    StdioEnv(BTreeMap::from([(
        "GREETING".to_owned(),
        "from the Mac".to_owned(),
    )]))
}

#[tokio::test]
async fn a_started_server_speaks_over_the_stream_and_stops_with_it() {
    let (server, app) = tokio::io::duplex(64 * 1024);
    let (app_read, app_write) = tokio::io::split(app);
    let bridging = tokio::spawn(async move {
        let args = ["-c".to_owned(), FAKE_SERVER.to_owned()];
        bridge("sh", &args, fake_env(), app_write, app_read).await
    });
    let (server_read, mut server_write) = tokio::io::split(server);
    let mut server_read = BufReader::new(server_read);

    let started: Reply = read_frame(&mut server_read).await.unwrap().unwrap();
    assert!(matches!(started, Reply::Done { .. }), "{started:?}");

    server_write
        .write_all(b"{\"jsonrpc\":\"2.0\",\"id\":1,\"method\":\"initialize\",\"params\":{}}\n")
        .await
        .unwrap();
    server_write
        .write_all(b"{\"jsonrpc\":\"2.0\",\"id\":2,\"method\":\"tools/call\",\"params\":{\"name\":\"x\"}}\n")
        .await
        .unwrap();
    let mut lines = server_read.lines();
    let init = lines.next_line().await.unwrap().unwrap();
    assert!(
        init.contains("\"id\":1") && init.contains("serverInfo"),
        "{init}"
    );
    let called = lines.next_line().await.unwrap().unwrap();
    assert!(called.contains("hello from the Mac"), "{called}");

    // Ending the stream stops the process, and the bridge with it.
    server_write.shutdown().await.unwrap();
    drop(server_write);
    bridging.await.unwrap().unwrap();
}

#[tokio::test]
async fn a_missing_command_fails_in_words() {
    let (server, app) = tokio::io::duplex(64 * 1024);
    let (app_read, app_write) = tokio::io::split(app);
    bridge(
        "definitely-not-a-command-xyz",
        &[],
        StdioEnv::default(),
        app_write,
        app_read,
    )
    .await
    .unwrap();

    let (mut server_read, _) = tokio::io::split(server);
    let reply: Reply = read_frame(&mut server_read).await.unwrap().unwrap();
    let Reply::Failed { reason, .. } = reply else {
        panic!("{reply:?}");
    };
    assert!(reason.contains("could not start on the Mac"), "{reason}");
}

#[test]
fn a_leading_tilde_is_the_home_folder() {
    let home = Path::new("/Users/someone");
    assert_eq!(expand("~", Some(home)), home);
    assert_eq!(expand("~/Documents", Some(home)), home.join("Documents"));
    assert_eq!(expand("~other", Some(home)), Path::new("~other"));
    assert_eq!(expand("npx", Some(home)), Path::new("npx"));
}

#[test]
fn the_env_never_shows_its_values() {
    assert_eq!(format!("{:?}", fake_env()), "[\"GREETING\"]");
}
