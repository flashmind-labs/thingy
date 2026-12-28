use super::*;

#[test]
fn names_are_environment_variables_thingy_does_not_set() {
    assert_eq!(
        "GITHUB_TOKEN".parse::<SecretName>().unwrap().as_ref(),
        "GITHUB_TOKEN"
    );
    assert_eq!("_X1".parse::<SecretName>().unwrap().as_ref(), "_X1");
    assert_eq!("github_token".parse::<SecretName>(), Err(NameError::Name));
    assert_eq!("1TOKEN".parse::<SecretName>(), Err(NameError::Name));
    assert_eq!("A-B".parse::<SecretName>(), Err(NameError::Name));
    assert_eq!("".parse::<SecretName>(), Err(NameError::Name));
    assert_eq!(
        "PATH".parse::<SecretName>(),
        Err(NameError::Reserved("PATH".to_owned()))
    );
    assert_eq!(
        "HTTPS_PROXY".parse::<SecretName>(),
        Err(NameError::Reserved("HTTPS_PROXY".to_owned()))
    );
}

#[test]
fn a_pattern_matches_only_the_names_it_covers() {
    let wildcard: HostPattern = "*.GitHub.com.".parse().unwrap();
    let exact: HostPattern = "api.github.com".parse().unwrap();
    assert_eq!(wildcard.as_ref(), "*.github.com");

    for (pattern, host, matches) in [
        (&wildcard, "api.github.com", true),
        (&wildcard, "a.b.github.com", true),
        (&wildcard, "API.GITHUB.COM.", true),
        (&wildcard, "github.com", false),
        (&wildcard, "evil-github.com", false),
        (&wildcard, "github.com.evil.net", false),
        (&exact, "api.github.com", true),
        (&exact, "x.api.github.com", false),
        (&exact, "github.com", false),
    ] {
        assert_eq!(pattern.matches(host), matches, "{pattern:?} {host}");
    }
}

#[test]
fn hosts_are_names_never_addresses_or_patterns_elsewhere() {
    for bad in [
        "",
        "localhost",
        "*",
        "*.com",
        "*.com.*",
        "api.*.com",
        "127.0.0.1",
        "[::1]",
        "api.github.com:443",
        "https://api.github.com",
        "-a.com",
    ] {
        assert!(bad.parse::<HostPattern>().is_err(), "{bad} was taken");
    }
}

#[test]
fn a_placeholder_names_its_secret_and_is_unguessable() {
    let name: SecretName = "GITHUB_TOKEN".parse().unwrap();
    let one = Placeholder::new(&name);
    let two = Placeholder::new(&name);

    assert!(one.as_ref().starts_with("thingy-secret-GITHUB_TOKEN-"));
    assert_ne!(one, two);
    assert!(Placeholder::any_in(one.as_ref().as_bytes()));
}
