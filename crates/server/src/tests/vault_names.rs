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
fn a_wildcard_matches_names_under_it_only() {
    let pattern: HostPattern = "*.GitHub.com.".parse().unwrap();

    assert_eq!(pattern.as_ref(), "*.github.com");
    assert!(pattern.matches("api.github.com"));
    assert!(pattern.matches("a.b.github.com"));
    assert!(pattern.matches("API.GITHUB.COM."));
    assert!(!pattern.matches("github.com"));
    assert!(!pattern.matches("evil-github.com"));
    assert!(!pattern.matches("github.com.evil.net"));
}

#[test]
fn an_exact_host_matches_itself_only() {
    let pattern: HostPattern = "api.github.com".parse().unwrap();

    assert!(pattern.matches("api.github.com"));
    assert!(!pattern.matches("x.api.github.com"));
    assert!(!pattern.matches("github.com"));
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
