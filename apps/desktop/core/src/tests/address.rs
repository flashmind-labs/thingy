use super::*;
use iroh::SecretKey;

const ID: &str = "3b6a27bcceb6a42d62a3a8d02a6f0d73653215771de243a63ac048a18b59da29";

fn address() -> AssistantAddress {
    format!("iroh:{ID}").parse().expect("an address")
}

#[test]
fn an_address_is_taken_with_its_prefix_bare_or_in_a_link() {
    let expected = address();
    assert_eq!(expected.to_string(), format!("iroh:{ID}"));

    for text in [
        ID.to_owned(),
        format!("  iroh:{ID}\n"),
        ID.to_ascii_uppercase(),
        format!("thingy://assistant?address=iroh:{ID}"),
        format!("thingy://assistant?address=iroh%3A{ID}"),
        format!("thingy://assistant/?address={ID}"),
    ] {
        assert_eq!(
            text.parse::<AssistantAddress>().as_ref(),
            Ok(&expected),
            "{text}"
        );
    }
}

#[test]
fn a_generated_key_reads_back_as_the_same_address() {
    let id = SecretKey::generate().public();
    let address: AssistantAddress = format!("iroh:{id}").parse().expect("an address");
    assert_eq!(address.to_string(), format!("iroh:{id}"));
}

#[test]
fn anything_else_is_refused() {
    for text in [
        String::new(),
        "iroh:".to_owned(),
        "iroh:nonsense".to_owned(),
        format!("iroh:{}", &ID[1..]),
        format!("iroh:{ID}0"),
        format!("iroh:{ID}@192.0.2.1:4433"),
        format!("iroh:{}zz", &ID[2..]),
        format!("iroh:iroh:{ID}"),
        "https://example.com".to_owned(),
        format!("https://example.com/?address=iroh:{ID}"),
        format!("thingy://login?address=iroh:{ID}"),
        format!("thingy://assistant?key=iroh:{ID}"),
        "thingy://assistant".to_owned(),
    ] {
        assert_eq!(
            text.parse::<AssistantAddress>(),
            Err(AddressError::NotAnAddress),
            "{text}"
        );
    }
}

#[test]
fn a_saved_address_is_text_and_a_bad_one_does_not_load() {
    let saved = serde_json::to_string(&address()).expect("it is text");
    assert_eq!(saved, format!(r#""iroh:{ID}""#));
    assert_eq!(
        serde_json::from_str::<AssistantAddress>(&saved).expect("it loads"),
        address()
    );
    assert!(serde_json::from_str::<AssistantAddress>(r#""iroh:nonsense""#).is_err());
}

#[test]
fn the_address_started_with_wins_then_this_mac_saved_built_and_local() {
    let saved = address();
    let this_mac =
        "iroh:3b6a27bcceb6a42d62a3a8d02a6f0d73653215771de243a63ac048a18b59da29@127.0.0.1:4433";
    let all = || Candidates {
        started_with: Some("https://started.example".to_owned()),
        this_mac: Some(this_mac),
        saved: Some(&saved),
        built_with: Some("https://built.example"),
        local: Some("http://127.0.0.1:1"),
    };
    let chosen = |candidates| chosen_server(candidates).map(|c| (c.address, c.source));

    assert_eq!(
        chosen(all()),
        Some(("https://started.example".to_owned(), AddressSource::Started))
    );
    assert_eq!(
        chosen(Candidates {
            started_with: Some("  ".to_owned()),
            ..all()
        }),
        Some((this_mac.to_owned(), AddressSource::ThisMac))
    );
    assert_eq!(
        chosen(Candidates {
            started_with: None,
            this_mac: None,
            ..all()
        }),
        Some((saved.to_string(), AddressSource::Saved))
    );
    assert_eq!(
        chosen(Candidates {
            started_with: None,
            this_mac: None,
            saved: None,
            ..all()
        }),
        Some(("https://built.example".to_owned(), AddressSource::Built))
    );
    assert_eq!(
        chosen(Candidates {
            local: Some("http://127.0.0.1:1"),
            ..Candidates::default()
        }),
        Some(("http://127.0.0.1:1".to_owned(), AddressSource::Local))
    );
}

#[test]
fn with_no_address_the_app_has_no_server() {
    assert_eq!(chosen_server(Candidates::default()), None);
    assert_eq!(
        chosen_server(Candidates {
            started_with: Some(String::new()),
            built_with: Some(""),
            ..Candidates::default()
        }),
        None
    );
}
