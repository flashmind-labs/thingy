//! Search on X with xAI's hosted `x_search`, which runs on xAI's side and on the person's own
//! Grok plan. Chat models cannot take a hosted tool here, so this makes its own request.

use crate::agent::{
    auth::{grok, grok::GrokTokens},
    provider::{GROK_LIMIT_REACHED, GROK_PLAN_REFUSED},
};
use anyhow::{Context, Result, anyhow, bail, ensure};
use async_trait::async_trait;
use eventsource_stream::Eventsource;
use flashmind::{
    llm::{responses::AccessTokenSource, xai::XaiXSearchOptions},
    types::{
        event::Source,
        tool::{Tool, ToolContext, ToolResult},
    },
};
use futures::StreamExt;
use reqwest::{Client, StatusCode};
use secrecy::ExposeSecret;
use serde::Deserialize;
use serde_json::{Value, json};
use std::{sync::Arc, time::Duration};

/// The plan model that runs the searches, whichever model the chat is on.
const MODEL: &str = "grok-4.7";
/// One call runs many searches on xAI's side.
const TIMEOUT: Duration = Duration::from_secs(300);

pub(crate) struct XSearchTool {
    client: Client,
    /// The plan's Responses endpoint.
    url: String,
    tokens: Arc<GrokTokens>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Args {
    query: String,
    #[serde(default)]
    handles: Vec<String>,
    from_date: Option<String>,
    to_date: Option<String>,
}

struct Found {
    answer: String,
    links: Vec<String>,
}

impl XSearchTool {
    pub(crate) fn new(client: Client, inference: &str, tokens: Arc<GrokTokens>) -> Self {
        Self {
            client,
            url: format!("{inference}/responses"),
            tokens,
        }
    }

    async fn search(&self, args: &Value) -> Result<Found> {
        let args = Args::deserialize(args).context("invalid arguments")?;
        ensure!(!args.query.trim().is_empty(), "the query is empty");
        let options = XaiXSearchOptions {
            allowed_x_handles: args.handles,
            from_date: args.from_date,
            to_date: args.to_date,
            ..Default::default()
        };
        let body = json!({
            "model": MODEL,
            "input": [{ "role": "user", "content": args.query }],
            "tools": [options.to_tool_value()?],
            "store": false,
            "stream": true,
        });

        let token = self.tokens.access_token().await?;
        let response = self
            .client
            .post(&self.url)
            .headers(grok::cli_headers())
            .header("x-grok-model-override", MODEL)
            .bearer_auth(token.expose_secret())
            .timeout(TIMEOUT)
            .json(&body)
            .send()
            .await
            .context("reaching xAI")?;

        match response.status() {
            status if status.is_success() => {}
            StatusCode::FORBIDDEN => bail!(GROK_PLAN_REFUSED),
            StatusCode::TOO_MANY_REQUESTS => bail!(GROK_LIMIT_REACHED),
            status => bail!("xAI answered HTTP {status}"),
        }

        let mut events = response.bytes_stream().eventsource();
        let mut answer = Vec::new();
        let mut links: Vec<String> = Vec::new();

        while let Some(event) = events.next().await {
            let event = event.map_err(|error| anyhow!("reading xAI's answer: {error}"))?;
            let event: Value = serde_json::from_str(&event.data).context("reading xAI's answer")?;

            match event["type"].as_str() {
                Some("response.output_item.done") => {
                    let parts = event["item"]["content"].as_array();

                    for part in parts.into_iter().flatten() {
                        if let Some(text) = part["text"].as_str() {
                            answer.push(text.to_owned());
                        }

                        let cited = part["annotations"].as_array();
                        for link in cited
                            .into_iter()
                            .flatten()
                            .filter_map(|a| a["url"].as_str())
                        {
                            if !links.iter().any(|known| known == link) {
                                links.push(link.to_owned());
                            }
                        }
                    }
                }
                Some("response.completed") => {
                    ensure!(!answer.is_empty(), "xAI gave no answer");

                    return Ok(Found {
                        answer: answer.join("\n\n"),
                        links,
                    });
                }
                Some("response.failed" | "response.incomplete" | "error") => {
                    bail!("xAI did not finish the search");
                }
                _ => {}
            }
        }

        bail!("xAI's answer ended early")
    }
}

#[async_trait]
impl Tool for XSearchTool {
    fn name(&self) -> &str {
        "x_search"
    }
    fn description(&self) -> &str {
        "Search posts on X (Twitter) through the user's Grok plan. Grok searches and answers with links to the posts. Use it for what people say on X, a person's or company's posts, and news as it breaks there; use web_search for the rest. Ask a full question in `query`. It only reads: it cannot post, reply or see the user's own X account. Never send secrets or unnecessary personal data."
    }
    fn parameters(&self) -> Value {
        json!({"type":"object","properties":{"query":{"type":"string","minLength":1,"maxLength":1000},"handles":{"type":"array","maxItems":20,"items":{"type":"string","minLength":1,"maxLength":50},"description":"Only posts from these handles, without @."},"from_date":{"type":"string","description":"First day to include, YYYY-MM-DD."},"to_date":{"type":"string","description":"Day to stop before, YYYY-MM-DD."}},"required":["query"],"additionalProperties":false})
    }
    fn humanize(&self, _args: &Value) -> String {
        "Searching X…".into()
    }
    async fn execute(&self, ctx: ToolContext<'_>) -> Result<ToolResult> {
        Ok(match self.search(&ctx.args).await {
            Ok(Found { answer, links }) => {
                let cited: String = links.iter().map(|link| format!("\n- {link}")).collect();
                let sources = links.into_iter().map(|url| Source { url, title: None });

                ToolResult::success(ctx.tool_call_id, format!("{answer}\n\nSources:{cited}"))
                    .with_sources(sources.collect())
            }
            Err(error) => ToolResult::failure(ctx.tool_call_id, format!("{error:#}")),
        })
    }
}
