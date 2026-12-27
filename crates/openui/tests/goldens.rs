//! The Rust port against the JS runtime: each program in `tests/corpus`,
//! whole and cut off at many places, parses to what `tests/goldens/generate.ts`
//! recorded from `@openuidev/lang-core`.

use std::fs;
use std::path::Path;

use serde::Deserialize;
use thingy_openui::{Parsed, parse};

/// What the JS runtime made of the program's first `chars` characters.
#[derive(Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct Golden {
    chars: usize,
    has_root: bool,
    incomplete: bool,
    unresolved: Vec<String>,
    errors: Vec<String>,
}

#[test]
fn the_port_matches_the_js_runtime() {
    let tests = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests");
    let mut count = 0;

    for entry in fs::read_dir(tests.join("corpus")).expect("corpus") {
        let path = entry.expect("entry").path();
        let source = fs::read_to_string(&path).expect("program");
        let golden = tests
            .join("goldens")
            .join(path.file_name().expect("name"))
            .with_extension("json");
        let goldens: Vec<Golden> =
            serde_json::from_str(&fs::read_to_string(golden).expect("golden"))
                .expect("golden json");

        for golden in goldens {
            let text: String = source.chars().take(golden.chars).collect();
            let want = Parsed {
                has_root: golden.has_root,
                incomplete: golden.incomplete,
                unresolved: golden.unresolved,
                errors: golden.errors,
            };
            assert_eq!(parse(&text), want, "{}: {text}", path.display());
            count += 1;
        }
    }

    assert!(count > 0, "no goldens");
}
