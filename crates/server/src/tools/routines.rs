//! Tools that make a routine start only when something happened: `event_routine` and `routine_check`.

use crate::{
    account::user::User,
    routines::{
        events::{EventTrigger, Topic},
        source_check::{self, SourceCheck},
    },
};
use async_trait::async_trait;
use flashmind::types::tool::{Tool, ToolContext, ToolResult};
use serde::Deserialize;
use serde_json::{Map, Value, json};
use std::sync::Arc;
use uuid::Uuid;

const MAX_LABEL: usize = 200;
const MAX_TASK: usize = 4000;
const MAX_TOOL_NAME: usize = 128;

pub(crate) struct EventRoutineTool {
    pub user: Arc<User>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct EventRoutineArgs {
    topic: String,
    label: String,
    task: String,
}

#[async_trait]
impl Tool for EventRoutineTool {
    fn name(&self) -> &str {
        "event_routine"
    }

    fn description(&self) -> &str {
        "Create a routine that starts when something happens in a connected app, such as \"tell me \
         when Ana writes\" or \"brief me before each meeting\". Prefer it over a cron_create routine \
         that keeps checking: it costs nothing until the event comes. Only events the task covers \
         start it, so name the sender or subject in the task. Its runs only read: they cannot send, \
         change or delete anything. Write the task as a note to yourself, as for other routines. \
         List, pause or delete it with the cron tools."
    }

    fn parameters(&self) -> Value {
        let topics: Vec<&str> = Topic::ALL.iter().map(|topic| topic.as_ref()).collect();
        json!({
            "type": "object",
            "properties": {
                "topic": {"type": "string", "enum": topics, "description": "What starts it. event_topics says what each covers."},
                "label": {"type": "string", "minLength": 1, "maxLength": MAX_LABEL, "description": "A few words naming the routine, e.g. 'Mail from Ana'"},
                "task": {"type": "string", "minLength": 1, "maxLength": MAX_TASK, "description": "Which events it is for and what to do, as a note to yourself"}
            },
            "required": ["topic", "label", "task"],
            "additionalProperties": false
        })
    }

    async fn execute(&self, ctx: ToolContext<'_>) -> anyhow::Result<ToolResult> {
        let call = ctx.tool_call_id;
        let args: EventRoutineArgs = match serde_json::from_value(ctx.args.clone()) {
            Ok(args) => args,
            Err(error) => return Ok(ToolResult::failure(call, format!("Bad arguments: {error}"))),
        };
        let Ok(topic) = args.topic.parse::<Topic>() else {
            return Ok(ToolResult::failure(
                call,
                format!("Unknown topic {}", args.topic),
            ));
        };

        if args.label.trim().is_empty() {
            return Ok(ToolResult::failure(call, "label is required"));
        }

        if !self.user.event_topics().await?.is_on(topic) {
            return Ok(ToolResult::failure(
                call,
                format!(
                    "The topic {topic} is off, so its events do not arrive. Turn it on with \
                     event_topics first, if the user agrees."
                ),
            ));
        }

        let schedule = EventTrigger(topic).to_string();

        match self
            .user
            .create_cron(&args.label, &schedule, args.task.trim())
            .await
        {
            Ok(id) => {
                self.user.changed("");
                Ok(ToolResult::success(
                    call,
                    format!(
                        "Created event routine \"{}\" (`{id}`), started by: {}.",
                        args.label.trim(),
                        topic.describe()
                    ),
                ))
            }
            Err(error) => Ok(ToolResult::failure(call, error.to_string())),
        }
    }
}

pub(crate) struct RoutineCheckTool {
    pub user: Arc<User>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct RoutineCheckArgs {
    routine: String,
    #[serde(default)]
    tool: Option<String>,
    #[serde(default)]
    arguments: Option<Map<String, Value>>,
}

#[async_trait]
impl Tool for RoutineCheckTool {
    fn name(&self) -> &str {
        "routine_check"
    }

    fn description(&self) -> &str {
        "Give a cron_create routine a source to read before each run: one call of a read tool of a \
         connected app. While the answer is the same as at its last run, the routine is skipped and \
         costs nothing; it still runs once a week. Set it on every routine that watches one source, \
         such as an order, an issue or a search, right after creating it. Do not set it when the \
         routine must run whatever the source says, such as a daily summary or a reminder, or when \
         what it tells depends on the date. The call is tried now, so a wrong one fails here. Leave \
         out tool and arguments to remove the check."
    }

    fn parameters(&self) -> Value {
        json!({
            "type": "object",
            "properties": {
                "routine": {"type": "string", "minLength": 36, "maxLength": 36, "description": "The routine's id, from cron_create or cron_list"},
                "tool": {"type": "string", "minLength": 1, "maxLength": MAX_TOOL_NAME, "description": "The exact name of a connected app's read tool"},
                "arguments": {"type": "object", "description": "The tool's arguments, narrow enough that the answer changes only with news"}
            },
            "required": ["routine"],
            "additionalProperties": false
        })
    }

    async fn execute(&self, ctx: ToolContext<'_>) -> anyhow::Result<ToolResult> {
        let call = ctx.tool_call_id;
        let args: RoutineCheckArgs = match serde_json::from_value(ctx.args.clone()) {
            Ok(args) => args,
            Err(error) => return Ok(ToolResult::failure(call, format!("Bad arguments: {error}"))),
        };
        let Ok(routine) = args.routine.parse::<Uuid>() else {
            return Ok(ToolResult::failure(call, "routine is not a routine id"));
        };
        let check = match (args.tool, args.arguments) {
            (Some(tool), arguments) => Some(SourceCheck {
                tool,
                arguments: Value::Object(arguments.unwrap_or_default()),
            }),
            (None, None) => None,
            (None, Some(_)) => {
                return Ok(ToolResult::failure(call, "arguments need a tool"));
            }
        };

        if let Some(check) = &check
            && let Err(error) = source_check::call(&self.user, check).await
        {
            return Ok(ToolResult::failure(call, format!("Not set: {error:#}")));
        }

        if !self.user.set_source_check(routine, check.as_ref()).await? {
            return Ok(ToolResult::failure(
                call,
                "No repeating scheduled routine has that id.",
            ));
        }

        Ok(ToolResult::success(
            call,
            match check {
                Some(check) => format!(
                    "Set. The routine is skipped while {} answers the same.",
                    check.tool
                ),
                None => "Removed. The routine runs every time.".to_owned(),
            },
        ))
    }
}

#[cfg(test)]
#[path = "../tests/tools_routines.rs"]
mod tests;
