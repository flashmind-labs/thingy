//! Routines: scheduled prompts, listed, created, changed, run and deleted.

use crate::{error::Result, thingy::Service};
use thingy_proto::{
    CreateCron, Cron, DeleteCron, ListCrons, OpenCronChat, RunCron, SuggestCronName, ToggleCron,
    UpdateCron,
};

#[tauri::command]
pub async fn list_crons(thingy: Service<'_>) -> Result<Vec<Cron>> {
    thingy.call(ListCrons {}).await
}

#[tauri::command]
pub async fn create_cron(
    thingy: Service<'_>,
    label: String,
    prompt: String,
    schedule: String,
    bot_id: Option<String>,
    thread: Option<thingy_proto::RoutineThread>,
) -> Result<String> {
    thingy
        .call(CreateCron {
            label,
            prompt,
            schedule,
            bot_id,
            thread,
        })
        .await
}

#[tauri::command]
pub async fn toggle_cron(thingy: Service<'_>, id: String) -> Result<bool> {
    thingy.call(ToggleCron { id }).await
}

/// Renames routine `id` or changes when it runs. `None` leaves that part as it is.
#[tauri::command]
pub async fn update_cron(
    thingy: Service<'_>,
    id: String,
    label: Option<String>,
    schedule: Option<String>,
    bot_id: Option<String>,
    thread: Option<thingy_proto::RoutineThread>,
    clear_bot: Option<bool>,
) -> Result<()> {
    thingy
        .call(UpdateCron {
            id,
            enabled: None,
            label,
            schedule,
            bot_id,
            thread,
            clear_bot: clear_bot.unwrap_or(false),
        })
        .await
}

#[tauri::command]
pub async fn delete_cron(thingy: Service<'_>, id: String) -> Result<()> {
    thingy.call(DeleteCron { id }).await
}

/// Opens routine `id`'s dedicated chat, creating it if needed, and returns its session id.
#[tauri::command]
pub async fn open_cron_chat(thingy: Service<'_>, id: String) -> Result<String> {
    thingy.call(OpenCronChat { id }).await
}

/// Runs routine `id` now and returns the session it runs in.
#[tauri::command]
pub async fn run_cron(thingy: Service<'_>, id: String) -> Result<String> {
    thingy.call(RunCron { id }).await
}

/// A name the server's model made for routine `id` from its task; nothing is saved.
#[tauri::command]
pub async fn suggest_cron_name(thingy: Service<'_>, id: String) -> Result<String> {
    thingy.call(SuggestCronName { id }).await
}
