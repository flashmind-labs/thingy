use super::{Route, SecretText, route};

const TICKET: &str = "AddamAGCsQq31Uv-08lk";

fn share(ticket: &str) -> Option<Route> {
    Some(Route::Share(SecretText::new(format!(
        "thingy://share#{ticket}"
    ))))
}

#[test]
fn every_form_of_a_share_link_reaches_the_share_dialog() {
    for link in [
        "thingy://share#",
        "thingy://share/#",
        "thingy://share?x=1#",
        "https://thingy.flashmind.com/s#",
        "https://thingy.flashmind.com/s/#",
        "https://thingy.flashmind.com/s?x=1#",
        "https://thingy.flashmind.com:443/s#",
    ] {
        for phone in [true, false] {
            assert_eq!(
                route(&format!("{link}{TICKET}"), phone),
                share(TICKET),
                "{link}"
            );
        }
    }
}

#[test]
fn a_share_address_with_no_ticket_to_read_is_shown_as_no_link() {
    for link in [
        "thingy://share",
        "thingy://share?x=1",
        "thingy://share/x#AAAA",
        "https://thingy.flashmind.com/s",
        "https://thingy.flashmind.com/s?x=1",
    ] {
        assert_eq!(route(link, true), share(""), "{link}");
    }
}

#[test]
fn only_the_exact_scheme_and_host_name_a_link() {
    for link in [
        "thingy://assistant@share?address=x",
        "thingy://oauth@share?code=1",
        "thingy://share@assistant?address=x",
        "thingy://x:y@share#AAAA",
        "thingy://:y@share#AAAA",
        "thingy://share:80#AAAA",
        "thingy://shared#AAAA",
        "thingy://SHARE#AAAA",
        "thingy:share#AAAA",
        "thingy://assistant.share#AAAA",
        "thingy://assistant-x?address=x",
        "thingy://oauthx?code=1",
        "thingy://assistant@evil?address=x",
        "thingy://assistant:80?address=x",
        "http://thingy.flashmind.com/s#AAAA",
        "https://thingy.flashmind.com.evil.example/s#AAAA",
        "https://user@thingy.flashmind.com/s#AAAA",
        "https://thingy.flashmind.com:8443/s#AAAA",
        "https://thingy.flashmind.com/sx#AAAA",
        "https://thingy.flashmind.com/#AAAA",
        "https://evil.example/s#AAAA",
        "file:///s#AAAA",
        "not a link",
        "",
    ] {
        for phone in [true, false] {
            assert_eq!(route(link, phone), None, "{link}");
        }
    }
}

#[test]
fn a_phone_takes_share_links_and_nothing_else() {
    for (link, on_a_computer) in [
        ("thingy://assistant?address=x", Route::Assistant),
        ("thingy://oauth?code=1&state=2", Route::SignIn),
    ] {
        assert_eq!(route(link, true), None, "{link}");
        assert_eq!(route(link, false), Some(on_a_computer), "{link}");
    }
}
