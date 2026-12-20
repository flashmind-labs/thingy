use super::*;
use crate::protocol::McpTransport;

fn pair(name: &str, value: &str) -> McpSecretPair {
    McpSecretPair {
        name: name.to_owned(),
        value: SecretText::new(value),
    }
}

fn headers_of(auth: McpAuth) -> HeaderMap {
    Auth::try_from(auth)
        .expect("a valid sign-in")
        .headers()
        .expect("headers build")
}

#[test]
fn no_sign_in_and_oauth_send_no_headers() {
    assert!(headers_of(McpAuth::None).is_empty());
    assert!(headers_of(McpAuth::OAuth).is_empty());
}

#[test]
fn a_bearer_token_goes_in_authorization() {
    let headers = headers_of(McpAuth::Bearer {
        token: SecretText::new("  tok-123 "),
    });

    assert_eq!(headers.len(), 1);
    assert_eq!(headers[AUTHORIZATION], "Bearer tok-123");
    assert!(headers[AUTHORIZATION].is_sensitive());
}

#[test]
fn custom_headers_are_each_sent() {
    let headers = headers_of(McpAuth::Headers {
        headers: vec![
            pair("X-API-Key", "key-1"),
            pair("X-Team", "ops"),
            pair("", "a blank row is skipped"),
        ],
    });

    assert_eq!(headers.len(), 2);
    assert_eq!(headers["x-api-key"], "key-1");
    assert_eq!(headers["x-team"], "ops");
    assert!(headers["x-api-key"].is_sensitive());
}

#[test]
fn basic_sign_in_encodes_user_and_password() {
    let headers = headers_of(McpAuth::Basic {
        user: "jo".to_owned(),
        password: SecretText::new("pw"),
    });

    // base64("jo:pw")
    assert_eq!(headers[AUTHORIZATION], "Basic am86cHc=");
}

#[test]
fn bad_sign_ins_are_refused_in_words() {
    let refused = |auth| Auth::try_from(auth).unwrap_err();

    assert_eq!(
        refused(McpAuth::Bearer {
            token: SecretText::new(" ")
        }),
        TransportError::NoToken
    );
    assert_eq!(
        refused(McpAuth::Headers { headers: vec![] }),
        TransportError::NoHeaders
    );
    assert_eq!(
        refused(McpAuth::Headers {
            headers: vec![pair("Bad Name", "v")]
        }),
        TransportError::HeaderName("Bad Name".to_owned())
    );
    assert_eq!(
        refused(McpAuth::Headers {
            headers: vec![pair("X-Key", "line\nbreak")]
        }),
        TransportError::HeaderValue("X-Key".to_owned())
    );
    assert_eq!(
        refused(McpAuth::Basic {
            user: "a:b".to_owned(),
            password: SecretText::new("p")
        }),
        TransportError::UserColon
    );
}

#[test]
fn the_app_sees_names_and_never_values() {
    let (transport, _) = Transport::from_request(McpTransport::Http {
        url: "https://mcp.example.com".to_owned(),
        auth: McpAuth::Headers {
            headers: vec![pair("X-API-Key", "very-secret")],
        },
    })
    .unwrap();
    let info = serde_json::to_string(&transport.info()).unwrap();

    assert!(info.contains("X-API-Key") || info.contains("x-api-key"));
    assert!(!info.contains("very-secret"));
    assert!(!format!("{transport:?}").contains("very-secret"));
}

#[test]
fn a_stdio_server_keeps_its_command_line_and_env_names() {
    let (transport, line) = Transport::from_request(McpTransport::Stdio {
        command: "npx".to_owned(),
        args: vec![
            "-y".to_owned(),
            "@modelcontextprotocol/server-filesystem".to_owned(),
            "~/My Documents".to_owned(),
        ],
        env: vec![pair("API_KEY", "secret")],
        place: McpPlace::Mac,
    })
    .unwrap();

    assert_eq!(
        line,
        "npx -y @modelcontextprotocol/server-filesystem '~/My Documents'"
    );
    assert!(!transport.via_registry());
    assert_eq!(
        transport.info(),
        McpTransportInfo::Stdio {
            command: "npx".to_owned(),
            args: vec![
                "-y".to_owned(),
                "@modelcontextprotocol/server-filesystem".to_owned(),
                "~/My Documents".to_owned(),
            ],
            env: vec!["API_KEY".to_owned()],
            place: McpPlace::Mac,
        }
    );

    let refused = Transport::from_request(McpTransport::Stdio {
        command: "x".to_owned(),
        args: vec![],
        env: vec![pair("1BAD", "v")],
        place: McpPlace::Server,
    })
    .unwrap_err();
    assert_eq!(refused, TransportError::EnvName("1BAD".to_owned()));
}

#[test]
fn transports_survive_the_store_and_old_rows_read_as_before() {
    for request in [
        McpTransport::Http {
            url: "https://a".to_owned(),
            auth: McpAuth::Basic {
                user: "jo".to_owned(),
                password: SecretText::new("pw"),
            },
        },
        McpTransport::Stdio {
            command: "uvx".to_owned(),
            args: vec!["mcp-server-time".to_owned()],
            env: vec![pair("TZ", "Europe/Madrid")],
            place: McpPlace::Server,
        },
    ] {
        let (transport, _) = Transport::from_request(request).unwrap();
        let back = Transport::stored(Some(transport.to_stored()), None, false);
        assert_eq!(back.to_stored(), transport.to_stored());
    }

    let token = Transport::stored(None, Some(SecretString::from("t")), false);
    assert_eq!(
        token.bearer().map(|t| t.expose_secret().to_owned()),
        Some("t".to_owned())
    );
    assert!(matches!(
        Transport::stored(None, None, true),
        Transport::Http {
            proxy: None,
            auth: Auth::SignIn
        }
    ));
    assert!(matches!(
        Transport::stored(None, None, false),
        Transport::Http {
            proxy: None,
            auth: Auth::None
        }
    ));
}
