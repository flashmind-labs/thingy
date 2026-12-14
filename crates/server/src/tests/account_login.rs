use super::*;

/// A token from the sign-in website's own code (`apps/login/src/token.ts`), signed with the
/// secret key of 32 `0x11` bytes for the year 2100.
const WEBSITE_TOKEN: &str = "eyJ2IjoxLCJjb2RlIjoiY2NjY2NjY2NjY2NjY2NjY2NjY2NjY2NjY2NjY2NjY2NjY2NjY2NjY2NjYyIsInN1YiI6ImFuYUBleGFtcGxlLmNvbSIsImVtYWlsIjoiYW5hQGV4YW1wbGUuY29tIiwibmFtZSI6bnVsbCwiZXhwIjo0MTAyNDQ0ODAwfQ.g3hNlykIhGb1_cqOwv7AMahed07UbHM78HM95X5jerGLqHHs7otzBCMCW1blgu5rwcVEnU-l9wGYmgu1iRKxBA";

#[test]
fn a_token_the_website_signed_reads_with_its_public_key() {
    let website = SecretKey::from_bytes(&[0x11; 32]);

    let claims = read_token(WEBSITE_TOKEN, &website.public(), SystemTime::now())
        .expect("the website's token is good");

    assert_eq!(claims.code, "c".repeat(43));
    assert_eq!(claims.sub, "ana@example.com");
    assert_eq!(claims.email.as_deref(), Some("ana@example.com"));
    assert_eq!(claims.name, None);
}

#[test]
fn a_token_reads_with_no_other_key() {
    let other = SecretKey::from_bytes(&[0x22; 32]);

    assert!(read_token(WEBSITE_TOKEN, &other.public(), SystemTime::now()).is_none());
}
