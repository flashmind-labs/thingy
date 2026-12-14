use super::*;

fn id() -> EndpointId {
    SecretKey::from_bytes(&[7; 32]).public()
}

#[test]
fn a_url_loses_its_trailing_slash() {
    let address: ServerAddress = " https://example.com/ ".parse().unwrap();
    assert_eq!(address, ServerAddress::Http("https://example.com".into()));
    assert_eq!(address.to_string(), "https://example.com");
}

#[test]
fn an_endpoint_id_reads_back_as_written() {
    let text = format!("iroh:{}", id());
    let address: ServerAddress = text.parse().unwrap();
    assert_eq!(address, ServerAddress::Iroh(EndpointAddr::new(id())));
    assert_eq!(address.to_string(), text);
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

#[tokio::test]
async fn a_server_at_a_url_has_no_desktop_link() {
    let client =
        crate::client::Client::new("http://127.0.0.1:9", SecretKey::from_bytes(&[3; 32])).unwrap();
    assert!(client.desktop_link().await.unwrap().is_none());
}
