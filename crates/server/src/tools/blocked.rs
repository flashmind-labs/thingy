//! Firecrawl's page tools, telling the model plainly when a site turns automated readers
//! away, and where to read it instead.

use anyhow::Result;
use async_trait::async_trait;
use flashmind::types::tool::{Tool, ToolContext, ToolResult};
use reqwest::Url;
use serde_json::Value;
use std::sync::Arc;

/// Pages longer than this are real content, even when they mention a challenge.
const CHALLENGE_MAX_CHARS: usize = 4000;

/// Text that anti-bot pages (Cloudflare, DataDome, Akamai, Imperva, PerimeterX) show
/// instead of the site, lowercased.
const CHALLENGE_MARKERS: &[&str] = &[
    "just a moment...",
    "attention required! | cloudflare",
    "sorry, you have been blocked",
    "you have been blocked",
    "checking your browser before accessing",
    "enable javascript and cookies to continue",
    "verifying you are human",
    "verify you are human",
    "challenges.cloudflare.com",
    "cf-browser-verification",
    "captcha-delivery.com",
    "datadome",
    "please enable js and disable any ad blocker",
    "access denied",
    "you don't have permission to access",
    "pardon our interruption",
    "request unsuccessful. incapsula",
    "px-captcha",
    "press & hold",
    "are you a robot",
    "uso indebido",
];

/// Firecrawl's failures that say the site, not Firecrawl, refused the request, lowercased.
const REFUSAL_MARKERS: &[&str] = &[
    "firecrawl http 403",
    "status code 401",
    "status code 403",
    "status code 429",
    "401 unauthorized",
    "403 forbidden",
    "429 too many requests",
    "no longer supported",
    "blocked",
    "captcha",
    "anti-bot",
    "bot protection",
    "access denied",
];

/// Firecrawl's answers about its own key and quota, which are not the site's doing.
const FIRECRAWL_OWN: &[&str] = &[
    "firecrawl http 401",
    "firecrawl http 402",
    "firecrawl http 429",
];

/// What a page tool's description adds when the user's Chrome can be reached.
const WITH_CHROME: &str = "Several calls in one reply run at the same time, so ask for every \
     page you need at once. A page open in the user's Chrome, such as one they linked, reads \
     faster and fully with chrome_read: use that first. A site that blocks automated reading \
     comes back saying so; then read it in the user's Chrome with the chrome_ tools.";
/// What it adds otherwise.
const WITHOUT_CHROME: &str = "Several calls in one reply run at the same time, so ask for every \
     page you need at once. A site that blocks automated reading comes back saying so.";

/// `inner`, answering with [`blocked_message`] when the site blocks automated reading.
/// `chrome` says whether the user's Chrome can be reached this turn.
pub(crate) fn guard(inner: Arc<dyn Tool>, chrome: bool) -> Arc<dyn Tool> {
    let description = format!(
        "{} {}",
        inner.description(),
        if chrome { WITH_CHROME } else { WITHOUT_CHROME }
    );
    Arc::new(Guarded {
        inner,
        chrome,
        description,
    })
}

struct Guarded {
    inner: Arc<dyn Tool>,
    chrome: bool,
    description: String,
}

#[async_trait]
impl Tool for Guarded {
    fn name(&self) -> &str {
        self.inner.name()
    }

    fn description(&self) -> &str {
        &self.description
    }

    fn parameters(&self) -> Value {
        self.inner.parameters()
    }

    async fn execute(&self, ctx: ToolContext<'_>) -> Result<ToolResult> {
        let call_id = ctx.tool_call_id.to_owned();
        let host = target_host(&ctx.args);
        let result = self.inner.execute(ctx).await?;

        let success = matches!(result, ToolResult::Success { .. });
        if matches!(result, ToolResult::Interrupt { .. }) || !blocked(success, &result.output()) {
            return Ok(result);
        }

        log::info!(
            "{}: the site blocks automated reading; host={}",
            self.inner.name(),
            host.as_deref().unwrap_or("?")
        );
        Ok(ToolResult::failure(
            &call_id,
            blocked_message(host.as_deref(), self.chrome),
        ))
    }

    fn timeout_secs(&self) -> Option<u64> {
        self.inner.timeout_secs()
    }

    fn max_output_bytes(&self) -> usize {
        self.inner.max_output_bytes()
    }

    fn max_output_lines(&self) -> usize {
        self.inner.max_output_lines()
    }

    fn concurrent(&self) -> bool {
        self.inner.concurrent()
    }

    fn supports_background(&self) -> bool {
        self.inner.supports_background()
    }

    fn humanize(&self, args: &Value) -> String {
        self.inner.humanize(args)
    }
}

/// Whether a page tool's result is the site refusing an automated reader: a failure
/// naming a refusal, or a short page that is an anti-bot challenge.
pub(crate) fn blocked(success: bool, output: &str) -> bool {
    let output = output.to_lowercase();

    if !success {
        return !FIRECRAWL_OWN.iter().any(|own| output.contains(own))
            && REFUSAL_MARKERS.iter().any(|marker| output.contains(marker));
    }

    output.chars().count() <= CHALLENGE_MAX_CHARS
        && CHALLENGE_MARKERS
            .iter()
            .any(|marker| output.contains(marker))
}

/// What the model is told about a site that blocks automated reading.
pub(crate) fn blocked_message(host: Option<&str>, chrome: bool) -> String {
    let site = host.unwrap_or("This site");
    let next = if chrome {
        "Open it in the user's own Chrome with chrome_open, then read it with chrome_read: \
         that uses their real browser session, which the site lets in."
    } else {
        "The user's computer is not connected, so it cannot be read here. Tell the user the \
         site blocks automated reading and give them the link; connecting the Thingy desktop \
         app lets you read it in their Chrome."
    };
    format!(
        "{site} blocks automated access: it answered with an anti-bot check or refused the \
         request, so the web tools cannot read it. {next}"
    )
}

/// The host of the call's `url`, or of the first of its `urls`.
fn target_host(args: &Value) -> Option<String> {
    let url = args
        .get("url")
        .or_else(|| args.get("urls").and_then(|urls| urls.get(0)))
        .and_then(Value::as_str)?;
    Url::parse(url).ok()?.host_str().map(str::to_owned)
}

#[cfg(test)]
#[path = "../tests/tools_blocked.rs"]
mod tests;
