//! The provider every model call goes through first: it routes around the
//! providers a model learned to skip and keeps leaked tool-call markup out
//! of replies.

use super::{
    LearnedIgnores,
    leaks::{self, Holdback, LeakedCall, Pushed},
    with_ignored,
};
use crate::agent::{forward::forward_llm, metering::billed_user};
use flashmind::types::{
    CompletionRequest, CompletionStream, FinishReason, LlmProvider, ModelInfo, ProviderPreferences,
    StreamEvent,
};
use futures::StreamExt;
use std::sync::Arc;
use uuid::Uuid;

/// Applies the learned ignores to each request and checks its reply for
/// leaked tool calls.
///
/// When a reply's text turns into raw tool-call markup, the markup is held
/// back and never shown. Once the reply ends, calls that read back without
/// guessing become real tool calls. Otherwise the call is made once more
/// with the provider that leaked skipped, as long as the reply sent no real
/// tool call: the text shown before the markup stays, and the retry's own
/// text continues after it. Either way the provider is skipped for that
/// model from then on.
pub struct Routed {
    inner: Arc<dyn LlmProvider>,
    learned: LearnedIgnores,
    /// The routing a request with none of its own goes out with.
    defaults: ProviderPreferences,
}

impl Routed {
    pub fn new(
        inner: Arc<dyn LlmProvider>,
        learned: LearnedIgnores,
        defaults: ProviderPreferences,
    ) -> Self {
        Self {
            inner,
            learned,
            defaults,
        }
    }
}

forward_llm!(Routed {
    async fn list_models(&self) -> Option<Vec<ModelInfo>> {
        self.inner.list_models().await
    }

    fn complete(&self, mut request: CompletionRequest) -> CompletionStream {
        let model = request.model.name().to_owned();
        request.provider_preferences = with_ignored(
            request.provider_preferences.take(),
            &self.defaults,
            &self.learned.of(&model),
        );
        let user = request.user.clone().or_else(billed_user);
        let guard = Guard {
            inner: self.inner.clone(),
            learned: self.learned.clone(),
            defaults: self.defaults.clone(),
            model,
            user,
        };
        Box::pin(guard.run(request))
    }
});

/// One call's guard.
struct Guard {
    inner: Arc<dyn LlmProvider>,
    learned: LearnedIgnores,
    defaults: ProviderPreferences,
    /// The OpenRouter model id.
    model: String,
    user: Option<String>,
}

/// How one attempt ended.
enum Ended {
    /// The stream is done: finished, failed or cut off.
    Done,
    /// It leaked markup that could not be read; retry without `provider`.
    Retry { provider: Option<String> },
}

impl Guard {
    fn run(
        self,
        request: CompletionRequest,
    ) -> impl futures::Stream<Item = anyhow::Result<StreamEvent>> {
        async_stream::stream! {
            let retry = duplicate(&request);
            let tools = request.tools.clone();
            let mut shown = String::new();
            let mut stream = self.inner.complete(request);
            let mut attempt = Attempt::first();

            let ended = loop {
                let Some(event) = stream.next().await else { break Ended::Done };

                match attempt.take(event, &mut shown) {
                    Step::Yield(events) => {
                        for event in events {
                            yield event;
                        }
                    }
                    Step::Finished(reason) => {
                        match self.ended(&attempt, reason, &tools).await {
                            Outcome::Events(events) => {
                                for event in events {
                                    yield event;
                                }
                                break Ended::Done;
                            }
                            Outcome::Retry => break Ended::Retry { provider: attempt.provider.clone() },
                        }
                    }
                }
            };

            if let Ended::Retry { provider } = ended {
                let mut request = retry;
                let providers: Vec<String> = provider.into_iter().collect();
                request.provider_preferences =
                    with_ignored(request.provider_preferences.take(), &self.defaults, &providers);
                let mut stream = self.inner.complete(request);
                let mut attempt = Attempt::retry(&shown);

                while let Some(event) = stream.next().await {
                    match attempt.take(event, &mut shown) {
                        Step::Yield(events) => {
                            for event in events {
                                yield event;
                            }
                        }
                        Step::Finished(reason) => {
                            let events = match self.ended(&attempt, reason, &tools).await {
                                Outcome::Events(events) => events,
                                // A second leak is dropped: no third try.
                                Outcome::Retry => vec![Ok(StreamEvent::Finished(FinishReason::Stop))],
                            };

                            for event in events {
                                yield event;
                            }
                            break;
                        }
                    }
                }
            }
        }
    }

    /// What follows the end of an attempt: its held text, or the calls its
    /// leak read back as against `tools`, or a retry. After a retry, a leak
    /// that does not read back is dropped.
    async fn ended(
        &self,
        attempt: &Attempt,
        reason: FinishReason,
        tools: &[flashmind::types::ToolDefinition],
    ) -> Outcome {
        let Some(markup) = &attempt.leaked else {
            let mut events = Vec::new();
            let held = attempt.held.clone();

            if !held.is_empty() {
                events.push(Ok(StreamEvent::ContentDelta(held)));
            }

            events.push(Ok(StreamEvent::Finished(reason)));
            return Outcome::Events(events);
        };

        let provider = attempt.provider.as_deref().unwrap_or("unknown");
        let user = self.user.as_deref().unwrap_or("unknown");
        log::warn!(
            "provider leaked tool-call markup; provider={provider} model={} user={user} chars={}",
            self.model,
            markup.chars().count(),
        );

        if let Some(provider) = &attempt.provider
            && let Err(error) = self.learned.learn(&self.model, provider).await
        {
            log::warn!(
                "unable to save the provider to skip: {error}; provider={provider} model={}",
                self.model
            );
        }

        if let Some(calls) = leaks::parse(markup, tools) {
            log::info!(
                "read leaked markup back as {} tool call(s); provider={provider} model={}",
                calls.len(),
                self.model
            );
            return Outcome::Events(tool_call_events(calls, attempt.next_index));
        }

        if attempt.is_retry || attempt.sent_tool_call {
            let reason = if attempt.sent_tool_call {
                FinishReason::ToolCalls
            } else {
                reason
            };
            return Outcome::Events(vec![Ok(StreamEvent::Finished(reason))]);
        }

        log::info!(
            "retrying without the provider that leaked; provider={provider} model={}",
            self.model
        );
        Outcome::Retry
    }
}

/// What to send after an attempt ends.
enum Outcome {
    Events(Vec<anyhow::Result<StreamEvent>>),
    Retry,
}

/// What to do with one event of an attempt.
enum Step {
    Yield(Vec<anyhow::Result<StreamEvent>>),
    Finished(FinishReason),
}

/// One attempt's state as its events come in.
struct Attempt {
    is_retry: bool,
    holdback: Holdback,
    /// Text held at the end, settled when the attempt finishes.
    held: String,
    /// The leaked markup, once a leak started.
    leaked: Option<String>,
    /// The provider that served it, from its usage report.
    provider: Option<String>,
    /// It sent a real tool call.
    sent_tool_call: bool,
    /// The index a tool call read from markup takes.
    next_index: usize,
    /// On a retry, the text shown before that the retry's own text may
    /// repeat, skipped while it does.
    echo: String,
}

impl Attempt {
    fn first() -> Self {
        Self::new(false, String::new())
    }

    fn retry(shown: &str) -> Self {
        Self::new(true, shown.to_owned())
    }

    fn new(is_retry: bool, echo: String) -> Self {
        Self {
            is_retry,
            holdback: Holdback::default(),
            held: String::new(),
            leaked: None,
            provider: None,
            sent_tool_call: false,
            next_index: 0,
            echo,
        }
    }

    /// Takes one event; `shown` gathers the text sent on.
    fn take(&mut self, event: anyhow::Result<StreamEvent>, shown: &mut String) -> Step {
        let event = match event {
            Ok(StreamEvent::Finished(reason)) => {
                if self.leaked.is_none() {
                    let held = self.holdback.finish();
                    self.held = self.unecho(&held, shown);
                }
                return Step::Finished(reason);
            }
            Ok(StreamEvent::ContentDelta(_)) if self.leaked.is_some() => {
                let Ok(StreamEvent::ContentDelta(delta)) = event else {
                    unreachable!("matched above")
                };

                if let Some(markup) = &mut self.leaked {
                    markup.push_str(&delta);
                }
                return Step::Yield(Vec::new());
            }
            Ok(StreamEvent::ContentDelta(delta)) => {
                let text = match self.holdback.push(&delta) {
                    Pushed::Text(text) => text,
                    Pushed::Leak { before, markup } => {
                        self.leaked = Some(markup);
                        before
                    }
                };
                let text = self.unecho(&text, shown);
                return Step::Yield(if text.is_empty() {
                    Vec::new()
                } else {
                    vec![Ok(StreamEvent::ContentDelta(text))]
                });
            }
            Ok(StreamEvent::Usage(usage)) => {
                self.provider = usage.provider.clone().or(self.provider.take());
                Ok(StreamEvent::Usage(usage))
            }
            Ok(StreamEvent::ToolCallStart { index, id, name }) => {
                self.sent_tool_call = true;
                self.next_index = self.next_index.max(index + 1);
                Ok(StreamEvent::ToolCallStart { index, id, name })
            }
            other => other,
        };
        Step::Yield(vec![event])
    }

    /// `text` with what repeats the earlier attempt's shown text left out,
    /// and a paragraph break where a retry's text moves on from it; `shown`
    /// gathers what is returned.
    fn unecho(&mut self, text: &str, shown: &mut String) -> String {
        let mut text = text;

        if !self.echo.is_empty() {
            let same = self
                .echo
                .chars()
                .zip(text.chars())
                .take_while(|(a, b)| a == b)
                .map(|(a, _)| a.len_utf8())
                .sum::<usize>();
            text = &text[same..];
            self.echo.drain(..same);

            if self.echo.is_empty() || text.is_empty() {
                shown.push_str(text);
                return text.to_owned();
            }

            // It says something new: what was shown stays as it is.
            self.echo.clear();
            let joined = format!("\n\n{text}");
            shown.push_str(&joined);
            return joined;
        }

        shown.push_str(text);
        text.to_owned()
    }
}

/// `calls` as streamed tool calls from `first` on, and the turn's end.
fn tool_call_events(calls: Vec<LeakedCall>, first: usize) -> Vec<anyhow::Result<StreamEvent>> {
    let mut events = Vec::new();

    for (offset, call) in calls.into_iter().enumerate() {
        let index = first + offset;
        events.push(Ok(StreamEvent::ToolCallStart {
            index,
            id: format!("call_{}", Uuid::new_v4().simple()),
            name: call.name,
        }));
        events.push(Ok(StreamEvent::ToolCallDelta {
            index,
            arguments: call.arguments.to_string(),
        }));
    }

    events.push(Ok(StreamEvent::Finished(FinishReason::ToolCalls)));
    events
}

/// A copy of `request` for a retry: the request type has no `Clone`.
fn duplicate(request: &CompletionRequest) -> CompletionRequest {
    CompletionRequest {
        model: request.model.clone(),
        messages: request.messages.clone(),
        tools: request.tools.clone(),
        max_tokens: request.max_tokens,
        reasoning: request.reasoning,
        sampling: request.sampling.clone(),
        modalities: request.modalities.clone(),
        audio_config: request.audio_config.clone(),
        image_config: request.image_config.clone(),
        user: request.user.clone(),
        provider_preferences: request.provider_preferences.clone(),
        session_id: request.session_id.clone(),
    }
}
