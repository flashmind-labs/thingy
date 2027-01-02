//! The card a picture or a sound waits on, as a service with a key bills each one. The Grok
//! plan takes no money for a call, so it has none.

use super::{
    services::{Picked, Service, Services},
    tools::{PICTURE_SECS, field},
};
use crate::{
    apps::permissions::{ApprovalPayload, Approved, Asked, Asker, DENIED, SKIPPED, shown_text},
    protocol::Approval,
    tools::shell::command_secrets::AllowFor,
};
use async_trait::async_trait;
use flashmind::types::{
    ToolCall,
    tool::{Tool, ToolContext, ToolResult},
};
use serde_json::Value;
use std::{sync::Arc, time::Duration};

/// What a call makes, as its card says it. Apps offer no "always" for these actions.
pub(super) enum Bill<'a> {
    Picture { prompt: &'a str, sends: usize },
    Edit { prompt: &'a str, sends: usize },
    Audio { text: &'a str, voice: &'a str },
}

/// The card to stop call `ctx` of `tool` with, or `None` when it may run: the user allowed it,
/// or it costs no money.
pub(super) async fn hold(
    services: &Services,
    approved: &Approved,
    tool: &str,
    ctx: &ToolContext<'_>,
    picked: &Picked,
    bill: Bill<'_>,
) -> Option<ToolResult> {
    if picked.service == Service::Grok || approved.take(tool, ctx.tool_call_id, &ctx.args).is_some()
    {
        return None;
    }

    let (app, action, what, detail) = match bill {
        Bill::Picture { prompt, sends } => ("Picture", "make a picture", prompt, Err(sends)),
        Bill::Edit { prompt, sends } => ("Picture", "edit a picture", prompt, Err(sends)),
        Bill::Audio { text, voice } => ("Audio", "make audio", text, Ok(voice)),
    };
    let mut fields = vec![
        field(app, shown_text(what)),
        field(
            "Model",
            shown_text(&format!("{} on {}", picked.model, picked.service.name())),
        ),
    ];
    let price = match detail {
        Ok(voice) => {
            fields.push(field("Voice", shown_text(voice)));
            None
        }
        Err(sends) => {
            match sends {
                0 => {}
                1 => fields.push(field("Sends", "1 picture from this chat".to_owned())),
                n => fields.push(field("Sends", format!("{n} pictures from this chat"))),
            }
            services.estimate_image_cost(picked, None).await
        }
    };

    let account = format!("on this server's {} account", picked.service.name());
    fields.push(field(
        "Cost",
        match price {
            Some(price) => format!("About ${price:.3} {account}"),
            None => format!("Not known before it is made, {account}"),
        },
    ));
    let approval = Approval {
        app: app.to_owned(),
        action: action.to_owned(),
        fields,
        arguments: String::new(),
    };
    Some(ToolResult::interrupt(
        ctx.tool_call_id,
        Arc::new(ApprovalPayload { approval }),
    ))
}

/// `tool` for an agent, which cannot stop on a card: the call waits for `asker`'s answer.
/// `approved` is the one `tool` takes its yes from.
pub(crate) fn asking(
    tool: Arc<dyn Tool>,
    approved: Approved,
    asker: Arc<dyn Asker>,
) -> Arc<dyn Tool> {
    Arc::new(Asking {
        tool,
        approved,
        asker,
    })
}

struct Asking {
    tool: Arc<dyn Tool>,
    approved: Approved,
    asker: Arc<dyn Asker>,
}

impl Asking {
    /// Runs the tool, timed here as the wait for the answer must not be.
    async fn run(&self, from: &ToolContext<'_>) -> anyhow::Result<ToolResult> {
        let cancel = from.cancel_token();
        let mut ctx = ToolContext::new(
            from.tool_call_id,
            from.args.clone(),
            from.working_dir,
            cancel,
        );

        if let Some(progress) = from.progress_sender() {
            ctx = ctx.with_progress(progress);
        }

        tokio::time::timeout(Duration::from_secs(PICTURE_SECS), self.tool.execute(ctx)).await?
    }
}

#[async_trait]
impl Tool for Asking {
    fn name(&self) -> &str {
        self.tool.name()
    }

    fn description(&self) -> &str {
        self.tool.description()
    }

    fn parameters(&self) -> Value {
        self.tool.parameters()
    }

    fn timeout_secs(&self) -> Option<u64> {
        None
    }

    fn humanize(&self, args: &Value) -> String {
        self.tool.humanize(args)
    }

    fn concurrent(&self) -> bool {
        self.tool.concurrent()
    }

    async fn execute(&self, ctx: ToolContext<'_>) -> anyhow::Result<ToolResult> {
        let result = self.run(&ctx).await?;
        let Some(payload) = result
            .payload()
            .and_then(|payload| payload.as_any().downcast_ref::<ApprovalPayload>())
        else {
            return Ok(result);
        };

        let call = ToolCall {
            id: ctx.tool_call_id.to_owned(),
            name: self.name().to_owned(),
            arguments: ctx.args.clone(),
        };
        let asked = self
            .asker
            .ask(
                &call.id,
                &call.name,
                payload.approval.clone(),
                ctx.cancel_token(),
            )
            .await;
        let output = match asked {
            Asked::Allowed(_) => {
                let _allowed = self.approved.allow(&call, AllowFor::Once);
                return self.run(&ctx).await;
            }
            Asked::Denied => DENIED,
            Asked::Skipped => SKIPPED,
        };

        Ok(ToolResult::success(&call.id, output))
    }
}
