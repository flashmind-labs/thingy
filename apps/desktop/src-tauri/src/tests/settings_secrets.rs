use super::*;
use std::time::{Duration, SystemTime};

#[test]
fn a_listed_secret_reads_times_in_milliseconds() {
    let at = SystemTime::UNIX_EPOCH + Duration::from_millis(1_700_000_000_123);
    let secret = Secret {
        name: "EXAMPLE_TOKEN".into(),
        hosts: vec!["api.example.com".into()],
        created_at: at,
        updated_at: at + Duration::from_secs(1),
        unreadable: true,
        source: None,
    };

    let view = SecretView::from(secret);

    assert_eq!(view.created_at, 1_700_000_000_123);
    assert_eq!(view.updated_at, 1_700_000_001_123);
    assert!(view.unreadable);
}

#[test]
fn each_secret_lists_its_own_always_hosts() {
    let at = SystemTime::UNIX_EPOCH;
    let secret = |name: &str| Secret {
        name: name.into(),
        hosts: vec!["api.example.com".into(), "*.example.com".into()],
        created_at: at,
        updated_at: at,
        unreadable: false,
        source: None,
    };
    let allow = |name: &str, host: &str| SecretAllow {
        name: name.into(),
        host: host.into(),
        created_at: at,
    };

    let views = with_allows(
        vec![secret("A_TOKEN"), secret("B_TOKEN")],
        vec![
            allow("A_TOKEN", "api.example.com"),
            allow("A_TOKEN", "*.example.com"),
        ],
    );

    assert_eq!(views[0].always, ["api.example.com", "*.example.com"]);
    assert!(views[1].always.is_empty());
}

#[test]
fn an_empty_value_is_none_and_a_padded_one_is_trimmed() {
    assert!(tidy_value(SecretText::new("  \n")).is_none());
    let value = tidy_value(SecretText::new(" fake-value\n"));
    assert_eq!(value.as_ref().map(SecretText::expose), Some("fake-value"));
}

#[test]
fn refusals_come_through_as_the_server_worded_them() {
    let refused: Result<()> = Err(ApiError::bad_request("bad host: *").into());
    assert_eq!(
        plain(refused, "secret").unwrap_err().to_string(),
        "bad host: *"
    );

    let gone: Result<()> = Err(ApiError::NotFound {}.into());
    assert!(
        plain(gone, "secret")
            .unwrap_err()
            .to_string()
            .contains("gone")
    );
}
