//! Requests the planner runs with no model: open an app or a site, close
//! the browser tab in front, scroll, go back or forward, and search the
//! site in front. Each is a few planner lines and the line the user reads;
//! one that fails, or that does not change the screen, goes to the model as
//! usual. "Read this" reads the page before the model's first reply, which
//! saves it one.

use super::lines::Line;
use crate::protocol::desktop::{KeyPress, Tree};
use url::Url;

/// What a request asks for, decided from its words and the screen.
#[derive(Debug, Clone, PartialEq)]
pub(crate) enum Instant {
    /// Lines that do the whole request, and the line the user reads after.
    Run { lines: Vec<Line>, done: String },
    /// The page in Chrome's front tab, read before the model's first reply.
    ReadPage,
}

/// Browsers by the names macOS gives their apps.
const BROWSERS: &[&str] = &[
    "Chrome",
    "Google Chrome",
    "Safari",
    "Arc",
    "Firefox",
    "Brave Browser",
    "Microsoft Edge",
    "Opera",
    "Vivaldi",
    "Dia",
];

/// Sites said by name, and their addresses.
const SITES: &[(&str, &str)] = &[
    ("youtube", "https://www.youtube.com"),
    ("github", "https://github.com"),
    ("gmail", "https://mail.google.com"),
    ("google", "https://www.google.com"),
    ("twitter", "https://x.com"),
    ("x", "https://x.com"),
    ("reddit", "https://www.reddit.com"),
    ("wikipedia", "https://en.wikipedia.org"),
    ("amazon", "https://www.amazon.com"),
    ("linkedin", "https://www.linkedin.com"),
    ("netflix", "https://www.netflix.com"),
    ("hacker news", "https://news.ycombinator.com"),
    ("google maps", "https://www.google.com/maps"),
    ("google calendar", "https://calendar.google.com"),
    ("google drive", "https://drive.google.com"),
];

/// Sites whose search has an address, by host, with the query's parameter.
const SEARCHES: &[(&str, &str, &str)] = &[
    ("x.com", "https://x.com/search", "q"),
    ("twitter.com", "https://x.com/search", "q"),
    ("github.com", "https://github.com/search", "q"),
    (
        "youtube.com",
        "https://www.youtube.com/results",
        "search_query",
    ),
    ("google.com", "https://www.google.com/search", "q"),
    ("reddit.com", "https://www.reddit.com/search/", "q"),
    (
        "wikipedia.org",
        "https://en.wikipedia.org/w/index.php",
        "search",
    ),
    ("amazon.com", "https://www.amazon.com/s", "k"),
];

/// Words that make an `open` a task for the model, as in "open the mail
/// from Anna".
const TASK_WORDS: &[&str] = &[
    "and", "then", "from", "with", "about", "my", "the", "a", "an", "to", "in", "on", "for",
    "that", "this", "it", "tab", "window", "new", "last", "first", "latest",
];
/// The longest app name `open` takes, in words.
const MAX_APP_WORDS: usize = 3;

/// What `said` asks for on `screen`, when no model is needed for it.
pub(crate) fn instant(said: &str, screen: Option<&Tree>) -> Option<Instant> {
    let words = words(said);
    let browser = screen.is_some_and(|tree| BROWSERS.contains(&tree.app.as_str()));
    let press = |keys: &str, done: &str| {
        let press = keys.parse::<KeyPress>().ok()?;
        Some(Instant::Run {
            lines: vec![Line::Press(press)],
            done: done.to_owned(),
        })
    };

    match words.as_str() {
        "close this tab" | "close the tab" | "close tab" | "close this page" if browser => {
            return press("cmd+w", "Closed the tab.");
        }
        "go back" | "back" | "go back a page" if browser => return press("cmd+[", "Went back."),
        "go forward" | "forward" if browser => return press("cmd+]", "Went forward."),
        "scroll down" | "scroll up" | "scroll down a lot" | "scroll up a lot" | "page down"
        | "page up" => {
            let down = words.contains("down");
            let lines = if words.ends_with("a lot") || words.starts_with("page") {
                15
            } else {
                5
            };
            return Some(Instant::Run {
                lines: vec![Line::Scroll {
                    at: None,
                    dx: 0,
                    dy: if down { lines } else { -lines },
                }],
                done: if down {
                    "Scrolled down."
                } else {
                    "Scrolled up."
                }
                .to_owned(),
            });
        }
        "read this" | "read this page" | "read the page" | "read it" | "read this to me"
        | "read it to me" | "what does this say" | "what does it say"
            if screen
                .is_some_and(|tree| matches!(tree.app.as_str(), "Chrome" | "Google Chrome")) =>
        {
            return Some(Instant::ReadPage);
        }
        _ => {}
    }

    if let Some(query) = ["search for ", "search ", "look up "]
        .iter()
        .find_map(|verb| words.strip_prefix(verb))
    {
        return search(query, screen, browser);
    }

    let target = ["open ", "go to ", "launch "]
        .iter()
        .find_map(|verb| words.strip_prefix(verb))?;
    open(target)
}

/// `search for <query>` on the site in front, or `search <site> for <query>`.
fn search(query: &str, screen: Option<&Tree>, browser: bool) -> Option<Instant> {
    // "search youtube for cats" and "search for cats on youtube".
    let named = query
        .split_once(" for ")
        .or_else(|| query.rsplit_once(" on ").map(|(query, site)| (site, query)));
    let (host, query) = match named {
        Some((site, query)) => (site_host(site)?, query),
        None if browser => (front_host(screen?)?, query),
        None => return None,
    };
    let query = query.trim();

    if query.is_empty() {
        return None;
    }

    let (_, address, parameter) = SEARCHES
        .iter()
        .find(|(site, _, _)| host == *site || host.ends_with(&format!(".{site}")))?;
    let mut url = Url::parse(address).ok()?;
    url.query_pairs_mut().append_pair(parameter, query);
    Some(Instant::Run {
        lines: vec![Line::Open(url.to_string())],
        done: format!("Searched for {query}."),
    })
}

/// `open <app or site>`.
fn open(target: &str) -> Option<Instant> {
    let target = target
        .strip_suffix(" app")
        .or_else(|| target.strip_suffix(" website"))
        .or_else(|| target.strip_suffix(" site"))
        .unwrap_or(target)
        .trim();

    if let Some((name, address)) = SITES.iter().find(|(name, _)| *name == target) {
        return Some(opened(address, name));
    }

    // A domain as said: "open github.com".
    if !target.contains(' ') && target.contains('.') {
        let url = Url::parse(&format!("https://{target}")).ok()?;
        let host = url.host_str()?;
        let tld = host.rsplit('.').next().unwrap_or_default();

        if tld.len() >= 2 && tld.chars().all(|c| c.is_ascii_alphabetic()) {
            return Some(opened(url.as_str(), host));
        }

        return None;
    }

    let words: Vec<&str> = target.split_whitespace().collect();

    if words.is_empty()
        || words.len() > MAX_APP_WORDS
        || words.iter().any(|word| TASK_WORDS.contains(word))
    {
        return None;
    }

    // Spoken words come lowercase; apps open by name whatever its case.
    let name = words
        .iter()
        .map(|word| {
            let mut chars = word.chars();
            chars.next().map_or_else(String::new, |first| {
                first.to_uppercase().chain(chars).collect()
            })
        })
        .collect::<Vec<_>>()
        .join(" ");
    Some(Instant::Run {
        lines: vec![Line::Open(name.clone())],
        done: format!("Opened {name}."),
    })
}

fn opened(address: &str, name: &str) -> Instant {
    Instant::Run {
        lines: vec![Line::Open(address.to_owned())],
        done: format!("Opened {name}."),
    }
}

/// The host of a site said by name or as a domain.
fn site_host(site: &str) -> Option<String> {
    let site = site.trim();
    let address = SITES
        .iter()
        .find(|(name, _)| *name == site)
        .map(|(_, address)| (*address).to_owned())
        .unwrap_or_else(|| format!("https://{site}"));
    let host = Url::parse(&address).ok()?.host_str()?.to_owned();
    Some(host.trim_start_matches("www.").to_owned())
}

/// The host of the page in the browser in front, from its address bar.
fn front_host(screen: &Tree) -> Option<String> {
    let value = screen.text.lines().find_map(|line| {
        let lower = line.to_lowercase();
        let field = lower.contains("text field")
            && (lower.contains("address") || lower.contains("search bar"));

        if !field {
            return None;
        }

        let (_, value) = line.split_once("value=\"")?;
        value.split('"').next()
    })?;
    let address = if value.contains("://") {
        value.to_owned()
    } else {
        format!("https://{value}")
    };
    let host = Url::parse(&address).ok()?.host_str()?.to_owned();
    Some(host.trim_start_matches("www.").to_owned())
}

/// `said` in lower case, without punctuation, polite words or a trailing
/// "please".
fn words(said: &str) -> String {
    let lower = said.to_lowercase();
    let mut words: Vec<&str> = lower
        .split(|c: char| c.is_whitespace() || matches!(c, ',' | '!' | '?'))
        .map(|word| word.trim_end_matches('.'))
        .filter(|word| !word.is_empty())
        .collect();
    let polite = [
        "please", "can", "could", "would", "you", "hey", "thingy", "ok", "okay", "now",
    ];

    while words.first().is_some_and(|word| polite.contains(word)) {
        words.remove(0);
    }

    while words.last().is_some_and(|word| *word == "please") {
        words.pop();
    }

    words.join(" ")
}

#[cfg(test)]
#[path = "../../tests/agent_planner_instant.rs"]
mod tests;
