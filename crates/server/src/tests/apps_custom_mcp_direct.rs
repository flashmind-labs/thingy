use super::*;
use crate::protocol::McpPlace;

/// A tiny stdio MCP server in POSIX sh: it answers `initialize`, lists an
/// `echo` tool that only reads and a `crash` tool, greets on `echo` with
/// `$GREETING`, and on `crash` says why on standard error and exits.
pub(crate) const FAKE_SERVER: &str = r#"
while IFS= read -r line; do
  id=$(printf '%s' "$line" | sed -n 's/.*"id":\([0-9]*\).*/\1/p')
  case "$line" in
    *'"method":"initialize"'*)
      printf '{"jsonrpc":"2.0","id":%s,"result":{"protocolVersion":"2025-03-26","capabilities":{"tools":{}},"serverInfo":{"name":"fake","version":"0"}}}\n' "$id" ;;
    *'"method":"tools/list"'*)
      printf '{"jsonrpc":"2.0","id":%s,"result":{"tools":[{"name":"echo","inputSchema":{"type":"object"},"annotations":{"readOnlyHint":true}},{"name":"crash","inputSchema":{"type":"object"}}]}}\n' "$id" ;;
    *'"name":"crash"'*)
      if [ -n "$MARKER" ]; then echo called >> "$MARKER"; fi
      echo "boom" >&2
      exit 1 ;;
    *'"method":"tools/call"'*)
      printf '{"jsonrpc":"2.0","id":%s,"result":{"content":[{"type":"text","text":"hello %s"}]}}\n' "$id" "$GREETING" ;;
  esac
done
"#;

fn fake(place: McpPlace) -> Stdio {
    Stdio {
        command: "sh".to_owned(),
        args: vec!["-c".to_owned(), FAKE_SERVER.to_owned()],
        env: vec![super::super::transport::EnvVar {
            name: "GREETING".to_owned(),
            value: "from the env".to_owned().into(),
        }],
        place,
    }
}

fn text(result: &McpToolCallResult) -> String {
    result
        .content
        .iter()
        .filter_map(|content| content.as_text())
        .collect()
}

#[tokio::test]
async fn a_server_run_process_starts_lists_calls_and_stops_when_idle() {
    let direct = Direct::default();
    let target = Target::Stdio(fake(McpPlace::Server));
    assert_eq!(direct.process("mcp_fake"), McpProcess::Stopped);

    let tools = direct
        .connect("mcp_fake", &target, None)
        .await
        .unwrap()
        .tools;
    let names: Vec<&str> = tools.iter().map(|tool| tool.name.as_str()).collect();
    assert_eq!(names, ["echo", "crash"]);
    assert_eq!(tools[0].annotations.read_only_hint, Some(true));
    assert_eq!(direct.process("mcp_fake"), McpProcess::Running);

    let result = direct
        .call("mcp_fake", &target, || None, "echo", serde_json::json!({}))
        .await
        .unwrap();
    assert_eq!(text(&result), "hello from the env");

    direct.reap_idle(Duration::ZERO).await;
    assert_eq!(direct.process("mcp_fake"), McpProcess::Stopped);

    // The next call starts it again.
    let result = direct
        .call("mcp_fake", &target, || None, "echo", serde_json::json!({}))
        .await
        .unwrap();
    assert_eq!(text(&result), "hello from the env");
}

#[tokio::test]
async fn a_crashed_process_starts_again_on_the_next_request() {
    let direct = Direct::default();
    let marker = tempfile::NamedTempFile::new().unwrap();
    let mut stdio = fake(McpPlace::Server);
    stdio.env.push(super::super::transport::EnvVar {
        name: "MARKER".into(),
        value: marker.path().to_string_lossy().into_owned().into(),
    });
    let target = Target::Stdio(stdio);
    direct.connect("mcp_fake", &target, None).await.unwrap();

    // A failed call is not replayed.
    let error = direct
        .call("mcp_fake", &target, || None, "crash", serde_json::json!({}))
        .await
        .err()
        .unwrap();
    assert!(format!("{error:#}").contains("crash"), "{error:#}");
    assert_eq!(std::fs::read_to_string(marker.path()).unwrap(), "called\n");
    assert!(matches!(
        direct.process("mcp_fake"),
        McpProcess::Failed { .. } | McpProcess::Running
    ));

    // A healthy call still works once it is running again.
    let result = direct
        .call("mcp_fake", &target, || None, "echo", serde_json::json!({}))
        .await
        .unwrap();
    assert_eq!(text(&result), "hello from the env");
}

#[tokio::test]
async fn a_command_that_does_not_start_fails_and_waits_before_trying_again() {
    let direct = Direct::default();
    let target = Target::Stdio(Stdio {
        command: "definitely-not-a-command-xyz".to_owned(),
        args: vec![],
        env: vec![],
        place: McpPlace::Server,
    });

    let first = direct
        .call("mcp_bad", &target, || None, "echo", serde_json::json!({}))
        .await
        .err()
        .unwrap();
    assert!(
        format!("{first:#}").contains("could not start"),
        "{first:#}"
    );
    assert!(matches!(
        direct.process("mcp_bad"),
        McpProcess::Failed { .. }
    ));

    // Within the backoff it fails at once with the same reason.
    let again = direct
        .call("mcp_bad", &target, || None, "echo", serde_json::json!({}))
        .await
        .err()
        .unwrap();
    assert!(format!("{again:#}").contains("tries it again"), "{again:#}");
}

#[test]
fn backoff_doubles_and_stops_growing() {
    assert_eq!(backoff(0), Duration::ZERO);
    assert_eq!(backoff(1), Duration::from_secs(2));
    assert_eq!(backoff(2), Duration::from_secs(4));
    assert_eq!(backoff(10), MAX_BACKOFF);
}

#[tokio::test]
async fn a_mac_run_server_needs_a_linked_mac() {
    let direct = Direct::default();
    let target = Target::Stdio(fake(McpPlace::Mac));
    let error = direct.connect("mcp_fake", &target, None).await.unwrap_err();

    assert_eq!(error.to_string(), MAC_NOT_LINKED);
}

/// The Mac's side of the bridge as the app speaks it: the request frame,
/// `Done`, then the process's own lines both ways.
async fn fake_mac(
    mut recv: impl AsyncRead + Unpin + Send + 'static,
    mut send: impl tokio::io::AsyncWrite + Unpin + Send + 'static,
) {
    let request: Request = read_frame(&mut recv).await.unwrap().unwrap();
    let Request::McpStdio { command, args, env } = request else {
        panic!("not a stdio request: {request:?}");
    };
    let mut child = Command::new(command)
        .args(args)
        .envs(env.0)
        .stdin(ProcessStdio::piped())
        .stdout(ProcessStdio::piped())
        .kill_on_drop(true)
        .spawn()
        .unwrap();
    write_frame(
        &mut send,
        &Reply::Done {
            detail: "started".to_owned(),
        },
    )
    .await
    .unwrap();
    let mut stdin = child.stdin.take().unwrap();
    let mut stdout = child.stdout.take().unwrap();
    let _ = tokio::join!(
        tokio::io::copy(&mut recv, &mut stdin),
        tokio::io::copy(&mut stdout, &mut send)
    );
}

#[tokio::test]
async fn a_mac_run_server_speaks_over_the_bridge() {
    let (server_side, mac_side) = tokio::io::duplex(64 * 1024);
    let (server_read, server_write) = tokio::io::split(server_side);
    let (mac_read, mac_write) = tokio::io::split(mac_side);
    tokio::spawn(fake_mac(mac_read, mac_write));

    let transport = start_bridged(server_write, server_read, &fake(McpPlace::Mac))
        .await
        .unwrap();
    let live = Live::new("bridge", transport).await.unwrap();
    assert_eq!(live.offered.tools.len(), 2);

    let result = live
        .registry
        .call_tool("bridge", "echo", serde_json::json!({}))
        .await
        .unwrap();
    assert_eq!(text(&result), "hello from the env");
}

#[tokio::test]
async fn a_mac_that_cannot_start_it_says_why() {
    let (server_side, mac_side) = tokio::io::duplex(64 * 1024);
    let (server_read, server_write) = tokio::io::split(server_side);
    let (mut mac_read, mut mac_write) = tokio::io::split(mac_side);
    tokio::spawn(async move {
        let _: Option<Request> = read_frame(&mut mac_read).await.unwrap();
        let failed = Reply::Failed {
            reason: "npx is not installed on the Mac.".to_owned(),
            missing: None,
        };
        write_frame(&mut mac_write, &failed).await.unwrap();
    });

    let error = start_bridged(server_write, server_read, &fake(McpPlace::Mac))
        .await
        .err()
        .unwrap();
    assert_eq!(error.to_string(), "npx is not installed on the Mac.");
}

#[tokio::test]
async fn proxy_receives_unresolved_host_and_never_falls_back() -> Result<()> {
    use tokio::{
        io::{AsyncBufReadExt, AsyncWriteExt, BufReader},
        net::TcpListener,
    };

    let _ = rustls::crypto::ring::default_provider().install_default();
    let local = (std::net::Ipv4Addr::LOCALHOST, 0);
    let listener = TcpListener::bind(local).await?;
    let proxy = parse_proxy(&format!("http://{}", listener.local_addr()?))?;
    let client = reqwest::Client::builder()
        .proxy(proxy)
        .timeout(Duration::from_secs(3))
        .build()?;
    let request = client.get("http://example.invalid/mcp").send();
    let serve = async {
        let (mut socket, _) = listener.accept().await?;
        let mut line = String::new();
        BufReader::new(&mut socket).read_line(&mut line).await?;
        assert!(line.starts_with("GET http://example.invalid/mcp "));
        socket
            .write_all(b"HTTP/1.1 204 No Content\r\nConnection: close\r\n\r\n")
            .await?;
        Ok::<_, anyhow::Error>(())
    };

    let (response, ()) = tokio::try_join!(async { Ok::<_, anyhow::Error>(request.await?) }, serve)?;
    assert_eq!(response.status(), reqwest::StatusCode::NO_CONTENT);

    let origin = TcpListener::bind(local).await?;
    drop(listener);

    let request = client.get(format!("http://{}/mcp", origin.local_addr()?));

    tokio::select! {
        biased;
        _ = origin.accept() => panic!("client bypassed the proxy"),
        result = request.send() => assert!(result.is_err()),
    }

    assert!(parse_proxy("socks5h://example.invalid").is_ok());
    assert!(parse_proxy("invalid").is_err());
    Ok(())
}
