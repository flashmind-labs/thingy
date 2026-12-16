//! The app's OAuth callback and login links.

/// Where MCP sign-ins come back for apps that send no redirect of their
/// own: macOS opens Thingy with the link, which `mcp_callback` reads.
pub const MCP_APP_CALLBACK: &str = "thingy://oauth";

/// What a sign-in redirect brought back.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct McpCallback {
    pub code: String,
    pub state: String,
    pub issuer: Option<String>,
}

/// The sign-in result in `url`, if it is `MCP_APP_CALLBACK` with a `code`
/// and a `state`.
pub fn mcp_callback(url: &str) -> Option<McpCallback> {
    let query = url.trim().strip_prefix(MCP_APP_CALLBACK)?;
    let query = query.strip_prefix('/').unwrap_or(query).strip_prefix('?')?;
    let (mut code, mut state, mut issuer) = (None, None, None);

    for pair in query.split('&') {
        let (key, value) = pair.split_once('=').unwrap_or((pair, ""));
        let value = percent_decode(value)?;

        match key {
            "code" => code = Some(value),
            "state" => state = Some(value),
            "iss" => issuer = Some(value),
            _ => {}
        }
    }

    Some(McpCallback {
        code: code.filter(|code| !code.is_empty())?,
        state: state.filter(|state| !state.is_empty())?,
        issuer,
    })
}

/// A query value with `%XX` escapes and `+` decoded, or `None` when it is
/// not valid UTF-8 after.
fn percent_decode(value: &str) -> Option<String> {
    let bytes = value.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut i = 0;

    while i < bytes.len() {
        match bytes[i] {
            b'+' => out.push(b' '),
            b'%' => {
                let hex = std::str::from_utf8(bytes.get(i + 1..i + 3)?).ok()?;
                out.push(u8::from_str_radix(hex, 16).ok()?);
                i += 2;
            }
            byte => out.push(byte),
        }
        i += 1;
    }

    String::from_utf8(out).ok()
}
