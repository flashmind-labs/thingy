use super::*;
use std::sync::Mutex as StdMutex;

#[test]
fn the_redirect_reads_its_code_or_why_it_failed() {
    assert_eq!(
        redirect(
            "/callback?code=a%2Bb&state=s1&iss=https%3A%2F%2Fid.example",
            APP_PATH
        ),
        Redirect::Code(McpCallback {
            code: "a+b".into(),
            state: "s1".into(),
            issuer: Some("https://id.example".into()),
        })
    );
    assert_eq!(
        redirect("/callback?error=access_denied&state=s1", APP_PATH),
        Redirect::Refused {
            why: "access_denied".into(),
            state: Some("s1".into()),
        }
    );
    assert_eq!(redirect("/favicon.ico", APP_PATH), Redirect::Other);
    assert_eq!(
        redirect("/callback?code=c&state=s", MCP_PATH),
        Redirect::Other
    );
}

#[test]
fn the_state_comes_from_the_sign_in_page() {
    assert_eq!(
        state_of("https://id.example/authorize?client_id=c&state=a%2Bb&code_challenge=x")
            .as_deref(),
        Some("a+b")
    );
    assert_eq!(state_of("https://id.example/authorize?client_id=c"), None);
}

/// Sends a GET for `target` to `port` and returns the status and body.
async fn get(port: u16, target: &str) -> (u16, String) {
    let mut stream = TcpStream::connect(("127.0.0.1", port)).await.unwrap();
    let request = format!("GET {target} HTTP/1.1\r\nHost: 127.0.0.1\r\n\r\n");
    stream.write_all(request.as_bytes()).await.unwrap();
    let mut response = String::new();
    stream.read_to_string(&mut response).await.unwrap();
    let status = response
        .split(' ')
        .nth(1)
        .and_then(|code| code.parse().ok())
        .unwrap();
    (status, response)
}

#[tokio::test]
async fn the_loopback_takes_one_redirect_with_its_state_then_closes() {
    let loopback = Loopback::bind(MCP_PATH).await.unwrap();
    let redirect_uri = loopback.redirect_uri("127.0.0.1").unwrap();
    let port: u16 = redirect_uri
        .strip_prefix("http://127.0.0.1:")
        .and_then(|rest| rest.strip_suffix("/mcp/callback"))
        .and_then(|port| port.parse().ok())
        .unwrap();
    let finished = Arc::new(StdMutex::new(Vec::new()));
    let heard = finished.clone();
    let waiting = tokio::spawn(loopback.wait(
        Some("s1".into()),
        Duration::from_secs(30),
        move |callback| async move {
            heard.lock().unwrap().push(callback);
            Ok(())
        },
    ));

    assert_eq!(get(port, "/favicon.ico").await.0, 404);
    let (status, page) = get(port, "/mcp/callback?code=stolen&state=other").await;
    assert_eq!(status, 400);
    assert!(page.contains("not the sign-in Thingy started"), "{page}");
    assert_eq!(
        get(port, "/mcp/callback?error=access_denied&state=other")
            .await
            .0,
        400
    );
    assert!(finished.lock().unwrap().is_empty());

    let (status, page) = get(
        port,
        "/mcp/callback?code=c1&state=s1&iss=https%3A%2F%2Fid.example",
    )
    .await;
    assert_eq!(status, 200);
    assert!(page.contains("You can close this tab"), "{page}");
    assert!(
        page.contains("<h1>Connected</h1>") && page.contains("data-state=\"ok\""),
        "{page}"
    );
    assert!(!page.contains("{title}"), "{page}");
    waiting.await.unwrap().unwrap();
    assert_eq!(
        *finished.lock().unwrap(),
        [McpCallback {
            code: "c1".into(),
            state: "s1".into(),
            issuer: Some("https://id.example".into()),
        }]
    );
    assert!(TcpStream::connect(("127.0.0.1", port)).await.is_err());
}

#[tokio::test]
async fn the_loopback_ends_on_a_refusal_or_after_its_time() {
    let loopback = Loopback::bind(MCP_PATH).await.unwrap();
    let port = loopback.listener.local_addr().unwrap().port();
    let waiting = tokio::spawn(loopback.wait(
        Some("s1".into()),
        Duration::from_secs(30),
        |_| async { panic!("a refusal has no code to pass on") },
    ));
    assert_eq!(
        get(port, "/mcp/callback?error=access_denied&state=s1")
            .await
            .0,
        400
    );
    let refused = waiting.await.unwrap();
    assert!(matches!(refused, Err(DesktopError::BadRequest(why)) if why == "access_denied"));

    let loopback = Loopback::bind(MCP_PATH).await.unwrap();
    let port = loopback.listener.local_addr().unwrap().port();
    let late = loopback
        .wait(None, Duration::from_millis(50), |_| async { Ok(()) })
        .await;
    assert!(matches!(late, Err(DesktopError::BadRequest(_))));
    assert!(TcpStream::connect(("127.0.0.1", port)).await.is_err());
}

#[test]
fn an_older_server_takes_only_what_add_mcp_server_carries() {
    let http = |auth| McpTransport::Http {
        url: "https://notes.example/mcp".into(),
        auth,
    };

    assert!(matches!(older_add(http(McpAuth::None)), Ok((_, None))));
    assert!(matches!(older_add(http(McpAuth::OAuth)), Ok((_, None))));
    assert!(matches!(
        older_add(http(McpAuth::Bearer { token: SecretText::new("t") })),
        Ok((url, Some(token))) if url == "https://notes.example/mcp" && token.expose() == "t"
    ));

    let basic = http(McpAuth::Basic {
        user: "jo".into(),
        password: SecretText::new("p"),
    });
    let stdio = McpTransport::Stdio {
        command: "npx".into(),
        args: vec![],
        env: vec![],
        place: thingy_proto::McpPlace::Mac,
    };
    for transport in [basic, stdio] {
        assert!(
            matches!(older_add(transport), Err(DesktopError::BadRequest(why)) if why == SERVER_TOO_OLD)
        );
    }
}
