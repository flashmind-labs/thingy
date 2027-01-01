use super::*;
use bytes::Bytes;
use http_body_util::{BodyExt, Full};
use hyper::{Request, Response, body::Incoming, service::service_fn};
use hyper_util::rt::TokioIo;
use rcgen::{BasicConstraints, CertificateParams, CertifiedIssuer, IsCa, KeyPair};
use rustls::pki_types::CertificateDer;
use rustls::pki_types::{PrivateKeyDer, PrivatePkcs8KeyDer};
use secrecy::SecretString;
use std::{convert::Infallible, process::Stdio};
use std::{
    net::SocketAddr,
    sync::{Arc, Mutex},
};
use tokio::net::TcpListener;
use tokio::process::Command;
use tokio_rustls::TlsAcceptor;

/// A fake token; never a real one.
const VALUE: &str = "fake-token-0123456789";
const OTHER_VALUE: &str = "other-fake-value-987";

/// What the test server received of each request: its authorization
/// header, its path and query and its body.
pub(crate) type Seen = Arc<Mutex<Vec<String>>>;

/// An HTTPS server on loopback answering as every name in `names`, with a
/// certificate from its own CA. It echoes what it received.
pub(crate) async fn echo_server(names: &[&str]) -> (SocketAddr, CertificateDer<'static>, Seen) {
    let mut ca_params = CertificateParams::default();
    ca_params.is_ca = IsCa::Ca(BasicConstraints::Unconstrained);
    let ca = CertifiedIssuer::self_signed(ca_params, KeyPair::generate().unwrap()).unwrap();
    let key = KeyPair::generate().unwrap();
    let names: Vec<String> = names.iter().map(|name| (*name).to_owned()).collect();
    let cert = CertificateParams::new(names)
        .unwrap()
        .signed_by(&key, &ca)
        .unwrap();
    let key = PrivateKeyDer::Pkcs8(PrivatePkcs8KeyDer::from(key.serialize_der()));
    let config = rustls::ServerConfig::builder_with_provider(provider())
        .with_safe_default_protocol_versions()
        .unwrap()
        .with_no_client_auth()
        .with_single_cert(vec![cert.der().clone()], key)
        .unwrap();
    let acceptor = TlsAcceptor::from(Arc::new(config));
    let listener = TcpListener::bind(("127.0.0.1", 0)).await.unwrap();
    let addr = listener.local_addr().unwrap();
    let seen: Seen = Arc::default();
    let kept = seen.clone();

    tokio::spawn(async move {
        loop {
            let Ok((stream, _)) = listener.accept().await else {
                return;
            };
            let acceptor = acceptor.clone();
            let seen = kept.clone();

            tokio::spawn(async move {
                let Ok(tls) = acceptor.accept(stream).await else {
                    return;
                };
                let service = service_fn(move |request: Request<Incoming>| {
                    let seen = seen.clone();
                    async move {
                        let auth = request
                            .headers()
                            .get("authorization")
                            .map(|v| v.to_str().unwrap_or_default().to_owned())
                            .unwrap_or_default();
                        let uri = request.uri().to_string();
                        let body = request.into_body().collect().await.unwrap().to_bytes();
                        let body = String::from_utf8_lossy(&body).into_owned();
                        let echo = format!("auth={auth}\nuri={uri}\nbody={body}");
                        seen.lock().unwrap().push(echo.clone());
                        Ok::<_, Infallible>(Response::new(Full::new(Bytes::from(echo))))
                    }
                });
                let _ = hyper::server::conn::http1::Builder::new()
                    .serve_connection(TokioIo::new(tls), service)
                    .await;
            });
        }
    });

    (addr, ca.der().clone(), seen)
}

struct Fixture {
    proxy: Proxy,
    addr: SocketAddr,
    seen: Seen,
    _dir: tempfile::TempDir,
}

/// The proxy, trusting the echo server, which answers as the hosts the tests use.
async fn fixture() -> Fixture {
    let hosts = ["api.example.test", "evil.example.test"];
    let (addr, ca, seen) = echo_server(&hosts).await;
    let dir = tempfile::tempdir().unwrap();
    let proxy = Proxy::start(ProxyConfig {
        dir: dir.path().to_owned(),
        system_bundle: None,
        extra_roots: vec![ca],
        pins: hosts
            .iter()
            .map(|host| ((*host).to_owned(), addr))
            .collect(),
    })
    .await
    .unwrap();

    Fixture {
        proxy,
        addr,
        seen,
        _dir: dir,
    }
}

fn grant(name: &str, value: &str, hosts: &[&str]) -> Grant {
    Grant {
        name: name.parse().unwrap(),
        value: SecretString::from(value),
        hosts: hosts.iter().map(|host| host.parse().unwrap()).collect(),
    }
}

/// Runs `script` with bash and the lease's environment, returning its stdout.
async fn run(lease: &Lease, script: &str) -> String {
    let output = Command::new("bash")
        .args(["-c", script])
        .env_clear()
        .env("PATH", "/usr/local/bin:/usr/bin:/bin")
        .envs(lease.env().iter().map(|(k, v)| (k.as_str(), v.as_str())))
        .stdin(Stdio::null())
        .output()
        .await
        .unwrap();
    let mut text = String::from_utf8_lossy(&output.stdout).into_owned();
    text.push_str(&String::from_utf8_lossy(&output.stderr));
    text
}

fn port(fixture: &Fixture) -> u16 {
    fixture.addr.port()
}

#[tokio::test]
async fn the_proxy_sends_a_secret_only_over_https_to_its_hosts() {
    {
        let fixture = fixture().await;
        let lease = fixture
            .proxy
            .lease(vec![grant("GITHUB_TOKEN", VALUE, &["*.example.test"])]);
        let port = port(&fixture);

        let out = run(
            &lease,
            &format!(
                "curl -sS -H \"Authorization: Bearer $GITHUB_TOKEN\" \
                 \"https://api.example.test:{port}/x?token=$GITHUB_TOKEN\" -d \"t=$GITHUB_TOKEN\""
            ),
        )
        .await;

        let seen = fixture.seen.lock().unwrap().clone();
        assert_eq!(seen.len(), 1, "the server got one request: {out}");
        assert!(
            seen[0].contains(&format!("auth=Bearer {VALUE}")),
            "{}",
            seen[0]
        );
        assert!(seen[0].contains(&format!("token={VALUE}")), "{}", seen[0]);
        assert!(seen[0].contains(&format!("body=t={VALUE}")), "{}", seen[0]);
        // The echoed value comes back as the placeholder.
        assert!(!out.contains(VALUE), "the command saw the value: {out}");
        assert!(
            out.contains("auth=Bearer thingy-secret-GITHUB_TOKEN-"),
            "{out}"
        );
    }

    {
        let fixture = fixture().await;
        let port = port(&fixture);
        let github = || grant("GITHUB_TOKEN", VALUE, &["api.example.test"]);
        // Another secret of the same command may go to a host; this one still may not.
        let other = grant("OTHER_KEY", OTHER_VALUE, &["evil.example.test"]);

        for (grants, name, header, host) in [
            (
                vec![github()],
                "GITHUB_TOKEN",
                "Authorization: Bearer ",
                "evil.example.test",
            ),
            (
                vec![github(), other],
                "OTHER_KEY",
                "X-Key: ",
                "api.example.test",
            ),
        ] {
            let lease = fixture.proxy.lease(grants);
            let out = run(
                &lease,
                &format!(
                    "curl -sS -w ' %{{http_code}}' -H \"{header}${name}\" \
                     https://{host}:{port}/"
                ),
            )
            .await;

            assert!(
                fixture.seen.lock().unwrap().is_empty(),
                "{name} reached {host}"
            );
            assert!(
                out.contains(&format!("{name} is not allowed for {host}")),
                "{out}"
            );
            assert!(out.ends_with(" 403"), "{out}");
        }
    }

    {
        let fixture = fixture().await;
        let lease = fixture
            .proxy
            .lease(vec![grant("GITHUB_TOKEN", VALUE, &["api.example.test"])]);
        let port = port(&fixture);

        let out = run(
            &lease,
            &format!("curl -sS \"http://api.example.test:{port}/?t=$GITHUB_TOKEN\""),
        )
        .await;

        assert!(out.contains("GITHUB_TOKEN only goes over HTTPS"), "{out}");
    }
}
