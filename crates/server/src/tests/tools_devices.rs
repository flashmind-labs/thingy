use super::*;

/// A link stand-in: resolution never uses the connection.
type Link = &'static str;

fn devices(server: ServerAccess, mac: MacAccess<Link>) -> Devices<Link> {
    Devices {
        server,
        workspace: PathBuf::from("/srv/workspace"),
        mac_name: Some("Sam's MacBook Air".to_owned()),
        mac,
    }
}

#[test]
fn a_call_without_a_device_runs_on_the_server() {
    let both = devices(ServerAccess::Runs, MacAccess::Full("link"));

    assert_eq!(both.resolve(None, Need::Act), Ok(Target::Server));
    assert_eq!(both.resolve(Some(" "), Need::Act), Ok(Target::Server));
    assert_eq!(both.resolve(Some("Server"), Need::Act), Ok(Target::Server));
    assert_eq!(both.resolve(Some("local"), Need::Read), Ok(Target::Server));
}

#[test]
fn in_local_mode_the_default_device_is_the_mac() {
    let local = devices(ServerAccess::Off, MacAccess::Full("link"));
    assert_eq!(local.resolve(None, Need::Act), Ok(Target::Mac(&"link")));

    let off = devices(ServerAccess::Off, MacAccess::FilesOff);
    let refused = off.resolve(None, Need::Read).unwrap_err();
    assert!(refused.contains("Sam's MacBook Air"), "{refused}");

    let alone = devices(ServerAccess::Off, MacAccess::NotConnected);
    assert_eq!(alone.resolve(None, Need::Read), Ok(Target::Server));
    assert!(alone.resolve(None, Need::Act).is_err());
}

#[test]
fn a_mac_not_linked_or_not_allowed_says_why_by_name() {
    let cases = [
        (MacAccess::NotConnected, "not connected"),
        (MacAccess::FilesOff, "Run commands and use files"),
        (MacAccess::Untrusted, "incoming text"),
    ];

    for (mac, why) in cases {
        let devices = devices(ServerAccess::Runs, mac);
        let refused = devices.resolve(Some("mac"), Need::Read).unwrap_err();

        assert!(refused.contains("Sam's MacBook Air"), "{refused}");
        assert!(refused.contains(why), "{refused}");
    }
}

#[test]
fn a_mac_kept_to_reading_reads_and_never_acts() {
    let reads = devices(
        ServerAccess::Runs,
        MacAccess::Reads {
            link: "link",
            acting: READ_ONLY,
        },
    );

    assert_eq!(
        reads.resolve(Some("mac"), Need::Read),
        Ok(Target::Mac(&"link"))
    );
    let refused = reads.resolve(Some("mac"), Need::Act).unwrap_err();
    assert!(refused.contains("reading"), "{refused}");

    let agent = devices(
        ServerAccess::Runs,
        MacAccess::Reads {
            link: "link",
            acting: AGENT,
        },
    );
    assert_eq!(
        agent.resolve(Some("mac"), Need::Read),
        Ok(Target::Mac(&"link"))
    );
    let refused = agent.resolve(Some("mac"), Need::Act).unwrap_err();
    assert!(refused.contains("agent"), "{refused}");
}

#[test]
fn a_turn_on_untrusted_text_reads_the_server_and_acts_nowhere() {
    let untrusted = devices(ServerAccess::Untrusted, MacAccess::Untrusted);

    assert_eq!(untrusted.resolve(None, Need::Read), Ok(Target::Server));
    assert!(untrusted.resolve(None, Need::Act).is_err());
    assert!(untrusted.resolve(Some("mac"), Need::Read).is_err());
}
