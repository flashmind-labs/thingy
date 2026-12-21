use crate::{account::user::User, store::DuplicateHabit};
use async_trait::async_trait;
use flashmind::types::tool::{Tool, ToolContext, ToolResult};
use serde_json::{Value, json};
use std::sync::Arc;

/// What a `habit` call does, by its `action`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, strum::EnumString)]
#[strum(serialize_all = "snake_case")]
enum Action {
    Create,
    Log,
    Status,
    Delete,
}

/// `habit`: the habits the user tracks.
pub(crate) struct HabitTool {
    pub user: Arc<User>,
}

/// Whether `error` is the store refusing a second habit of the same name.
fn is_duplicate(error: &anyhow::Error) -> bool {
    error.is::<DuplicateHabit>()
}

fn action(args: &Value) -> Option<Action> {
    args.get("action")?.as_str()?.parse().ok()
}

#[async_trait]
impl Tool for HabitTool {
    fn name(&self) -> &str {
        "habit"
    }
    fn description(&self) -> &str {
        "Habits the user tracks. `create` starts tracking one (frequency daily, weekly or weekdays), \
         `log` records a completion, `status` gives one habit's streak, completion rate and recent \
         logs, or lists every habit without a name, and `delete` archives one. Habits are found by \
         name."
    }
    fn parameters(&self) -> Value {
        json!({
            "type": "object",
            "properties": {
                "action": { "type": "string", "enum": ["create", "log", "status", "delete"] },
                "habit": { "type": "string", "description": "The habit's name, e.g. 'Exercise'." },
                "frequency": { "type": "string", "enum": ["daily", "weekly", "weekdays"], "description": "create: how often. Default daily." },
                "value": { "type": "number", "description": "log: amount or count. Default 1." },
                "note": { "type": "string", "description": "log: an optional note." },
                "days": { "type": "integer", "description": "status: how many days back to look. Default 7." }
            },
            "required": ["action"],
            "additionalProperties": false
        })
    }
    fn humanize(&self, args: &Value) -> String {
        match action(args) {
            Some(Action::Create) => "Creating a habit",
            Some(Action::Log) => "Logging a habit",
            Some(Action::Delete) => "Deleting a habit",
            Some(Action::Status) | None => "Checking habits",
        }
        .to_owned()
    }
    async fn execute(&self, ctx: ToolContext<'_>) -> anyhow::Result<ToolResult> {
        let Some(action) = action(&ctx.args) else {
            return Ok(ToolResult::failure(
                ctx.tool_call_id,
                "Give `action`: create, log, status or delete.",
            ));
        };
        let output = match action {
            Action::Create => {
                let name = ctx.args.get("habit").and_then(Value::as_str).unwrap_or("");
                let frequency = ctx
                    .args
                    .get("frequency")
                    .and_then(Value::as_str)
                    .unwrap_or("daily");
                if name.is_empty() {
                    return Ok(ToolResult::failure(ctx.tool_call_id, "habit is required"));
                }

                match self.user.create_habit(name, frequency).await {
                    Ok(_id) => format!("Created habit \"{name}\" ({frequency})."),
                    Err(e) if is_duplicate(&e) => {
                        return Ok(ToolResult::failure(
                            ctx.tool_call_id,
                            format!("a habit named '{}' already exists", name),
                        ));
                    }
                    Err(e) => return Err(e),
                }
            }
            Action::Log => {
                let habit = ctx.args.get("habit").and_then(Value::as_str).unwrap_or("");
                let value = ctx.args.get("value").and_then(Value::as_f64).unwrap_or(1.0);
                let note = ctx.args.get("note").and_then(Value::as_str);

                if habit.is_empty() {
                    return Ok(ToolResult::failure(
                        ctx.tool_call_id,
                        "habit name is required",
                    ));
                }

                match self.user.log_habit(habit, value, note).await {
                    Ok(()) => format!("Logged habit \"{habit}\" ({value})."),
                    Err(e) => {
                        return Ok(ToolResult::failure(ctx.tool_call_id, e.to_string()));
                    }
                }
            }
            Action::Status => {
                let habit = ctx.args.get("habit").and_then(Value::as_str);
                let days = ctx.args.get("days").and_then(Value::as_i64).unwrap_or(7);

                match habit {
                    Some(name) => {
                        let status = self.user.habit_status(name, days).await?;
                        if let Some(error) = status.get("error").and_then(Value::as_str) {
                            return Ok(ToolResult::failure(ctx.tool_call_id, error.to_owned()));
                        }
                        format_habit_status(&status)
                    }
                    None => {
                        let habits = self.user.list_habits().await?;
                        format_habit_list(&habits)
                    }
                }
            }
            Action::Delete => {
                let habit = ctx.args.get("habit").and_then(Value::as_str).unwrap_or("");

                if habit.is_empty() {
                    return Ok(ToolResult::failure(
                        ctx.tool_call_id,
                        "habit name is required",
                    ));
                }

                let archived = self.user.archive_habit(habit).await?;
                if archived {
                    format!("Archived habit \"{habit}\".")
                } else {
                    format!("No habit named \"{habit}\".")
                }
            }
        };
        Ok(ToolResult::success(ctx.tool_call_id, output))
    }
}

fn format_habit_list(habits: &[Value]) -> String {
    if habits.is_empty() {
        return "No habits tracked.".to_owned();
    }

    let lines: Vec<String> = habits
        .iter()
        .map(|h| {
            let name = h.get("name").and_then(Value::as_str).unwrap_or("");
            let freq = h.get("frequency").and_then(Value::as_str).unwrap_or("");
            let streak = h.get("current_streak").and_then(Value::as_i64).unwrap_or(0);
            let logs = h.get("total_logs").and_then(Value::as_i64).unwrap_or(0);
            let created = h.get("created_at").and_then(Value::as_str).unwrap_or("");
            format!(
                "- {name} ({freq}) | streak: {streak} | total_logs: {logs} | created: {created}"
            )
        })
        .collect();
    format!("Habits:\n{}", lines.join("\n"))
}

fn format_habit_status(status: &Value) -> String {
    let name = status.get("name").and_then(Value::as_str).unwrap_or("");
    let freq = status
        .get("frequency")
        .and_then(Value::as_str)
        .unwrap_or("");
    let created = status
        .get("created_at")
        .and_then(Value::as_str)
        .unwrap_or("");
    let days = status
        .get("days_queried")
        .and_then(Value::as_i64)
        .unwrap_or(0);
    let logged = status
        .get("logged_days")
        .and_then(Value::as_i64)
        .unwrap_or(0);
    let rate = status
        .get("completion_rate")
        .and_then(Value::as_f64)
        .unwrap_or(0.0);
    let streak = status
        .get("current_streak")
        .and_then(Value::as_i64)
        .unwrap_or(0);

    let mut lines = vec![
        format!("### Habit: {name} ({freq})"),
        format!(
            "- streak: {streak} | logged: {logged}/{days} days ({:.0}%) | created: {created}",
            rate * 100.0
        ),
    ];

    if let Some(logs) = status.get("logs").and_then(Value::as_array)
        && !logs.is_empty()
    {
        lines.push("- logs:".to_owned());
        for log in logs {
            let date = log.get("date").and_then(Value::as_str).unwrap_or("");
            let total = log.get("total").and_then(Value::as_f64).unwrap_or(0.0);
            let notes = log
                .get("notes")
                .and_then(Value::as_str)
                .filter(|n| !n.is_empty())
                .map(|n| format!(" ({n})"))
                .unwrap_or_default();
            lines.push(format!("  - {date}: {total}{notes}"));
        }
    }

    lines.join("\n")
}

#[cfg(test)]
#[path = "../tests/tools_habits.rs"]
mod tests;
