//! Which handler answers each request.

use super::{
    crons::{create_cron, delete_cron, list_crons, run_cron, toggle_cron, update_cron},
    devices::{
        complete_login, invite_device, join_account, link_device, list_devices, peek_invite,
        register_device, remove_device, start_login, unregister_device,
    },
    grants::{list_grants, revoke_grant},
    groups::{
        answer_group_approval, create_group, delete_group_reminder, get_group, get_group_images,
        group_invite, join_group, leave_group, list_group_reminders, list_groups, peek_group,
        pin_group, send_to_group, share_group_apps,
    },
    location::{
        cross_place, delete_place, list_places, set_timezone, update_location, update_place,
    },
    memories::{
        clear_memories, delete_memory, delete_skill, list_memories, list_memory_reads,
        list_memory_scopes, list_skills, undo_skill, update_memory, update_skill,
    },
    sessions::{
        delete_session, delete_sessions, delete_turn, delete_turns_from, existing_sessions,
        get_file, get_route, get_route_card, get_session, get_session_agents, get_session_files,
        get_session_images, get_session_sources, get_tool_labels, list_chats, list_sessions,
        pin_session, rename_session, search_chats, search_sessions,
    },
    settings::{
        add_app_account, add_mcp_server, connect_app, connect_mcp_server, disconnect_app,
        finish_app_auth, finish_mcp_auth, get_agents, get_app_permissions, get_app_tools,
        get_models, get_owner_models, get_speaking_languages, list_app_accounts, list_apps,
        list_mcp_servers, list_mcp_tools, list_owner_model_choices, remove_app_account,
        remove_mcp_server, set_agents, set_app_permissions, set_auto_model, set_mcp_tool,
        set_model, set_owner_model, set_speaking_languages, set_thinking, start_app_auth,
        test_owner_model,
    },
    *,
};
use crate::api::router::Router;

pub fn router() -> Router {
    retired::routes(Router::default())
        .call(health)
        .stream(chat)
        .call(get_run)
        .call(active_run)
        .call(cancel_run)
        .call(steer_run)
        .call(stop_agent)
        .stream(get_events)
        .call(device_result)
        .call(list_sessions)
        .call(list_chats)
        .call(search_chats)
        .call(alerts::list_alerts)
        .call(alerts::read_alerts)
        .call(alerts::dismiss_alerts)
        .call(ack_notice)
        .call(get_session)
        .call(rename_session)
        .call(delete_session)
        .call(delete_sessions)
        .call(pin_session)
        .call(list_memories)
        .call(delete_memory)
        .call(update_memory)
        .call(clear_memories)
        .call(list_crons)
        .call(create_cron)
        .call(toggle_cron)
        .call(delete_cron)
        .call(update_cron)
        .call(run_cron)
        .call(register_device)
        .call(unregister_device)
        .call(update_location)
        .call(set_timezone)
        .call(list_apps)
        .call(connect_app)
        .call(disconnect_app)
        .call(start_app_auth)
        .call(finish_app_auth)
        .call(list_app_accounts)
        .call(add_app_account)
        .call(remove_app_account)
        .call(suggest_prompts)
        .call(get_app_permissions)
        .call(set_app_permissions)
        .call(get_app_tools)
        .call(answer_approval)
        .call(get_models)
        .call(set_model)
        .call(set_thinking)
        .call(get_owner_models)
        .call(set_owner_model)
        .call(list_owner_model_choices)
        .call(test_owner_model)
        .call(get_speaking_languages)
        .call(set_speaking_languages)
        .call(existing_sessions)
        .call(delete_turn)
        .call(delete_turns_from)
        .call(search_sessions)
        .call(set_auto_model)
        .call(get_agents)
        .call(set_agents)
        .call(link_device)
        .call(list_devices)
        .call(remove_device)
        .call(invite_device)
        .call(peek_invite)
        .call(join_account)
        .call(start_login)
        .call(complete_login)
        .call(create_group)
        .call(list_groups)
        .call(get_group)
        .call(send_to_group)
        .call(group_invite)
        .call(peek_group)
        .call(join_group)
        .call(leave_group)
        .call(pin_group)
        .call(share_group_apps)
        .call(answer_group_approval)
        .call(get_file)
        .call(list_group_reminders)
        .call(delete_group_reminder)
        .call(list_places)
        .call(delete_place)
        .call(update_place)
        .call(cross_place)
        .call(list_memory_reads)
        .call(get_session_images)
        .call(get_session_files)
        .call(get_session_agents)
        .call(get_tool_labels)
        .call(get_session_sources)
        .call(get_route)
        .call(get_route_card)
        .call(list_mcp_servers)
        .call(add_mcp_server)
        .call(connect_mcp_server)
        .call(finish_mcp_auth)
        .call(remove_mcp_server)
        .call(list_mcp_tools)
        .call(set_mcp_tool)
        .call(get_group_images)
        .call(get_updates)
        .call(list_skills)
        .call(update_skill)
        .call(delete_skill)
        .call(undo_skill)
        .call(stock_chart)
        .call(speak_notice)
        .call(list_memory_scopes)
        .duplex(transcribe::transcribe)
        .duplex(transcribe::dictate)
        .call(live::spoken_turns)
        .call(live::say)
        .call(live::filler)
        .call(live::check_utterance)
        .call(live::list_live_engines)
        .duplex(live::live_talk)
        .call(list_grants)
        .call(revoke_grant)
        .call(findings::list_findings)
        .call(findings::update_finding)
        .call(updates::list_updates)
        .call(updates::dismiss_updates)
        .call(updates::open_update_chat)
        .call(credentials::list_credentials)
        .call(credentials::save_credential)
        .call(credentials::remove_credential)
        .call(list_active_runs)
}
