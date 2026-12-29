//! Which handler answers each request.

use super::{
    crons::{
        create_cron, delete_cron, list_crons, open_cron_chat, run_cron, suggest_cron_name,
        toggle_cron, update_cron,
    },
    devices::{
        invite_device, join_account, link_device, list_devices, peek_invite, register_device,
        remove_device, unregister_device,
    },
    grants::{list_grants, revoke_grant},
    location::{
        cross_place, delete_location, delete_place, list_places, set_timezone, update_location,
        update_place,
    },
    memories::{
        build_memory_relations, clear_memories, delete_memory, delete_skill,
        get_embedding_settings, list_memories, list_memory_audit, list_memory_graph,
        list_memory_history, list_memory_improvements, list_memory_reads, list_memory_scopes,
        list_skills, merge_memory_entities, pause_memory_improvement, retry_embedding_move,
        review_memory, set_embedding_model, start_memory_improvement, undo_skill, update_memory,
        update_memory_relation, update_skill,
    },
    secrets,
    sessions::{
        add_highlight, archive_session, delete_session, delete_sessions, delete_turn,
        delete_turns_from, existing_sessions, get_context_usage, get_file, get_route,
        get_route_card, get_session, get_session_agents, get_session_files, get_session_images,
        get_session_sources, get_shown_card, get_tool_arguments, get_tool_labels, get_tool_output,
        list_chats, list_highlights, list_sessions, pin_session, read_session, remove_highlight,
        rename_session, search_chats, search_sessions, sync_session, unread_session,
    },
    settings::{
        add_app_account, add_mcp_server, add_mcp_server_with, connect_app, connect_mcp_server,
        create_rayfish_network, disconnect_app, disconnect_provider_auth, finish_app_auth,
        finish_mcp_auth, finish_provider_auth, get_agent_metrics, get_agents, get_app_permissions,
        get_app_tools, get_compaction_settings, get_composio_integration, get_credits,
        get_custom_instructions, get_email_attachment, get_firecrawl_integration, get_maker_icon,
        get_model_privacy, get_models, get_onepassword, get_owner_models, get_provider_auth,
        get_provider_routing, get_rayfish, get_server_keys, get_speaking_languages, get_tailscale,
        get_usage_details, get_voice_models, invite_to_rayfish_network, join_rayfish_network,
        leave_rayfish_network, list_agent_log, list_app_accounts, list_apps, list_mcp_servers,
        list_mcp_tools, list_model_endpoints, list_owner_model_choices, list_routed_models,
        read_email, refresh_app_tools, refresh_onepassword, remove_app_account, remove_mcp_server,
        rename_mcp_server, search_apps, set_agents, set_app_permissions, set_auto_model,
        set_compaction_settings, set_composio_integration, set_custom_instructions,
        set_firecrawl_integration, set_job_thinking, set_mcp_auth, set_mcp_computer, set_mcp_proxy,
        set_mcp_tool, set_model, set_model_privacy, set_onepassword, set_openrouter_chat,
        set_owner_model, set_provider_routing, set_server_key, set_speaking_languages,
        set_thinking, set_voice_model, sign_in_tailscale, sign_out_tailscale, start_app_auth,
        start_provider_auth, start_telegram_auth, submit_telegram_code, submit_telegram_password,
        test_owner_model, use_rayfish_for_mcp, use_tailscale_for_mcp,
    },
    *,
};
use crate::api::router::Router;

pub fn router() -> Router {
    retired::routes(Router::default())
        .call(health)
        .stream(chat)
        .stream(chat_live)
        .call(get_run)
        .call(active_run)
        .call(cancel_run)
        .call(steer_run)
        .call(drop_steer)
        .call(steer_run_with)
        .call(drop_steer_with)
        .call(stop_agent)
        .stream(get_events)
        .call(device_result)
        .call(answer_secret)
        .call(answer_choice)
        .call(list_sessions)
        .call(list_chats)
        .call(search_chats)
        .call(alerts::list_alerts)
        .call(alerts::read_alerts)
        .call(alerts::dismiss_alerts)
        .call(ack_notice)
        .call(get_session)
        .call(sync_session)
        .call(rename_session)
        .call(delete_session)
        .call(delete_sessions)
        .call(pin_session)
        .call(archive_session)
        .call(list_highlights)
        .call(add_highlight)
        .call(remove_highlight)
        .call(read_session)
        .call(unread_session)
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
        .call(open_cron_chat)
        .call(suggest_cron_name)
        .call(bots::list_bots)
        .call(bots::create_bot)
        .call(bots::update_bot)
        .call(bots::delete_bot)
        .call(register_device)
        .call(unregister_device)
        .call(update_location)
        .call(delete_location)
        .call(set_timezone)
        .call(list_apps)
        .call(search_apps)
        .call(get_composio_integration)
        .call(set_composio_integration)
        .call(get_rayfish)
        .call(create_rayfish_network)
        .call(join_rayfish_network)
        .call(invite_to_rayfish_network)
        .call(leave_rayfish_network)
        .call(get_tailscale)
        .call(sign_in_tailscale)
        .call(sign_out_tailscale)
        .call(get_onepassword)
        .call(set_onepassword)
        .call(refresh_onepassword)
        .call(get_firecrawl_integration)
        .call(set_firecrawl_integration)
        .call(connect_app)
        .call(disconnect_app)
        .call(start_app_auth)
        .call(finish_app_auth)
        .call(start_telegram_auth)
        .call(submit_telegram_code)
        .call(submit_telegram_password)
        .call(list_app_accounts)
        .call(add_app_account)
        .call(remove_app_account)
        .call(suggest_prompts)
        .call(get_app_permissions)
        .call(set_app_permissions)
        .call(get_app_tools)
        .call(refresh_app_tools)
        .call(answer_approval)
        .call(get_models)
        .call(set_model)
        .call(set_thinking)
        .call(get_owner_models)
        .call(set_owner_model)
        .call(set_job_thinking)
        .call(list_owner_model_choices)
        .call(test_owner_model)
        .call(get_provider_auth)
        .call(start_provider_auth)
        .call(finish_provider_auth)
        .call(disconnect_provider_auth)
        .call(set_openrouter_chat)
        .call(get_server_keys)
        .call(set_server_key)
        .call(get_voice_models)
        .call(set_voice_model)
        .call(get_maker_icon)
        .call(get_credits)
        .call(get_usage_details)
        .call(get_agent_metrics)
        .call(list_agent_log)
        .call(get_context_usage)
        .call(get_speaking_languages)
        .call(set_speaking_languages)
        .call(get_custom_instructions)
        .call(set_custom_instructions)
        .call(get_compaction_settings)
        .call(set_compaction_settings)
        .call(get_provider_routing)
        .call(set_provider_routing)
        .call(get_model_privacy)
        .call(set_model_privacy)
        .call(list_model_endpoints)
        .call(list_routed_models)
        .call(get_embedding_settings)
        .call(set_embedding_model)
        .call(retry_embedding_move)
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
        .call(get_file)
        .call(list_places)
        .call(delete_place)
        .call(update_place)
        .call(cross_place)
        .call(list_memory_reads)
        .call(get_session_images)
        .call(get_session_files)
        .call(get_session_agents)
        .call(get_tool_labels)
        .call(get_tool_arguments)
        .call(get_tool_output)
        .call(get_session_sources)
        .call(get_route)
        .call(get_route_card)
        .call(get_shown_card)
        .call(list_mcp_servers)
        .call(add_mcp_server)
        .call(add_mcp_server_with)
        .call(set_mcp_auth)
        .call(set_mcp_proxy)
        .call(set_mcp_computer)
        .call(use_rayfish_for_mcp)
        .call(use_tailscale_for_mcp)
        .call(rename_mcp_server)
        .call(connect_mcp_server)
        .call(finish_mcp_auth)
        .call(remove_mcp_server)
        .call(list_mcp_tools)
        .call(set_mcp_tool)
        .call(get_updates)
        .call(list_skills)
        .call(update_skill)
        .call(delete_skill)
        .call(undo_skill)
        .call(stock_chart)
        .call(speak_notice)
        .call(list_memory_scopes)
        .call(list_memory_history)
        .call(list_memory_graph)
        .call(update_memory_relation)
        .call(merge_memory_entities)
        .call(list_memory_audit)
        .call(review_memory)
        .call(build_memory_relations)
        .call(list_memory_improvements)
        .call(start_memory_improvement)
        .call(pause_memory_improvement)
        .call(read_email)
        .call(get_email_attachment)
        .duplex(transcribe::transcribe)
        .duplex(transcribe::dictate)
        .call(live::spoken_turns)
        .call(live::say)
        .call(live::filler)
        .call(live::check_utterance)
        .call(live::expect_turn)
        .call(live::list_live_engines)
        .duplex(live::live_talk)
        .duplex(browser::watch_browser)
        .call(browser::get_browser_field)
        .call(browser::use_browser_page)
        .call(super::webhooks::list_webhooks)
        .call(super::webhooks::create_webhook)
        .call(super::webhooks::update_webhook)
        .call(super::webhooks::delete_webhook)
        .call(super::webhooks::set_public_url)
        .call(super::cloudflare::get_cloudflare)
        .call(super::cloudflare::start_cloudflare_sign_in)
        .call(super::cloudflare::finish_cloudflare_sign_in)
        .call(super::cloudflare::publish_on_cloudflare)
        .call(super::cloudflare::stop_cloudflare)
        .call(super::cloudflare::remove_cloudflare)
        .call(super::cloudflare::restart_cloudflare)
        .call(super::cloudflare::sign_out_cloudflare)
        .call(super::cloudflare::set_cloudflare_assistant)
        .call(super::dashboards::list_dashboards)
        .call(super::dashboards::get_dashboard)
        .call(super::dashboards::delete_dashboard)
        .call(super::dashboards::query_dashboard_tool)
        .call(super::dashboards::get_dashboard_file)
        .call(super::dashboards::query_dashboard_data)
        .call(super::profile::get_user_profile)
        .call(super::profile::upsert_profile_entry)
        .call(super::profile::delete_profile_entry)
        .call(super::profile::upsert_person_profile)
        .call(super::profile::delete_person_profile)
        .call(super::profile::curate_user_profile)
        .call(list_grants)
        .call(revoke_grant)
        .call(updates::list_updates)
        .call(updates::dismiss_updates)
        .call(updates::open_update_chat)
        .call(credentials::list_credentials)
        .call(credentials::save_credential)
        .call(credentials::remove_credential)
        .call(secrets::list_secrets)
        .call(secrets::add_secret)
        .call(secrets::update_secret)
        .call(secrets::delete_secret)
        .call(secrets::list_secret_allows)
        .call(secrets::forget_secret_allow)
        .call(list_active_runs)
}
