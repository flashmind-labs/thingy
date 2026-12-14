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
