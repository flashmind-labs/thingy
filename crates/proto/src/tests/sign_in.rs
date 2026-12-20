use super::*;

#[test]
fn accepts_server_and_invitation_codes() {
    let key = SecretKey::generate();
    let now = SystemTime::now();
    let uri = LinkOffer::for_server(&key, "Assistant", now)
        .unwrap()
        .to_uri();
    let address = format!("iroh:{}", key.public());
    assert_eq!(read_sign_in(&uri).unwrap().address.as_ref(), Some(&address));
    let code = "ABCDE12345";
    let scan = read_sign_in(&pairing_uri(key.public(), code)).unwrap();
    assert_eq!(scan.address, Some(address));
    assert_eq!(scan.code.as_deref(), Some(code));
    assert!(read_sign_in(&join_uri(code)).unwrap().address.is_none());
}

#[test]
fn rejects_stale_offers_and_unrelated_codes() {
    let key = SecretKey::generate();
    let stale =
        LinkOffer::for_server(&key, "Assistant", SystemTime::now() - OFFER_TTL * 2).unwrap();
    assert!(read_sign_in(&stale.to_uri()).is_err());
    assert!(read_sign_in(&pairing_uri(key.public(), "bad")).is_err());
    assert!(read_sign_in("https://example.org").is_err());
}
