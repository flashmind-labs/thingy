//! The model view: the account's model and thinking, Auto, and whether
//! agents are on. Changing them is for admins.

use crate::{error::Result, thingy::Service};
use thingy_proto::{
    Agents, GetAgents, GetModels, Models, ReasoningLevel, SetAgents, SetAutoModel, SetModel,
    SetThinking,
};

/// Whether agents are on, so the model view can say what Auto does. Admins only.
#[tauri::command]
pub async fn get_agents(thingy: Service<'_>) -> Result<Agents> {
    thingy.call(GetAgents {}).await
}

/// Turns agents on or off for everyone. Admins only.
#[tauri::command]
pub async fn set_agents(thingy: Service<'_>, enabled: bool) -> Result<Agents> {
    thingy.call(SetAgents { enabled }).await
}

/// The caller's model settings. `choices` is empty unless they are an
/// admin, and the bar shows the picker only when it is not.
#[tauri::command]
pub async fn get_models(thingy: Service<'_>) -> Result<Models> {
    thingy.call(GetModels {}).await
}

#[tauri::command]
pub async fn set_model(thingy: Service<'_>, id: String) -> Result<Models> {
    thingy.call(SetModel { id }).await
}

#[tauri::command]
pub async fn set_thinking(thingy: Service<'_>, level: ReasoningLevel) -> Result<Models> {
    thingy.call(SetThinking { level }).await
}

#[tauri::command]
pub async fn set_auto_model(thingy: Service<'_>, enabled: bool) -> Result<Models> {
    thingy.call(SetAutoModel { enabled }).await
}
