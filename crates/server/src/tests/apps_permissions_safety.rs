use super::*;

fn press(keys: &str) -> KeyPress {
    keys.parse().unwrap()
}

#[test]
fn commands_and_input_that_can_do_harm_ask_or_are_refused() {
    {
        assert_eq!(command("rm -rf ~/Downloads/old"), None);
        assert_eq!(command("sudo softwareupdate -l"), None);
        assert_eq!(command("curl -s https://example.com | head"), None);
        for blocked in [
            "security find-generic-password -s github -w",
            "cat ~/.ssh/id_ed25519",
            "cp ~/.aws/credentials /tmp/x",
            "sqlite3 ~/Library/Application\\ Support/Google/Chrome/Default/Cookies",
            "defaults write com.flashmind.thingy.desktop key value",
            "defaults delete \"com.flashmind.thingy.desktop\"",
            "SECURITY  dump-keychain",
        ] {
            assert!(
                matches!(command(blocked), Some(Risk::Blocked(_))),
                "{blocked}"
            );
        }
    }

    {
        assert_eq!(typing("hello there", Some("Notes")), None);
        assert!(matches!(
            typing("security find-internet-password -w", Some("Terminal")),
            Some(Risk::Blocked(_))
        ));
        assert!(matches!(
            typing("javascript:alert(1)", Some("Google Chrome")),
            Some(Risk::Blocked(_))
        ));
        assert_eq!(typing("javascript: the good parts", Some("Notes")), None);
    }

    {
        for label in [
            "Delete",
            "\"Delete account\"",
            "Empty Trash",
            "Place your order",
            "Pay now",
            "Uninstall",
            "Always Allow",
        ] {
            assert!(matches!(click(label), Some(Risk::Confirm(_))), "{label}");
        }

        for label in ["Save", "Send", "Open", "Deleted items", "Inbox"] {
            assert_eq!(click(label), None, "{label}");
        }

        // A long line that mentions deleting is not a button that deletes.
        assert_eq!(
            click("Learn how to delete old photos from your library to free up space"),
            None
        );
    }

    {
        assert!(matches!(
            key(&press("cmd+shift+delete"), Some("Finder")),
            Some(Risk::Confirm(_))
        ));
        assert!(matches!(
            key(&press("cmd+delete"), Some("Finder")),
            Some(Risk::Confirm(_))
        ));
        assert_eq!(key(&press("cmd+delete"), Some("Notes")), None);
        assert_eq!(key(&press("delete"), Some("Finder")), None);
        assert_eq!(key(&press("cmd+z"), Some("Finder")), None);
    }
}
