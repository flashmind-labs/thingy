use super::*;

fn id() -> EndpointId {
    SecretKey::from_bytes(&[7; 32]).public()
}

#[test]
fn an_endpoint_may_name_addresses_to_try() {
    let text = format!("iroh:{}@192.0.2.1:4433,[2001:db8::1]:4433", id());
    let ServerAddress::Iroh(addr) = text.parse().unwrap() else {
        panic!("an iroh address");
    };
    let direct: Vec<SocketAddr> = addr.ip_addrs().copied().collect();
    assert_eq!(
        direct,
        [
            "192.0.2.1:4433".parse().unwrap(),
            "[2001:db8::1]:4433".parse().unwrap()
        ]
    );
    assert_eq!(ServerAddress::Iroh(addr).to_string(), text);
}

#[test]
fn other_addresses_are_refused() {
    assert_eq!(
        "example.com".parse::<ServerAddress>(),
        Err(AddressError::Scheme)
    );
    assert_eq!(
        "iroh:nonsense".parse::<ServerAddress>(),
        Err(AddressError::EndpointId)
    );
    assert_eq!(
        format!("iroh:{}@nowhere", id()).parse::<ServerAddress>(),
        Err(AddressError::Direct("nowhere".into()))
    );
}

/// An endpoint on this machine only, as the server's tests make one.
async fn local(key: SecretKey, alpns: Vec<Vec<u8>>) -> Endpoint {
    Endpoint::builder(presets::Minimal)
        .secret_key(key)
        .alpns(alpns)
        .clear_ip_transports()
        .bind_addr((std::net::Ipv4Addr::LOCALHOST, 0))
        .unwrap()
        .bind()
        .await
        .unwrap()
}

#[tokio::test]
async fn the_desktop_link_dials_the_server_as_the_apps_key() {
    use crate::{client::Client, desktop::DESKTOP_ALPN};

    let server = local(SecretKey::from_bytes(&[1; 32]), vec![DESKTOP_ALPN.to_vec()]).await;
    let app_key = SecretKey::from_bytes(&[2; 32]);
    let app = local(app_key.clone(), Vec::new()).await;
    let client = Client::with_endpoint(app, server.addr(), app_key.clone());

    let (dialed, accepted) = tokio::join!(client.desktop_link(), async {
        server.accept().await.unwrap().await.unwrap()
    });
    let dialed = dialed.unwrap().expect("an iroh server has a desktop link");
    assert_eq!(dialed.alpn(), DESKTOP_ALPN);
    assert_eq!(accepted.alpn(), DESKTOP_ALPN);
    assert_eq!(accepted.remote_id(), app_key.public());
    server.close().await;
}

/// Answers one request on `connection`, as the server does.
async fn answer_one(connection: &Connection) {
    use hyper::{server::conn::http1, service::service_fn};

    let (send, recv) = connection.accept_bi().await.unwrap();
    let service = service_fn(|_| async {
        Ok::<_, Infallible>(Response::new(Full::new(Bytes::from_static(b"here"))))
    });
    http1::Builder::new()
        .keep_alive(false)
        .serve_connection(TokioIo::new(tokio::io::join(recv, send)), service)
        .await
        .unwrap();
}

async fn ask(dial: &Dial) -> Result<Reply> {
    dial.send(Method::GET, "/", HeaderMap::new(), Payload::Empty)
        .await
}

#[tokio::test]
async fn a_refresh_drops_a_connection_the_server_no_longer_answers_on() {
    let server = local(SecretKey::generate(), vec![IROH_ALPN.to_vec()]).await;
    let app = local(SecretKey::generate(), Vec::new()).await;
    let dial = Dial::from_endpoint(app, server.addr());

    let (reply, first) = tokio::join!(ask(&dial), async {
        let connection = server.accept().await.unwrap().await.unwrap();
        answer_one(&connection).await;
        connection
    });
    reply.unwrap();

    // The server is there but silent on the first connection from here on.
    // A request stuck on it fails instead of waiting for a timeout.
    let refreshed = timeout(Duration::from_secs(5), async {
        tokio::join!(ask(&dial), dial.refresh())
    });
    let (stuck, dropped) = refreshed.await.expect("a refresh does not wait long");
    assert!(stuck.is_err());
    assert!(dropped);
    assert!(first.closed().await.to_string().contains("closed"));

    let (reply, _second) = tokio::join!(ask(&dial), async {
        let second = server.accept().await.unwrap().await.unwrap();
        answer_one(&second).await;
        second
    });
    reply.unwrap();
    server.close().await;
}

#[tokio::test]
async fn a_refresh_keeps_a_connection_that_answers() {
    let server = local(SecretKey::generate(), vec![IROH_ALPN.to_vec()]).await;
    let app = local(SecretKey::generate(), Vec::new()).await;
    let dial = Dial::from_endpoint(app, server.addr());
    assert!(!dial.refresh().await, "nothing is held yet");

    let ((), _connection) = tokio::join!(
        async {
            ask(&dial).await.unwrap();
            assert!(!dial.refresh().await);
            // On the same connection: the server accepts no second one.
            ask(&dial).await.unwrap();
        },
        async {
            let connection = server.accept().await.unwrap().await.unwrap();
            for _ in 0..3 {
                answer_one(&connection).await;
            }
            connection
        }
    );
    server.close().await;
}

#[tokio::test]
async fn a_refresh_starts_a_stuck_dial_again() {
    let server = local(SecretKey::generate(), vec![IROH_ALPN.to_vec()]).await;
    let app = local(SecretKey::generate(), Vec::new()).await;
    let dial = Dial::from_endpoint(app, server.addr());

    let answered = timeout(Duration::from_secs(5), async {
        tokio::join!(ask(&dial), async {
            // Never answered, as when the app froze while dialing.
            let _stuck = server.accept().await.unwrap();
            let (_, connection) = tokio::join!(dial.refresh(), async {
                let connection = server.accept().await.unwrap().await.unwrap();
                answer_one(&connection).await;
                answer_one(&connection).await;
                connection
            });
            connection
        })
    });
    let (reply, _connection) = answered.await.expect("the dial starts again");
    reply.unwrap();
    server.close().await;
}
