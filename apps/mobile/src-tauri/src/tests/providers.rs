use super::*;

#[tokio::test]
async fn only_matching_callback_finishes_sign_in() -> Result<()> {
    let listener = TcpListener::bind((Ipv4Addr::LOCALHOST, 0)).await?;
    let address = listener.local_addr()?;
    let exchange = callback(listener, ModelProviderAuth::OpenRouter, "expected");
    let browser = async {
        for (path, state) in [
            ("/other", "expected"),
            ("/auth/callback", "wrong"),
            ("/auth/callback", "expected"),
        ] {
            let mut socket = TcpStream::connect(address).await?;
            let line =
                format!("GET {path}?state={state}&code=sample HTTP/1.1\r\nHost: {address}\r\n\r\n");
            socket.write_all(line.as_bytes()).await?;
        }
        Ok::<(), anyhow::Error>(())
    };
    let (result, ()) = tokio::try_join!(exchange, browser)?;
    assert_eq!(result.state, "expected");
    assert_eq!(result.code, "sample");
    Ok(())
}
