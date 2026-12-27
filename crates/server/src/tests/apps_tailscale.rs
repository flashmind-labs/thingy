use super::*;
use crate::{
    apps::cloudflare::process::tests::{alive, pids},
    lock,
};
use serde_json::{Value, json};
use std::{path::Path, sync::Mutex};
use tempfile::TempDir;
use tokio::{
    io::{AsyncReadExt, AsyncWriteExt},
    net::{UnixListener, UnixStream},
};

const NAS: &str = "100.64.0.2";

/// Answers as `tailscaled` does, on the control socket of a user.
#[derive(Clone)]
struct Fake {
    status: Arc<Mutex<Value>>,
    /// The requests it got: the path, and for a dial the address.
    asked: Arc<Mutex<Vec<String>>>,
}

impl Fake {
    fn new(status: Value) -> Self {
        Self {
            status: Arc::new(Mutex::new(status)),
            asked: Arc::default(),
        }
    }

    /// Listens once the user's folder is there.
    async fn listen(self, dir: PathBuf) {
        while !dir.exists() {
            sleep(Duration::from_millis(10)).await;
        }

        let listener = UnixListener::bind(dir.join("tailscaled.sock")).unwrap();

        while let Ok((client, _)) = listener.accept().await {
            tokio::spawn(self.clone().answer(client));
        }
    }

    async fn answer(self, mut client: UnixStream) {
        let mut head = Vec::new();

        while !head.windows(4).any(|end| end == b"\r\n\r\n") {
            head.push(client.read_u8().await.unwrap());
        }

        let head = String::from_utf8(head).unwrap();
        let path = head.split(' ').nth(1).unwrap().rsplit('/').next().unwrap();
        let dialed = head.lines().find_map(|line| {
            line.to_lowercase()
                .strip_prefix("dial-host: ")
                .map(str::to_owned)
        });
        lock(&self.asked).push(dialed.clone().unwrap_or_else(|| path.to_owned()));

        if path == "login-interactive" {
            lock(&self.status)["AuthURL"] = json!("https://login.tailscale.com/a/1");
        }

        if dialed.is_some() {
            let accept = b"HTTP/1.1 101 Switching Protocols\r\nConnection: upgrade\r\nUpgrade: ts-dial\r\n\r\n";
            client.write_all(accept).await.unwrap();
            let mut ping = [0; 4];
            client.read_exact(&mut ping).await.unwrap();
            client.write_all(b"pong").await.unwrap();
            return;
        }

        let body = lock(&self.status).to_string();
        let reply = format!(
            "HTTP/1.1 200 OK\r\nConnection: close\r\nContent-Length: {}\r\n\r\n{body}",
            body.len()
        );
        client.write_all(reply.as_bytes()).await.unwrap();
    }
}

fn install() -> (TempDir, Install) {
    let dir = tempfile::tempdir().unwrap();
    let binary = dir.path().join("tailscaled");
    let script = Path::new(env!("CARGO_MANIFEST_DIR")).join("src/tests/fake-tailscaled.sh");
    fs::copy(script, &binary).unwrap();
    let root = dir.path().join("users");
    let run_as = None;
    (
        dir,
        Install {
            binary,
            root,
            run_as,
        },
    )
}

#[tokio::test]
async fn signing_out_ends_the_process_and_removes_its_keys() {
    let (dir, install) = install();
    let home = install.root.join("jo");
    let fake = Fake::new(json!({ "BackendState": "NeedsLogin", "AuthURL": "" }));
    let tailscale = Tailscale::new(Some(install), "jo");
    let stopped = CancellationToken::new();
    tokio::spawn(tailscale.clone().run(stopped.clone()));
    assert_eq!(tailscale.state().await.status, TailscaleStatus::SignedOut);
    assert!(!home.exists(), "it starts only for a sign-in");

    tokio::spawn(fake.clone().listen(home.clone()));
    tailscale.sign_in().await.unwrap();
    let state = tailscale.state().await;
    assert_eq!(state.status, TailscaleStatus::SigningIn);
    assert_eq!(
        state.sign_in_url.as_deref(),
        Some("https://login.tailscale.com/a/1")
    );
    let pid = pids(dir.path(), 1).await[0];
    assert_eq!(fs::metadata(&home).unwrap().mode() & 0o777, 0o700);

    tailscale.sign_out().await.unwrap();
    assert!(lock(&fake.asked).contains(&"logout".to_owned()));
    assert!(!alive(pid));
    assert!(!home.exists());
    assert_eq!(tailscale.state().await.status, TailscaleStatus::SignedOut);

    stopped.cancel();
    tailscale.ended().await;
}

#[tokio::test]
async fn a_tunnel_leads_only_to_other_machines_on_the_tailnet() {
    let (_dir, install) = install();
    let home = install.root.join("jo");
    let machine = |name: &str, address: &str| json!({ "HostName": name, "DNSName": format!("{name}.tail1.ts.net."), "TailscaleIPs": [address], "Online": true });
    let fake = Fake::new(json!({
        "BackendState": "Running",
        "Self": machine("thingy", "100.64.0.1"),
        "Peer": { "nodekey:1": machine("nas", NAS) },
    }));
    // The folder of an earlier sign-in is what starts it.
    fs::create_dir_all(&home).unwrap();
    let tailscale = Tailscale::new(Some(install), "jo");
    tokio::spawn(fake.clone().listen(home));
    while tailscale.state().await.status != TailscaleStatus::Connected {
        sleep(POLL).await;
    }

    for url in [
        "http://thingy.tail1.ts.net/mcp",
        "http://100.64.0.1:47122/mcp",
        "http://127.0.0.1:47122/mcp",
        "http://localhost/mcp",
        "https://example.com/mcp",
    ] {
        let refused = tailscale.tunnel(url).await.err();
        assert!(
            matches!(refused, Some(TailscaleError::NotOnTailnet(_))),
            "{url}: {refused:?}"
        );
    }

    for url in [
        "http://nas:8000/mcp",
        "http://NAS.tail1.ts.net:8000",
        "http://100.64.0.2:8000",
    ] {
        let tunnel = tailscale.tunnel(url).await.unwrap();
        let mut client = UnixStream::connect(tunnel.path()).await.unwrap();
        client.write_all(b"ping").await.unwrap();
        let mut pong = String::new();
        client.read_to_string(&mut pong).await.unwrap();
        assert_eq!(pong, "pong", "{url}");
    }

    let dialed: Vec<_> = lock(&fake.asked)
        .iter()
        .filter(|asked| *asked != "status")
        .cloned()
        .collect();
    assert_eq!(dialed, [NAS; 3]);
}
