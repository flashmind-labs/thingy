//! The Rust port against the JS runtime: each program in `tests/corpus`
//! parses, evaluates and streams to the trees `tests/goldens/generate.ts`
//! recorded from `@openuidev/lang-core` 1.3.0.

use std::fs;
use std::path::Path;

use serde_json::Value as Json;
use thingy_openui::{State, StreamParser, parse};

/// JSON compared loosely where the two runtimes write the same value
/// differently: numbers by value, and a key holding null as a missing key,
/// since JS drops `undefined` where Rust has null.
fn normalize(json: Json) -> Json {
    match json {
        Json::Number(n) => n.as_f64().map_or(Json::Null, |n| serde_json::json!(n)),
        Json::Array(items) => Json::Array(items.into_iter().map(normalize).collect()),
        Json::Object(entries) => Json::Object(
            entries
                .into_iter()
                .filter(|(_, value)| !value.is_null())
                .map(|(key, value)| (key, normalize(value)))
                .collect(),
        ),
        other => other,
    }
}

/// The first place two trees differ, as a path.
fn diff(path: &str, want: &Json, got: &Json) -> Option<String> {
    match (want, got) {
        (Json::Object(a), Json::Object(b)) => {
            for key in a.keys().chain(b.keys().filter(|key| !a.contains_key(*key))) {
                let (x, y) = (
                    a.get(key).unwrap_or(&Json::Null),
                    b.get(key).unwrap_or(&Json::Null),
                );
                if let Some(found) = diff(&format!("{path}/{key}"), x, y) {
                    return Some(found);
                }
            }
            None
        }
        (Json::Array(a), Json::Array(b)) if a.len() == b.len() => a
            .iter()
            .zip(b)
            .enumerate()
            .find_map(|(at, (x, y))| diff(&format!("{path}/{at}"), x, y)),
        _ if want == got => None,
        _ => Some(format!("{path}: want {want}, got {got}")),
    }
}

fn check(name: &str, what: &str, want: &Json, got: impl serde::Serialize) -> Option<String> {
    let got = normalize(serde_json::to_value(got).expect("serializes"));
    let want = normalize(want.clone());
    diff("", &want, &got).map(|found| format!("{name} {what}: {found}"))
}

#[test]
fn the_port_matches_the_js_runtime() {
    let dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/goldens");
    let mut failures = Vec::new();
    let mut count = 0;

    let mut names: Vec<_> = fs::read_dir(&dir)
        .expect("goldens")
        .filter_map(Result::ok)
        .map(|entry| entry.path())
        .collect();
    names.sort();

    for path in names {
        let name = path
            .file_stem()
            .and_then(|stem| stem.to_str())
            .unwrap_or_default()
            .to_owned();

        if path.extension().and_then(|ext| ext.to_str()) != Some("json") || name == "schema" {
            continue;
        }

        let golden: Json =
            serde_json::from_str(&fs::read_to_string(&path).expect("golden")).expect("golden json");
        let source = golden["source"].as_str().expect("source");
        count += 1;

        let result = parse(source);
        failures.extend(check(&name, "parse", &golden["parse"], &result));

        let evaluated = result
            .has_root()
            .then(|| State::new(&result).evaluate(&result));
        failures.extend(check(&name, "evaluated", &golden["evaluated"], &evaluated));

        let mut stream = StreamParser::new();

        for (at, step) in golden["stream"]
            .as_array()
            .expect("stream")
            .iter()
            .enumerate()
        {
            let text = step["text"].as_str().expect("text");
            let complete = step["complete"].as_bool().expect("complete");
            let result = stream.set(text, complete);

            if let Some(failure) = check(
                &name,
                &format!("stream step {at} ({} chars)", text.len()),
                &step["result"],
                &result,
            ) {
                failures.push(failure);
                break;
            }
        }
    }

    assert!(count > 0, "no goldens");
    assert!(
        failures.is_empty(),
        "{} of the goldens differ:\n{}",
        failures.len(),
        failures.join("\n")
    );
}
