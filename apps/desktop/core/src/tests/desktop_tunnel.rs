use super::*;
use std::collections::BTreeMap;
use tokio::{
    io::{AsyncReadExt, AsyncWriteExt},
    net::TcpStream,
};

fn secrets() -> SecretsProxy {
    SecretsProxy {
        tunnel: TunnelKey::generate(),
        placeholders: BTreeMap::from([(
            "GITHUB_TOKEN".to_owned(),
            "thingy-secret-GITHUB_TOKEN-x".to_owned(),
        )]),
        ca_pem: "-----BEGIN CERTIFICATE-----\nfake\n-----END CERTIFICATE-----\n".into(),
    }
}

/// Opens an in-memory stream per connection, whose far end echoes what it
/// reads back in capitals, as the server's proxy stands in here.
fn echoing() -> Opener {
    Arc::new(|| {
        Box::pin(async {
            let (near, mut far) = tokio::io::duplex(1024);
            tokio::spawn(async move {
                let mut read = [0; 64];
                while let Ok(n @ 1..) = far.read(&mut read).await {
                    let upper = read[..n].to_ascii_uppercase();
                    if far.write_all(&upper).await.is_err() {
                        return;
                    }
                }
            });
            Ok(Box::new(near) as Box<dyn Duplex>)
        })
    })
}

#[tokio::test]
async fn each_connection_to_the_listener_reaches_the_proxy_both_ways() {
    let listener = Listener::start(echoing()).await.unwrap();

    for word in ["connect", "again"] {
        let mut local = TcpStream::connect(listener.addr).await.unwrap();
        local.write_all(word.as_bytes()).await.unwrap();
        let mut back = vec![0; word.len()];
        local.read_exact(&mut back).await.unwrap();
        assert_eq!(back, word.to_ascii_uppercase().as_bytes());
    }

    // Once dropped, it takes no more connections.
    let addr = listener.addr;
    drop(listener);
    tokio::task::yield_now().await;
    let refused = match TcpStream::connect(addr).await {
        Err(_) => true,
        Ok(mut local) => {
            let _ = local.write_all(b"x").await;
            let mut back = [0; 1];
            matches!(local.read(&mut back).await, Ok(0) | Err(_))
        }
    };
    assert!(refused);
}

#[test]
fn the_ca_files_hold_the_system_cas_and_the_proxys_then_go() {
    let dir = tempfile::tempdir().unwrap();
    let system = dir.path().join("cert.pem");
    std::fs::write(&system, "SYSTEM CAS\n").unwrap();
    let secrets = secrets();

    let files = CaFiles::write(&secrets.ca_pem, &system).unwrap();
    assert_eq!(std::fs::read_to_string(&files.ca).unwrap(), secrets.ca_pem);
    let bundle = std::fs::read_to_string(&files.bundle).unwrap();
    assert!(bundle.starts_with("SYSTEM CAS\n"), "{bundle}");
    assert!(bundle.ends_with(&secrets.ca_pem), "{bundle}");

    let kept = files.ca.parent().unwrap().to_owned();
    drop(files);
    assert!(!kept.exists());

    // With no system bundle, the proxy's CA alone.
    let alone = CaFiles::write(&secrets.ca_pem, &dir.path().join("missing.pem")).unwrap();
    assert!(
        std::fs::read_to_string(&alone.bundle)
            .unwrap()
            .contains("fake")
    );
}

#[test]
fn the_command_gets_placeholders_the_listener_and_the_ca_files() {
    let dir = tempfile::tempdir().unwrap();
    let secrets = secrets();
    let files = CaFiles::write(&secrets.ca_pem, &dir.path().join("none")).unwrap();
    let env: BTreeMap<String, String> = env(&secrets, "127.0.0.1:4242".parse().unwrap(), &files)
        .into_iter()
        .collect();
    let bundle = files.bundle.display().to_string();

    assert_eq!(env["GITHUB_TOKEN"], "thingy-secret-GITHUB_TOKEN-x");
    for var in PROXY_VARS {
        assert_eq!(env[var], "http://127.0.0.1:4242");
    }
    for var in CA_BUNDLE_VARS {
        assert_eq!(env[var], bundle);
    }
    assert_eq!(env[NODE_CA_VAR], files.ca.display().to_string());
}

#[tokio::test]
async fn a_command_reaches_the_proxy_through_the_listener() {
    let listener = Listener::start(echoing()).await.unwrap();
    let dir = tempfile::tempdir().unwrap();
    let secrets = secrets();
    let files = CaFiles::write(&secrets.ca_pem, &dir.path().join("none")).unwrap();
    let env = env(&secrets, listener.addr, &files);
    // Sends its placeholder to the proxy variable's address, as curl would
    // send a request, and prints what comes back.
    let script = "import os, socket\n\
                  host, port = os.environ['HTTPS_PROXY'][len('http://'):].split(':')\n\
                  s = socket.create_connection((host, int(port)))\n\
                  s.sendall(os.environ['GITHUB_TOKEN'].encode())\n\
                  print(s.recv(64).decode())";

    let reply = shell::run_with(
        &["/bin/sh", "-c"],
        &format!("python3 -c \"{script}\""),
        None,
        10,
        &env,
    )
    .await;

    let Reply::Ran(run) = reply else {
        panic!("it ran: {reply:?}");
    };
    assert_eq!(run.stdout, "THINGY-SECRET-GITHUB_TOKEN-X", "{run:?}");
}
