//! The tools the agent calls, one file per tool or family; `route` and `search` reach outside.

pub(crate) mod args;
pub(crate) mod blocked;
pub(crate) mod bots;
pub(crate) mod browser;
mod cards;
pub(crate) mod chat;
mod connect;
pub(crate) mod dashboards;
pub(crate) mod described;

pub(crate) mod devices;
pub mod fetch;
pub(crate) mod files;
mod habits;
pub(crate) mod js;
pub(crate) mod media;
pub(crate) mod memory;
mod places;
mod progress;
pub(crate) mod renamed;
mod routines;
pub mod search;
pub(crate) mod shell;
pub(crate) mod skills;
pub(crate) mod usage;

pub(crate) use cards::charts::QUOTE as STOCK_QUOTE;
use cards::{charts, image, products};
pub(crate) use cards::{show, stocks};
pub(crate) use chat::{ask_user, suggest};
pub(crate) use connect::ConnectAppTool;
pub(crate) use connect::{app_triggers, mcp_servers, webhooks};
pub(crate) use dashboards::dashboard_query;
pub(crate) use described::{described, time_tool};
pub(crate) use devices::mac;
pub(crate) use devices::{Devices, MacAccess, ServerAccess};
use devices::{alarm, contacts, notify_user, open_app};
pub(crate) use file::SendFileTool;
pub(crate) use files::{documents, file, read_file};
pub(crate) use image::{NAME as SEND_IMAGE, SendImageTool, image_mime};
pub(crate) use install_skill::InstallSkillTool;
pub(crate) use memory::recall_tool;
pub(crate) use notify_user::{NAME as NOTIFY_USER, NotifyUserTool};
pub(crate) use places::trip::{NAME as SHOW_ROUTE, ShowRouteTool};
use places::{location, maps, route};
pub(crate) use read_file::ReadFileTool;
pub(crate) use route::GetRouteTool;
pub use route::Transitous;
pub(crate) use shell::RunCommandTool;
pub(crate) use shell::{command_secrets, server_shell, sessions};
pub(crate) use skills::{install_skill, skill_folder};
pub(crate) use suggest::{
    NAME as SUGGEST_REPLIES, SUGGESTING as SUGGESTING_REPLIES, choice_output, replies_output,
};

use crate::{
    account::user::User,
    app::{App, ChartsBy, Draws},
    protocol::{DeviceAnswer, DeviceKind, Run, SPAWN_AGENT},
};
use flashmind::types::{ToolRegistry, tool::ToolResult};
use search::WebAccess;
use std::sync::Arc;

/// Whether the apps draw the result of `tool` in the chat, beside the tools
/// that send files: its output is never left out of a chat.
pub(crate) fn drawn(tool: &str) -> bool {
    [
        ask_user::NAME,
        cards::NAME,
        charts::CHART,
        charts::STOCK,
        maps::NAME,
        products::NAME,
        SHOW_ROUTE,
        SPAWN_AGENT,
        SUGGEST_REPLIES,
        // The server no longer has it; older chats do.
        "code_agent",
    ]
    .contains(&tool)
}

/// The tool result for what the phone answered a query.
fn device_result(call_id: &str, answer: anyhow::Result<DeviceAnswer>) -> ToolResult {
    match answer {
        Ok(DeviceAnswer::Ok { output }) => ToolResult::success(call_id, output),
        Ok(DeviceAnswer::Err { message }) => ToolResult::failure(call_id, message),
        Err(e) => ToolResult::failure(call_id, format!("Could not reach the user's device: {e}")),
    }
}

/// Where a turn was started, and what the app that started it can show.
pub struct Caller<'a> {
    pub timezone: Option<&'a str>,
    pub origin: DeviceKind,
    pub draws: Draws,
    pub transitous: Option<Arc<Transitous>>,
}

pub fn registry(
    app: Arc<App>,
    run: &Run,
    user: &Arc<User>,
    caller: Caller<'_>,
    web: &WebAccess,
) -> ToolRegistry {
    let Caller {
        timezone,
        origin,
        draws,
        transitous,
    } = caller;
    let run_id = run.id.as_str();
    let mut registry = ToolRegistry::new();
    memory::register(&mut registry, user, &run.session_id);
    registry.register(Arc::new(skills::SkillTool {
        store: app.store.clone(),
        owner: user.skill_owner(),
        folders: skill_folder::ROOT.into(),
    }));
    registry.register(time_tool());

    if let Ok(chat) = run.session_id.parse() {
        registry.register(Arc::new(chat::ChatSearchTool {
            user: user.clone(),
            chat,
            before: None,
        }));
        registry.register(Arc::new(chat::ChatReadTool {
            user: user.clone(),
            chat,
            before: None,
        }));
        registry.register(Arc::new(show::ShowTool {
            user: user.clone(),
            chat,
        }));
    }

    let chat_id = run.session_id.parse().ok();
    registry.register(Arc::new(dashboards::SaveDashboardTool {
        user: user.clone(),
        chat: chat_id,
        pages: true,
    }));
    registry.register(Arc::new(dashboards::ListDashboardsTool {
        user: user.clone(),
    }));
    registry.register(Arc::new(dashboards::DeleteDashboardTool {
        user: user.clone(),
    }));

    crate::routines::cron::register_tools(
        &mut registry,
        app.store.clone(),
        user.clone(),
        Some(run.session_id.as_str()),
        timezone,
    );
    registry.register(Arc::new(location::GetLocationTool { user: user.clone() }));
    registry.register(Arc::new(products::ShowProductsTool {
        search: web.search.clone(),
    }));

    if draws.cards {
        registry.register(Arc::new(cards::ShowCardsTool {
            user: user.clone(),
            search: web.search.clone(),
        }));
    }

    registry.register(Arc::new(habits::HabitTool { user: user.clone() }));

    for kind in places::PlaceToolKind::ALL {
        registry.register(Arc::new(places::PlaceTool {
            user: user.clone(),
            kind,
        }));
    }

    registry.register(Arc::new(routines::EventRoutineTool {
        user: user.clone(),
        chat: run.session_id.parse().ok(),
    }));
    registry.register(Arc::new(routines::RoutineCheckTool { user: user.clone() }));
    registry.register(Arc::new(routines::RoutineContextTool {
        user: user.clone(),
    }));
    // Without a public address nothing can call back.
    if let (Some(chat), Some(_)) = (chat_id, app.public_url()) {
        registry.register(Arc::new(routines::WakeMeTool {
            app: app.clone(),
            user: user.clone(),
            chat,
        }));
    }

    registry.register(Arc::new(progress::TaskProgressTool));

    match draws.charts {
        ChartsBy::Nothing => {}
        ChartsBy::Tools => {
            registry.register(Arc::new(charts::ShowChartTool));
            registry.register(Arc::new(charts::ShowStockChartTool));
        }
        ChartsBy::OpenUi => {
            registry.register(Arc::new(charts::StockQuoteTool));
        }
    }

    // These act on the phone, which a run started on a computer cannot reach.
    if origin == (DeviceKind::Phone {}) {
        registry.register(Arc::new(open_app::OpenAppTool));
        registry.register(Arc::new(alarm::SetAlarmTool));
        registry.register(Arc::new(maps::OpenMapsTool {
            user: user.clone(),
            transitous,
        }));
        registry.register(Arc::new(contacts::ContactsTool {
            app,
            run_id: run_id.to_owned(),
        }));
    }

    registry
}
