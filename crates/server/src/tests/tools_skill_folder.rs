use super::*;
use serde_json::json;

fn folder(link: &str) -> Option<(String, String, Vec<String>)> {
    GithubFolder::from_link(link).map(|f| (format!("{}/{}", f.owner, f.repo), f.at, f.path))
}

fn tree(value: serde_json::Value) -> Result<Vec<FolderFile>> {
    serde_json::from_value::<Tree>(value)
        .expect("a tree")
        .files()
}

fn entry(path: &str, mode: &str) -> serde_json::Value {
    json!({"path": path, "mode": mode, "sha": "a", "size": 3})
}

#[test]
fn only_github_folders_are_taken_as_folders() {
    assert_eq!(
        folder("https://github.com/acme/skills.git"),
        Some(("acme/skills".into(), "HEAD".into(), vec![]))
    );
    let pdf = Some(("acme/skills".into(), "v2".into(), vec!["pdf".into()]));
    assert_eq!(folder("https://github.com/acme/skills/tree/v2/pdf"), pdf);
    assert_eq!(
        folder("https://github.com/acme/skills/blob/v2/pdf/SKILL.md"),
        pdf
    );
    assert_eq!(
        folder("https://github.com/acme/skills/blob/v2/notes.md"),
        None
    );
    assert_eq!(folder("https://example.com/acme/skills"), None);
}

#[test]
fn a_folder_that_could_reach_outside_is_refused() {
    let skill = entry("SKILL.md", "100644");

    for bad in [
        entry("../x", "100644"),
        entry("/etc/x", "100644"),
        entry("x", "120000"),
    ] {
        assert!(tree(json!({"tree": [skill, bad], "truncated": false})).is_err());
    }

    assert!(tree(json!({"tree": [skill], "truncated": true})).is_err());
    assert!(tree(json!({"tree": [entry("run.sh", "100755")], "truncated": false})).is_err());

    let files = tree(json!({
        "tree": [skill, entry("scripts", "040000"), entry("scripts/run.sh", "100755")],
        "truncated": false
    }))
    .expect("safe");
    assert_eq!(files.len(), 2);
    assert!(files[1].executable);
}
