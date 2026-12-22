use super::*;

#[tokio::test]
async fn only_matching_callback_finishes_sign_in() -> Result<()> {
    let listener = TcpListener::bind((Ipv4Addr::LOCALHOST, 0)).await?;
    let address = listener.local_addr()?;
    let redirect = Url::parse(&format!("http://{address}/auth/callback"))?;
    let exchange = callback(listener, &redirect, "expected");
    let browser = async {
        for (path, state) in [
            ("/other", "expected"),
            ("/auth/callback", "wrong"),
            ("/auth/callback", "expected"),
        ] {
            let mut socket = TcpStream::connect(address).await?;
            let line = format!(
                "GET {path}?state={state}&code={state} HTTP/1.1\r\nHost: {address}\r\n\r\n"
            );
            socket.write_all(line.as_bytes()).await?;
        }
        Ok::<(), anyhow::Error>(())
    };
    let (result, ()) = tokio::try_join!(exchange, browser)?;
    assert_eq!(result.code, "expected");
    Ok(())
}

#[tokio::test]
async fn fastmail_uses_localhost_and_passes_the_issuer() -> Result<()> {
    let listener = TcpListener::bind((Ipv4Addr::LOCALHOST, 0)).await?;
    let address = listener.local_addr()?;
    let redirect = Url::parse(&format!("http://localhost:{}/callback", address.port()))?;
    let browser = async {
        let mut socket = TcpStream::connect(address).await?;
        let line = format!(
            "GET /callback?code=ok&state=expected&iss=https%3A%2F%2Fexample.org HTTP/1.1\r\nHost: localhost:{}\r\n\r\n",
            address.port()
        );
        socket.write_all(line.as_bytes()).await?;
        Ok::<(), anyhow::Error>(())
    };
    let (result, ()) = tokio::try_join!(callback(listener, &redirect, "expected"), browser)?;
    assert_eq!(result.issuer.as_deref(), Some("https://example.org"));
    Ok(())
}
