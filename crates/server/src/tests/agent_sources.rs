use super::*;

fn source(url: &str, title: Option<&str>) -> Source {
    Source {
        url: url.to_owned(),
        title: title.map(str::to_owned),
    }
}

#[test]
fn other_tools_and_unsafe_links_are_left_out() {
    let mut sources = ReplySources::default();
    sources.add("memory", &[source("https://memo.example/", None)]);
    sources.add(
        "web_search",
        &[
            source("javascript:alert(1)", None),
            source("ftp://x.example/", None),
        ],
    );
    assert!(sources.is_empty());
}
