use super::*;

#[test]
fn keys_and_tokens_are_redacted() {
    let secrets = [
        "sk-ant-api03-abcdefghijklmnopqrstuvwxyz",
        "sk-proj-ABCDEFGHIJKLMNOP1234",
        "sk_live_ABCDEFGHIJKLMNOP1234",
        "whsec_ABCDEFGHIJKLMNOP1234",
        "ghp_ABCDEFGHIJKLMNOPQRSTUVWX",
        "github_pat_ABCDEFGHIJKLMNOPQRSTUVWX",
        "glpat-ABCDEFGHIJKLMNOPQRST",
        "hf_ABCDEFGHIJKLMNOPQRSTUV",
        "npm_ABCDEFGHIJKLMNOPQRSTUV",
        "pypi-ABCDEFGHIJKLMNOPQRSTUV",
        "AIzaSyA1234567890abcdefghijklmnopq",
        "vck_ABCDEFGHIJKLMNOPQRSTUV",
        "AWS_SECRET_ACCESS_KEY=wJalrXUtnFEMI/K7MDENG/bPxRfiCYEXAMPLEKEY",
        "AKIAIOSFODNN7EXAMPLE",
        "xoxb-123456789012-abcdef",
        "gsk_ABCDEFGHIJKLMNOPQRSTUV",
        "xai-ABCDEFGHIJKLMNOPQRSTUV",
        "Bearer abcdefghijklmnop1234",
        "eyJhbGciOiJIUzI1NiJ9.eyJzdWIiOiIxMjM0NTY3ODkwIn0.dozjgNryP4J3jVmNHl0w5N_XgL0n3I9PlFUP0THsR8U",
        "postgres://admin:hunter2@db.example.com/app",
        "123-45-6789",
    ];

    for secret in secrets {
        let text = format!("copied {secret} here");
        assert!(contains_secret(&text), "{secret}");
        let redacted = redact(&text);
        assert!(redacted.contains(SECRET), "{secret}: {redacted}");
        assert!(redacted.starts_with("copied "), "{redacted}");
    }
}

#[test]
fn a_private_key_is_redacted_to_its_end() {
    let text = "key:\n-----BEGIN OPENSSH PRIVATE KEY-----\nb3BlbnNzaC1rZXk\n-----END OPENSSH PRIVATE KEY-----\nafter";
    assert_eq!(redact(text), format!("key:\n{SECRET}\nafter"));
    // A key cut off by the window is redacted to the end.
    let cut = "-----BEGIN RSA PRIVATE KEY-----\nMIIEow";
    assert_eq!(redact(cut), SECRET);
}

#[test]
fn card_numbers_need_the_luhn_check() {
    assert!(passes_luhn("4012 8888 8888 1881"));
    // Too few kinds of digit to be a real number.
    assert!(!passes_luhn("4111 1111 1111 1111"));
    assert!(passes_luhn("5500-0000-0000-0004"));
    assert!(!passes_luhn("4111 1111 1111 1112"));
    assert!(!passes_luhn("0000 0000 0000 0000"));
    assert!(!passes_luhn("4111"));

    assert_eq!(
        redact("Card 4012 8888 8888 1881 on file"),
        format!("Card {CARD} on file")
    );
    assert_eq!(
        redact("Order 4111 1111 1111 1112 shipped"),
        "Order 4111 1111 1111 1112 shipped"
    );
}

#[test]
fn ordinary_screen_text_stays() {
    let plain = [
        "Inbox (24)",
        "Meeting on 2026-12-17 at 10:30",
        "Call +1 415 555 0132",
        "https://github.com/rust-lang/rust/pull/12345",
        "commit 7aa042b Send prompts typed during an approval",
        "sha256 e3b0c44298fc1c149afbf4c8996fb92427ae41e4649b934ca495991b7852b855",
        "Tracking number 1Z999AA10123456784",
        "skip-navigation",
        "Basic plan",
        "Order #1234567890123",
        "",
    ];

    for text in plain {
        assert!(!contains_secret(text), "{text}");
        assert!(matches!(redact(text), Cow::Borrowed(_)), "{text}");
    }
}

#[test]
fn password_managers_are_blocked_by_default() {
    let shield = Shield::default();
    assert!(shield.on);
    assert!(shield.blocks("1Password", "com.1password.1password"));
    assert!(shield.blocks("1Password 7", "com.agilebits.onepassword7"));
    // By bundle when the name is in another language.
    assert!(shield.blocks("Schlüsselbundverwaltung", "com.apple.keychainaccess"));
    assert!(shield.blocks("Passwörter", "com.apple.Passwords"));
    assert!(shield.blocks("Bitwarden", ""));
    assert!(shield.blocks("bitwarden", "com.bitwarden.desktop"));
    // The system's password prompts, whatever the list.
    assert!(
        Shield {
            on: true,
            blocked: Vec::new()
        }
        .blocks("", "com.apple.SecurityAgent")
    );

    assert!(!shield.blocks("Safari", "com.apple.Safari"));
    assert!(!shield.blocks("Passwordless Demo", "com.example.demo"));
    assert!(!shield.blocks("Helper", "com.1passwordhelper"));
    assert!(!shield.blocks("", ""));
}

#[test]
fn blocked_apps_match_by_name_or_bundle() {
    let shield = Shield {
        on: true,
        blocked: vec![
            "Signal".into(),
            "com.tinyspeck.slackmacgap".into(),
            " ".into(),
        ],
    };
    assert!(shield.blocks("Signal", "org.whispersystems.signal-desktop"));
    assert!(shield.blocks("signal beta", ""));
    assert!(shield.blocks("Slack", "com.tinyspeck.slackmacgap"));
    assert!(!shield.blocks("Signals", ""));
    assert!(!shield.blocks("1Password", "com.1password.1password"));
}

#[test]
fn an_off_shield_blocks_and_redacts_nothing() {
    let shield = Shield {
        on: false,
        ..Shield::default()
    };
    assert!(!shield.blocks("1Password", "com.1password.1password"));
    assert!(!shield.blocks("", "com.apple.securityagent"));
    assert_eq!(shield.redact("123-45-6789"), "123-45-6789");
    assert_eq!(Shield::default().redact("123-45-6789"), SECRET);
}

#[test]
fn password_fields_are_private() {
    assert!(private_field("AXSecureTextField", None, ""));
    assert!(private_field(
        "AXTextField",
        Some("AXSecureTextField"),
        "Email"
    ));
    assert!(private_field("AXTextField", None, "Password"));
    assert!(private_field("AXTextField", None, "Card CVV"));
    assert!(private_field("AXTextField", None, "Your API key"));
    assert!(private_field("AXTextArea", None, "SSH private key"));

    assert!(!private_field("AXTextField", None, "Email"));
    assert!(!private_field("AXTextField", None, "Shipping address"));
    assert!(!private_field("AXTextField", None, "Spinner"));
    assert!(!private_field("AXButton", None, "Show password"));
}

#[test]
fn field_masks_land_on_the_picture() {
    // A 2000 by 1000 point display at x 1000, pictured at 1000 by 500.
    let display = Points {
        x: 1000.0,
        y: 0.0,
        width: 2000.0,
        height: 1000.0,
    };
    let field = Points {
        x: 1200.0,
        y: 100.0,
        width: 400.0,
        height: 40.0,
    };
    let masks = field_masks(&[field], display, (1000.0, 500.0));
    assert_eq!(
        masks,
        vec![Mask {
            x: 96.0,
            y: 46.0,
            width: 208.0,
            height: 28.0
        }]
    );

    // A field on another display has no mask; one at the edge is cut.
    let away = Points { x: 0.0, ..field };
    assert!(field_masks(&[away], display, (1000.0, 500.0)).is_empty());
    let edge = Points { x: 990.0, ..field };
    let cut = field_masks(&[edge], display, (1000.0, 500.0));
    assert_eq!(cut[0].x, 0.0);
    assert_eq!(cut[0].width, 199.0);
}

fn line(text: &str, y: f64) -> ReadLine {
    ReadLine {
        text: text.into(),
        x: 0.1,
        y,
        width: 0.5,
        height: 0.02,
    }
}

#[test]
fn text_masks_cover_secret_lines_only() {
    let lines = [
        line("Settings", 0.9),
        line("API key: sk-proj-ABCDEFGHIJKLMNOP1234", 0.5),
        line("Save", 0.1),
    ];
    let masks = text_masks(&lines, (1000.0, 1000.0));
    assert_eq!(masks.len(), 1);
    let mask = masks[0];
    // The line runs from y 0.5 to 0.52 from the bottom: 480 to 500 from the top.
    assert_eq!(mask.y, 476.0);
    assert_eq!(mask.height, 28.0);
    assert_eq!(mask.x, 94.0);
}

#[test]
fn a_wrapped_key_masks_both_lines() {
    let lines = [
        line("token ghp_ABCDEFGHIJ", 0.52),
        line("KLMNOPQRSTUVWX done", 0.5),
        line("Unrelated", 0.2),
    ];
    let masks = text_masks(&lines, (1000.0, 1000.0));
    assert_eq!(masks.len(), 2);
}

#[test]
fn a_private_key_header_masks_the_block_below() {
    let lines = [line("-----BEGIN RSA PRIVATE KEY-----", 0.8)];
    let masks = text_masks(&lines, (1000.0, 1000.0));
    assert_eq!(masks.len(), 1);
    // It starts at the header and reaches at least 160 pixels down.
    assert!(masks[0].y <= 180.0);
    assert!(masks[0].height >= 180.0);
    assert!(masks[0].width >= 380.0);
}

#[test]
fn paint_blacks_out_masks_and_keeps_alpha() {
    let layout = Layout {
        width: 4,
        height: 2,
        bytes_per_row: 20,
        samples: 4,
        bytes_per_sample: 1,
        alpha: Some(3),
    };
    let mut pixels = vec![0x80; 40];
    let mask = Mask {
        x: 1.2,
        y: 0.0,
        width: 1.0,
        height: 1.0,
    };
    paint(&mut pixels, layout, &[mask]).unwrap();
    // Pixels 1 and 2 of the first row, touched by the mask.
    assert_eq!(&pixels[4..12], &[0, 0, 0, 0xFF, 0, 0, 0, 0xFF]);
    assert_eq!(&pixels[0..4], &[0x80; 4]);
    assert_eq!(&pixels[12..20], &[0x80; 8]);
    assert!(pixels[20..].iter().all(|&byte| byte == 0x80));

    let short = &mut [0; 10];
    assert!(paint(short, layout, &[mask]).is_err());
}
