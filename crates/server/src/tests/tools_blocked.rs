use super::*;
use flashmind::{
    core::CancellationToken,
    types::{ToolCall, ToolRegistry},
};
use serde_json::json;

#[test]
fn site_refusals_are_blocked() {
    assert!(blocked(
        false,
        "Firecrawl HTTP 403: This website is no longer supported"
    ));
    assert!(blocked(false, "Request failed with status code 403"));
    assert!(blocked(false, "The page answered 429 Too Many Requests"));
    assert!(blocked(
        false,
        "Scrape failed: blocked by anti-bot protection"
    ));
}

#[test]
fn firecrawl_own_errors_are_not_blocked() {
    assert!(!blocked(
        false,
        "Firecrawl HTTP 401: credentials were rejected"
    ));
    assert!(!blocked(false, "Firecrawl HTTP 402: credits are exhausted"));
    assert!(!blocked(
        false,
        "Firecrawl HTTP 429: rate limited, try again shortly"
    ));
    assert!(!blocked(
        false,
        "Firecrawl HTTP 500: temporarily unavailable"
    ));
    assert!(!blocked(false, "Firecrawl HTTP 400: Invalid URL"));
}

#[test]
fn challenge_pages_are_blocked() {
    let cloudflare = "# Just a moment...\n\n**URL:** https://example.com/\n\n## Content\n\n\
                      Enable JavaScript and cookies to continue\n";
    let datadome = "# example.com\n\n**URL:** https://example.com/\n\n## Content\n\n\
                    Please enable JS and disable any ad blocker\n";
    assert!(blocked(true, cloudflare));
    assert!(blocked(true, datadome));
    assert!(blocked(
        true,
        "# Attention Required! | Cloudflare\n\nSorry, you have been blocked"
    ));
}

#[test]
fn real_pages_are_not_blocked() {
    assert!(!blocked(
        true,
        "# Flats in Madrid\n\n## Content\n\n2 bedrooms, 80 m2, 1,200 EUR"
    ));

    let article = format!(
        "# How Cloudflare works\n\n## Content\n\nIts page says \"Just a moment...\" while it \
         checks a browser.\n\n{}",
        "More of the article. ".repeat(300)
    );
    assert!(!blocked(true, &article));
}

#[test]
fn message_points_to_chrome_only_when_it_is_there() {
    let with = blocked_message(Some("www.example.com"), true);
    assert!(with.starts_with("www.example.com blocks automated access"));
    assert!(with.contains("chrome_open"));
    assert!(with.contains("chrome_read"));

    let without = blocked_message(None, false);
    assert!(without.starts_with("This site blocks automated access"));
    assert!(!without.contains("chrome_open"));
    assert!(without.contains("give them the link"));
}

/// A page tool that answers with a fixed result.
struct Fixed {
    success: bool,
    output: &'static str,
}

#[async_trait]
impl Tool for Fixed {
    fn name(&self) -> &str {
        "web_scrape"
    }

    fn description(&self) -> &str {
        "Scrape a page."
    }

    fn parameters(&self) -> Value {
        json!({"type": "object"})
    }

    async fn execute(&self, ctx: ToolContext<'_>) -> Result<ToolResult> {
        Ok(if self.success {
            ToolResult::success(ctx.tool_call_id, self.output)
        } else {
            ToolResult::failure(ctx.tool_call_id, self.output)
        })
    }
}

async fn scrape(inner: Fixed, chrome: bool) -> ToolResult {
    let mut registry = ToolRegistry::new();
    registry.register(guard(Arc::new(inner), chrome));
    let call = ToolCall {
        id: "scrape-1".to_owned(),
        name: "web_scrape".to_owned(),
        arguments: json!({"url": "https://www.example.com/homes/1"}),
    };
    registry
        .execute(&call, None, &CancellationToken::new())
        .await
}

#[tokio::test]
async fn guarded_tool_rewrites_only_blocked_results() {
    let refused = scrape(
        Fixed {
            success: false,
            output: "Firecrawl HTTP 403: This website is no longer supported",
        },
        true,
    )
    .await;
    assert!(matches!(refused, ToolResult::Failure { .. }));
    assert!(
        refused
            .output()
            .starts_with("www.example.com blocks automated access")
    );
    assert!(refused.output().contains("chrome_open"));

    let page = scrape(
        Fixed {
            success: true,
            output: "# Home\n\n## Content\n\n2 bedrooms",
        },
        true,
    )
    .await;
    assert!(matches!(page, ToolResult::Success { .. }));
    assert_eq!(page.output(), "# Home\n\n## Content\n\n2 bedrooms");
}

#[test]
fn page_tools_say_their_calls_run_together_and_send_open_pages_to_chrome() {
    let fixed = || {
        Arc::new(Fixed {
            success: true,
            output: "",
        })
    };
    let with = guard(fixed(), true);
    assert!(with.description().starts_with("Scrape a page. "));
    assert!(with.description().contains("run at the same time"));
    assert!(with.description().contains("chrome_read"));

    let without = guard(fixed(), false);
    assert!(without.description().contains("run at the same time"));
    assert!(!without.description().contains("chrome"));
}
