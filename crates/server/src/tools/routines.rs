//! Tools for when a routine starts and what its runs see: `event_routine`, `routine_check` and
//! `routine_context`; and `wake_me`, for work that goes on after the reply.

use crate::{
    account::user::User,
    api::webhooks::webhook_url,
    app::App,
    routines::{
        callback::{self, Work},
        events::{EventTrigger, Topic},
        source_check::{self, SourceCheck},
    },
};
use async_trait::async_trait;
use chrono::{Duration, Utc};
use flashmind::types::tool::{Tool, ToolContext, ToolResult};
use serde::Deserialize;
use serde_json::{Map, Value, json};
use std::sync::Arc;
use uuid::Uuid;

const MAX_LABEL: usize = 200;
const MAX_TASK: usize = 4000;
const MAX_TOOL_NAME: usize = 128;

pub(crate) struct EventRoutineTool {
    pub bot_id: Option<String>,
    pub user: Arc<User>,
    /// The chat it is asked for in.
    pub chat: Option<Uuid>,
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
         One with the topic listeners replies in this chat, and the others in a chat of their own. \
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

        let (label, task) = (&args.label, args.task.trim());
        let created = match (&self.bot_id, self.chat) {
            (Some(bot), _) => {
                self.user
                    .create_cron_for_bot(label, &schedule, task, Some(bot), None)
                    .await
            }
            (None, Some(chat)) if topic == Topic::Listeners => {
                self.user
                    .create_cron_in_chat(label, &schedule, task, chat)
                    .await
            }
            _ => self.user.create_cron(label, &schedule, task).await,
        };

        match created {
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
    tool: Option<String>,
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

pub(crate) struct RoutineContextTool {
    pub user: Arc<User>,
}

/// What a routine's runs start with.
#[derive(Clone, Copy, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "snake_case")]
enum StartsWith {
    Chat,
    Fresh,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct RoutineContextArgs {
    routine: Uuid,
    context: StartsWith,
}

#[async_trait]
impl Tool for RoutineContextTool {
    fn name(&self) -> &str {
        "routine_context"
    }

    fn description(&self) -> &str {
        "Choose what each run of a repeating routine starts with. chat, the default: this chat and \
         what its earlier runs found. fresh: only its task note, from scratch. Use fresh only when \
         the user asks for it, or when no run needs the chat or an earlier run, such as a daily \
         weather report. Keep chat for a watch or a check, which must know what it already told. \
         With fresh, put every fact it needs in the task. The chat keeps its messages either way, \
         and results still land in it."
    }

    fn parameters(&self) -> Value {
        json!({
            "type": "object",
            "properties": {
                "routine": {"type": "string", "minLength": 36, "maxLength": 36, "description": "The routine's id, from cron_create or cron_list"},
                "context": {"type": "string", "enum": ["chat", "fresh"], "description": "What each run starts with"}
            },
            "required": ["routine", "context"],
            "additionalProperties": false
        })
    }

    async fn execute(&self, ctx: ToolContext<'_>) -> anyhow::Result<ToolResult> {
        let call = ctx.tool_call_id;
        let args: RoutineContextArgs = match serde_json::from_value(ctx.args.clone()) {
            Ok(args) => args,
            Err(error) => return Ok(ToolResult::failure(call, format!("Bad arguments: {error}"))),
        };
        let fresh = args.context == StartsWith::Fresh;

        if !self.user.set_starts_fresh(args.routine, fresh).await? {
            return Ok(ToolResult::failure(
                call,
                "No repeating routine started by time or place has that id.",
            ));
        }

        Ok(ToolResult::success(
            call,
            match args.context {
                StartsWith::Fresh => "Set. Each run starts from scratch, with only its task.",
                StartsWith::Chat => "Set. Each run sees its chat and its earlier runs.",
            },
        ))
    }
}

/// The latest a check on running work may be: 30 days, in minutes.
const MAX_CHECK_MINUTES: i64 = 30 * 24 * 60;

pub(crate) struct WakeMeTool {
    pub app: Arc<App>,
    pub user: Arc<User>,
    pub chat: Uuid,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct WakeMeArgs {
    note: String,
    check_after_minutes: i64,
}

#[async_trait]
impl Tool for WakeMeTool {
    fn name(&self) -> &str {
        "wake_me"
    }

    fn description(&self) -> &str {
        "Get woken in this chat when a command that goes on after your reply ends, on any machine \
         that has curl and can reach the internet. Returns commands to paste: one starts new work, \
         one waits for work already running. The run it wakes gets your note, the exit code and the \
         last output, and tells the user; it cannot act. If nothing calls back, a check runs \
         after check_after_minutes instead, and the address stops working. \
         An address is used up by its first call: make one per job, and do not call it to test it."
    }

    fn parameters(&self) -> Value {
        json!({
            "type": "object",
            "properties": {
                "note": {"type": "string", "minLength": 1, "maxLength": MAX_TASK, "description": "A note to yourself: what runs and on which machine, how to read its state, and what the user wants to know. The run sees only this, not the chat"},
                "check_after_minutes": {"type": "integer", "minimum": 1, "maximum": MAX_CHECK_MINUTES, "description": "When to check if nothing called back. Take about twice as long as the work should need"}
            },
            "required": ["note", "check_after_minutes"],
            "additionalProperties": false
        })
    }

    fn humanize(&self, _args: &Value) -> String {
        "Waiting for work to end".to_owned()
    }

    async fn execute(&self, ctx: ToolContext<'_>) -> anyhow::Result<ToolResult> {
        let call = ctx.tool_call_id;
        let args: WakeMeArgs = match serde_json::from_value(ctx.args.clone()) {
            Ok(args) => args,
            Err(error) => return Ok(ToolResult::failure(call, format!("Bad arguments: {error}"))),
        };
        let note = args.note.trim();

        if note.is_empty() || note.chars().count() > MAX_TASK {
            return Ok(ToolResult::failure(
                call,
                format!("note takes 1 to {MAX_TASK} characters"),
            ));
        }

        if !(1..=MAX_CHECK_MINUTES).contains(&args.check_after_minutes) {
            return Ok(ToolResult::failure(
                call,
                format!("check_after_minutes goes from 1 to {MAX_CHECK_MINUTES}"),
            ));
        }

        let Some(public_url) = self.app.public_url() else {
            return Ok(ToolResult::failure(
                call,
                "This server has no public address now. Use cron_create to check instead.",
            ));
        };
        let work = Work {
            user: self.user.id(),
            chat: self.chat,
            note,
            check_at: Utc::now() + Duration::minutes(args.check_after_minutes),
        };
        let token = callback::expect(&self.app, work).await?;
        self.user.changed("");
        let url = webhook_url(Some(&public_url), None, &token);

        Ok(ToolResult::success(call, wake_commands(&url)))
    }
}

/// The shell commands that call `url` when work ends, for a POSIX shell on Linux or macOS. Both
/// go on after the shell that started them closes.
fn wake_commands(url: &str) -> String {
    const CURL: &str = "curl -sS -o /dev/null --retry 8 --retry-connrefused";

    format!(
        "Run one of these on the machine that does the work. The address works once and is a \
         secret: leave it out of your reply, unless the user is to run the command.\n\n\
         New work, in place of YOUR COMMANDS (its output goes to the log it prints):\n\
         ```sh\n\
         dir=$(mktemp -d) && cat > \"$dir/job.sh\" <<'WAKE_ME'\n\
         (\n\
         YOUR COMMANDS\n\
         ) > \"$1/log\" 2>&1\n\
         code=$?\n\
         tail -c 3000 \"$1/log\" | {CURL} --data-binary @- \"{url}?exit=$code\"\n\
         WAKE_ME\n\
         nohup sh \"$dir/job.sh\" \"$dir\" > /dev/null 2>&1 &\n\
         echo \"$dir/log\"\n\
         ```\n\n\
         Work already running, with its process id for PID (its exit code is not known; for its \
         last output, put the log in place of /dev/null after tail -c 3000):\n\
         ```sh\n\
         nohup sh -c 'while kill -0 PID 2> /dev/null || ps -p PID > /dev/null 2>&1; do sleep 5; done; tail -c 3000 /dev/null | \
         {CURL} --data-binary @- \"{url}\"' > /dev/null 2>&1 &\n\
         ```"
    )
}
