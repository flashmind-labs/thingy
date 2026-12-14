use super::*;

#[test]
fn repo_names_parse() {
    let name = RepoName::from_str("acme/widget").expect("a valid name");
    assert_eq!(name.to_string(), "acme/widget");
    assert_eq!(name.repo(), "widget");
    for bad in [
        "acme", "a/b/c", "../x", "acme/", "ac me/x", "./x", "acme/..",
    ] {
        assert!(RepoName::from_str(bad).is_err(), "{bad} should not parse");
    }
}

#[test]
fn forgejo_urls_are_made_canonical() {
    let url: ForgejoUrl = " https://git.example.com/api/v1/?x=1 ".parse().unwrap();
    assert_eq!(url.as_ref(), "https://git.example.com");
    let url: ForgejoUrl = "https://code.example.org:3000/forge/".parse().unwrap();
    assert_eq!(url.as_ref(), "https://code.example.org:3000/forge");
    assert_eq!(url.host(), "code.example.org:3000");
    let url: ForgejoUrl = "http://forge.local:3000".parse().unwrap();
    assert_eq!(url.as_ref(), "http://forge.local:3000");
    // Over a VPN a server named like one on the internet can be plain http.
    let url: ForgejoUrl = "http://git.example.com:3000".parse().unwrap();
    assert_eq!(url.as_ref(), "http://git.example.com:3000");
    assert!("ftp://git.example.com".parse::<ForgejoUrl>().is_err());
    assert!("git.example.com".parse::<ForgejoUrl>().is_err());
    assert!(
        "https://me:pw@git.example.com"
            .parse::<ForgejoUrl>()
            .is_err()
    );
}
