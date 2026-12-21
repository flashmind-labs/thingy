use super::*;

#[test]
fn validates_openui_dashboard_source() {
    let valid = [
        "root = Stack([head, map])",
        "$picked = \"a1\"",
        "head = Heading(\"Auctions\", \"Selected: \" + $picked)",
        "map = Map([Pin(\"Albatera\", 38.179, -0.869, \"84k EUR\", \"warn\", \"a1\")], $picked, \"Costa Blanca\")",
    ]
    .join("\n");
    assert_eq!(validate_openui_source(&valid), Ok(()));

    let empty = validate_openui_source("   ").unwrap_err();
    assert!(empty.contains("empty"));

    let unknown = validate_openui_source("root = Stack([Widget(\"x\")])").unwrap_err();
    assert!(unknown.contains("Widget"));

    let unresolved = validate_openui_source("root = Stack([missing])").unwrap_err();
    assert!(unresolved.contains("missing"));

    let broken = validate_openui_source("root = Stack([Heading(\"unterminated").unwrap_err();
    assert!(broken.contains("incomplete"));
}
