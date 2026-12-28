//! What the server asks Chrome itself about a page, past its `agent-browser`.

use futures::{SinkExt, StreamExt};
use serde::Deserialize;
use serde_json::{Value, json};
use std::time::Duration;
use tokio::{net::TcpStream, time::timeout};
use tokio_tungstenite::{
    MaybeTlsStream, WebSocketStream, connect_async,
    tungstenite::{Error, Message},
};

/// How long Chrome may take for what needs no page to answer.
const CHROME: Duration = Duration::from_secs(5);

type Socket = WebSocketStream<MaybeTlsStream<TcpStream>>;

/// Whether the page in `tab` of the Chrome on `port` answers within `patience`.
/// One that waits in a dialog does not.
pub(super) async fn answers(port: &str, tab: &str, patience: Duration) -> bool {
    let address = format!("ws://127.0.0.1:{port}/devtools/page/{tab}");
    let mut page = match timeout(patience, connect_async(address)).await {
        Ok(Ok((page, _))) => page,
        // The tab just closed, which is not being stuck.
        Ok(Err(Error::Http(_))) => return true,
        Ok(Err(_)) | Err(_) => return false,
    };

    let nothing = json!({ "id": 1, "method": "Runtime.evaluate", "params": { "expression": "1" } });

    // Without an answer in time it is stuck; one that ends unanswered is a tab that closed.
    timeout(patience, ask(&mut page, nothing)).await.is_ok()
}

/// Resolves when the page answered `question` or went away.
async fn ask(page: &mut Socket, question: Value) {
    if page
        .send(Message::text(question.to_string()))
        .await
        .is_err()
    {
        return;
    }

    while let Some(Ok(message)) = page.next().await {
        if let Message::Text(text) = message
            && serde_json::from_str::<Value>(&text).is_ok_and(|said| said["id"] == question["id"])
        {
            return;
        }
    }
}

#[derive(Deserialize)]
struct Tab {
    id: String,
    url: String,
}

/// Closes `tabs` of the Chrome on `port`, and returns the address of the last.
/// Fails when Chrome answers nothing.
pub(super) async fn close(port: &str, tabs: &[String]) -> Result<Option<String>, reqwest::Error> {
    let chrome = reqwest::Client::builder()
        .timeout(CHROME)
        .no_proxy()
        .build()?;
    let open: Vec<Tab> = chrome
        .get(format!("http://127.0.0.1:{port}/json/list"))
        .send()
        .await?
        .json()
        .await?;

    for tab in tabs {
        chrome
            .get(format!("http://127.0.0.1:{port}/json/close/{tab}"))
            .send()
            .await?;
    }

    Ok(open
        .into_iter()
        .find(|tab| Some(&tab.id) == tabs.last())
        .map(|tab| tab.url)
        .filter(|url| url.starts_with("http")))
}
