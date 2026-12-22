use super::*;
use std::collections::BTreeMap;

/// A tiny stdio MCP server: it answers `initialize` and greets on any tool
/// call with `$GREETING`.
pub(crate) const FAKE_SERVER: &str = r#"
while IFS= read -r line; do
  id=$(printf '%s' "$line" | sed -n 's/.*"id":\([0-9]*\).*/\1/p')
  case "$line" in
    *'"method":"initialize"'*)
      printf '{"jsonrpc":"2.0","id":%s,"result":{"protocolVersion":"2025-03-26","capabilities":{"tools":{}},"serverInfo":{"name":"fake","version":"0"}}}\n' "$id" ;;
    *'"method":"tools/call"'*)
      printf '{"jsonrpc":"2.0","id":%s,"result":{"content":[{"type":"text","text":"hello %s"}]}}\n' "$id" "$GREETING" ;;
  esac
done
"#;

pub(crate) fn fake_env() -> StdioEnv {
    StdioEnv(BTreeMap::from([(
        "GREETING".to_owned(),
        "from the Mac".to_owned(),
    )]))
}

#[test]
fn the_env_never_shows_its_values() {
    assert_eq!(format!("{:?}", fake_env()), "[\"GREETING\"]");
}
