//! Thingy desktop. A tray app whose bar opens on a double tap of Option.

mod bar;
mod center;
mod chat;
mod desktop;
mod error;
mod events;
mod meeting;
mod navigation;
mod notices;
mod palette;
mod platform;
mod report;
mod settings;
mod thingy;
mod tray;
mod voice;

use std::sync::Arc;
#[cfg(target_os = "macos")]
use tauri::ActivationPolicy;
use tauri::{App, AppHandle, Manager, RunEvent, WindowEvent};
#[cfg(not(any(target_os = "android", target_os = "ios")))]
use tauri_plugin_autostart::{MacosLauncher, ManagerExt};
use tauri_plugin_deep_link::DeepLinkExt;
use thingy::{Thingy, state::StateFile};
use thingy_desktop_core::events::Events;
use thingy_desktop_core::thingy::{Chats, Setup};
use voice::Voice;

/// Passed to Thingy when it starts as a login item, so it stays in the tray.
#[cfg(not(any(target_os = "android", target_os = "ios")))]
const LOGIN_ARG: &str = "--login";

#[cfg(not(any(target_os = "android", target_os = "ios")))]
pub fn run() {
    run_with(tauri::generate_context!());
}

pub fn run_with(context: tauri::Context) {
    #[cfg(any(target_os = "android", target_os = "ios"))]
    let _ = thingy_proto::https::crypto_provider().install_default();

    let _log = platform::logfile::start();
    log::info!("Thingy {} starting", env!("CARGO_PKG_VERSION"));
    // SAFETY: nothing else runs yet; Tauri starts its threads below.
    #[cfg(all(unix, not(any(target_os = "android", target_os = "ios"))))]
    if let Some(refresh) = unsafe { platform::login_path::adopt(&context.config().identifier) } {
        std::thread::spawn(move || refresh.run());
    }
    let builder = tauri::Builder::default();
    #[cfg(target_os = "windows")]
    let builder = builder.plugin(tauri_plugin_single_instance::init(|app, _, _| {
        if let Err(e) = center::open(app) {
            log::warn!("opening the existing window: {e}");
        }
    }));
    #[cfg(all(target_os = "macos", feature = "sparkle"))]
    let builder = if cfg!(debug_assertions) {
        builder
    } else {
        builder.plugin(tauri_plugin_sparkle_updater::init())
    };
    #[cfg(not(any(target_os = "macos", target_os = "android", target_os = "ios")))]
    let builder = builder.plugin(tauri_plugin_updater::Builder::new().build());
    #[cfg(not(any(target_os = "android", target_os = "ios")))]
    let builder = builder.plugin(tauri_plugin_autostart::init(
        MacosLauncher::LaunchAgent,
        Some(vec![LOGIN_ARG]),
    ));
    #[cfg(any(target_os = "android", target_os = "ios"))]
    let builder = builder
        .plugin(tauri_plugin_opener::init())
        .plugin(tauri_plugin_barcode_scanner::init())
        .plugin(tauri_plugin_geolocation::init());
    #[cfg(target_os = "android")]
    let builder = builder
        .plugin(chat::photos::init())
        .plugin(chat::phone_speech::init());
    builder
        .plugin(tauri_plugin_deep_link::init())
        .plugin(tauri_plugin_notification::init())
        .manage(Arc::new(chat::clipboard::ImageClipboard::default()))
        .manage(Arc::new(chat::browser::BrowserWatch::default()))
        .manage(settings::listeners::WatchedStream::default())
        .manage(chat::sessions::WatchedCommands::default())
        .manage(Arc::new(chat::dictation::Dictations::default()))
        .register_asynchronous_uri_scheme_protocol(
            settings::dashboard_pages::SCHEME,
            settings::dashboard_pages::serve,
        )
        .setup(|app| Ok(setup(app)?))
        .on_page_load(|webview, _| bar::zoom::on_load(webview))
        .on_window_event(|window, event| match event {
            // Only the bar is a popover; the other windows stay put. Live
            // mode goes on in the orb, so the microphone never runs unseen.
            WindowEvent::Focused(true) if window.label() == bar::LABEL => {
                if let Some(thingy) = window.app_handle().try_state::<Arc<Thingy>>()
                    && let Some(session) = thingy.session()
                {
                    notices::notify::dismiss_session(window.app_handle(), &session);
                }
            }
            WindowEvent::Focused(false)
                if window.label() == bar::LABEL
                    && window.is_visible().unwrap_or(false)
                    // Live mode's panel stays up while the user works.
                    && !bar::is_panel(window.app_handle()) =>
            {
                bar::hide(window.app_handle());

                if let Some(voice) = window.app_handle().try_state::<Arc<Voice>>()
                    && voice.is_live()
                {
                    voice.minimize();
                }
            }
            WindowEvent::Moved(at) if window.label() == voice::avatar::LABEL => {
                voice::avatar::moved(window, *at);
            }
            WindowEvent::CloseRequested { api, .. } => {
                if center::hide_on_close(window) {
                    api.prevent_close();
                }
            }
            WindowEvent::Destroyed => {
                window
                    .app_handle()
                    .state::<Arc<chat::dictation::Dictations>>()
                    .stop_in(window.label());

                if center::is_center(window.label()) {
                    // Its chat is not on screen any more, so its notices must
                    // not be held back as seen.
                    window
                        .app_handle()
                        .state::<center::Shown>()
                        .clear(window.label());
                }

                center::window::forget(window.app_handle(), window.label());
                center::closed(window.app_handle(), window.label());
            }
            #[cfg(any(target_os = "android", target_os = "ios"))]
            WindowEvent::Suspended => {
                if let Some(connection) = window
                    .app_handle()
                    .try_state::<thingy::connection::Connection>()
                {
                    connection.suspended();
                }

                center::window::on_window_event(window, event);
            }
            #[cfg(any(target_os = "android", target_os = "ios"))]
            WindowEvent::Resumed => {
                if let Some(connection) = window
                    .app_handle()
                    .try_state::<thingy::connection::Connection>()
                {
                    connection.resumed();
                }

                thingy::location::resumed(window.app_handle());
                center::window::on_window_event(window, event);
            }
            // Minimizing, covering and backgrounding pause the page.
            _ => center::window::on_window_event(window, event),
        })
        .invoke_handler(counted(tauri::generate_handler![
            bar::app::link_offer,
            bar::app::open_url,
            bar::app::quit,
            bar::app::set_autostart,
            bar::app::set_notice_voice,
            bar::app::set_mac_access,
            bar::app::set_privacy,
            bar::app::set_background,
            bar::app::settings,
            bar::app::start_over,
            bar::app::status,
            bar::app::unlink,
            bar::live::cancel_live,
            bar::live::dismiss_notice,
            bar::live::avatar_menu,
            bar::live::avatar_state,
            bar::live::avatar_talk,
            bar::live::avatar_warm,
            bar::live::avatar_tuck,
            bar::live::throw_avatar,
            bar::live::fit_avatar,
            bar::live::hold_notice,
            bar::live::leave_live,
            bar::live::leave_live_now,
            bar::live::live_approval,
            bar::live::live_chats,
            bar::live::live_sheet,
            bar::live::live_tap,
            bar::live::notice_card,
            bar::live::open_approval,
            bar::live::open_notice,
            bar::live::play_notice,
            bar::live::set_send_on_pause,
            bar::live::set_pause_length,
            bar::live::live_ask,
            bar::live::live_mic,
            bar::live::set_speak_replies,
            bar::live::set_voice_sounds,
            bar::live::set_show_avatar,
            bar::live::toggle_live,
            meeting::meeting_discard,
            meeting::meeting_drag,
            meeting::meeting_fit,
            meeting::meeting_later,
            meeting::meeting_mic,
            meeting::meeting_retry,
            meeting::meeting_start,
            meeting::meeting_state,
            meeting::meeting_stop,
            meeting::meeting_write,
            bar::appearance::appearance,
            bar::appearance::set_appearance,
            bar::pasted_image::read_pasted_image,
            bar::window::hide_bar,
            bar::window::resize_bar,
            bar::window::redraw_bar_shadow,
            bar::zoom::set_zoom_level,
            bar::zoom::zoom_level,
            thingy::connection::server_connection,
            thingy::assistant::assistant,
            thingy::assistant::connect_assistant,
            thingy::assistant::scan_assistant,
            thingy::devices::invite_phone,
            thingy::devices::approve_device_link,
            thingy::devices::join_account,
            thingy::devices::list_devices,
            thingy::devices::remove_device,
            thingy::devices::use_here,
            thingy::signout::sign_in,
            thingy::signout::sign_out,
            notices::alerts::alerts_dismiss,
            notices::alerts::alerts_list,
            notices::alerts::alerts_read,
            center::targets::center_open,
            center::targets::center_open_new_window,
            center::targets::center_pending,
            center::targets::center_set_target,
            center::window::center_close_window,
            center::window::center_make_room,
            center::window::center_give_back_room,
            center::window::open_center,
            chat::approvals::answer_agent_approval,
            chat::approvals::read_email,
            chat::approvals::save_email_attachment,
            chat::approvals::answer_approval,
            chat::approvals::answer_secret,
            chat::approvals::answer_choice,
            chat::files::copy_diagram_image,
            chat::files::file_data,
            chat::files::open_file,
            chat::files::picture,
            chat::files::picture_thumb,
            chat::files::reveal_file,
            chat::files::save_file,
            chat::files::save_files_zip,
            chat::files::save_picture,
            chat::files::save_text,
            chat::phone_speech::download_speech_language,
            chat::phone_speech::phone_dictation,
            chat::phone_speech::set_phone_dictation,
            chat::photos::phone_photo,
            chat::photos::phone_photos,
            chat::sessions::prompt_markup,
            chat::sessions::document_html,
            desktop::commands::desktop_access,
            desktop::commands::desktop_allow_microphone,
            desktop::commands::desktop_allow_full_disk,
            desktop::commands::desktop_open_settings,
            desktop::commands::desktop_permissions,
            desktop::commands::desktop_relaunch,
            desktop::commands::desktop_chrome,
            desktop::commands::desktop_stop,
            desktop::commands::desktop_go_on,
            desktop::commands::desktop_go_on_said,
            desktop::commands::desktop_work,
            chat::browser::browser_field,
            chat::browser::browser_input,
            chat::browser::browser_page,
            chat::browser::browser_unwatch,
            chat::browser::browser_watch,
            chat::dictation::dictation_audio,
            chat::dictation::dictation_cancel,
            chat::dictation::dictation_start,
            chat::dictation::dictation_stop,
            chat::sessions::active_run,
            chat::sessions::active_runs,
            chat::sessions::cancel_run,
            chat::sessions::steer_run,
            chat::sessions::drop_steer,
            chat::sessions::steer_run_with,
            chat::sessions::drop_steer_with,
            chat::sessions::stop_agent,
            chat::sessions::delete_session,
            chat::sessions::delete_turns_from,
            chat::sessions::follow_run,
            chat::sessions::chat_sync_status,
            chat::sessions::list_sessions,
            chat::sessions::new_chat,
            chat::sessions::open_session,
            chat::sessions::session_tool_arguments,
            chat::sessions::tool_output,
            chat::sessions::pin_session,
            chat::sessions::reorder_pinned_sessions,
            chat::sessions::archive_session,
            chat::sessions::chat_pick,
            chat::sessions::set_chat_pick,
            chat::sessions::chat_draft,
            chat::sessions::set_chat_draft,
            chat::highlights::list_highlights,
            chat::highlights::add_highlight,
            chat::highlights::remove_highlight,
            chat::sessions::read_session,
            chat::sessions::unread_session,
            chat::sessions::rename_session,
            chat::sessions::rerun_prompt,
            chat::sessions::route_card,
            chat::sessions::saved_prompts,
            chat::sessions::search_sessions,
            chat::sessions::send_prompt,
            chat::sessions::edit_image,
            chat::sessions::session_image_edits,
            chat::sessions::cancel_image_edit,
            chat::sessions::find_site_icon,
            chat::sessions::shown_card,
            chat::sessions::session_agents,
            chat::sessions::watch_commands,
            chat::sessions::stop_watching_commands,
            chat::sessions::session_files,
            chat::sessions::session_memories,
            chat::sessions::session_sources,
            chat::sessions::context_usage,
            chat::sessions::stock_chart,
            chat::sessions::find_picture,
            chat::sessions::distance_to,
            chat::shares::answer_incoming_share,
            chat::shares::answer_share_request,
            chat::shares::cancel_share,
            chat::shares::list_incoming_shares,
            chat::shares::list_share_people,
            chat::shares::list_share_requests,
            chat::shares::list_shares,
            chat::shares::make_share,
            chat::shares::open_share,
            chat::shares::preview_share,
            chat::shares::remove_share_person,
            chat::shares::take_share_link,
            notices::replies::reply_ready,
            notices::work::answer_work,
            palette::center_find_text,
            palette::center_palette_index,
            palette::center_palette_refresh,
            platform::logfile::log_webview,
            platform::metrics::desktop_timings,
            platform::metrics::desktop_trace_enabled,
            platform::metrics::desktop_ui_metrics,
            report::commands::report_collect,
            report::commands::report_issue,
            report::commands::report_issue_text,
            report::commands::report_send,
            settings::apps::add_local_mcp_server,
            settings::apps::add_mcp_server_with,
            settings::apps::app_permissions,
            settings::apps::app_tools,
            settings::apps::cancel_app_sign_in,
            settings::apps::connect_app,
            settings::apps::connect_mcp_server,
            settings::apps::disconnect_app,
            settings::apps::get_composio_integration,
            settings::apps::get_rayfish,
            settings::apps::create_rayfish_network,
            settings::apps::join_rayfish_network,
            settings::apps::invite_to_rayfish_network,
            settings::apps::leave_rayfish_network,
            settings::apps::use_rayfish_for_mcp,
            settings::apps::get_tailscale,
            settings::apps::sign_in_tailscale,
            settings::apps::sign_out_tailscale,
            settings::apps::use_tailscale_for_mcp,
            settings::apps::get_onepassword,
            settings::apps::set_onepassword,
            settings::apps::refresh_onepassword,
            settings::apps::get_kitesurf,
            settings::apps::set_kitesurf,
            settings::apps::list_app_accounts,
            settings::apps::list_apps,
            settings::apps::list_mcp_servers,
            settings::apps::list_mcp_tools,
            settings::apps::refresh_app_tools,
            settings::apps::remove_app_account,
            settings::apps::remove_mcp_server,
            settings::apps::rename_mcp_server,
            settings::apps::search_apps,
            settings::apps::set_app_permissions,
            settings::apps::set_composio_integration,
            settings::apps::set_mcp_auth,
            settings::apps::set_mcp_computer,
            settings::apps::set_mcp_proxy,
            settings::apps::set_mcp_tool,
            settings::apps::start_telegram_auth,
            settings::apps::submit_telegram_code,
            settings::apps::submit_telegram_password,
            settings::bots::list_bots,
            settings::bots::create_bot,
            settings::bots::update_bot,
            settings::bots::delete_bot,
            settings::dashboard_pages::open_dashboard_page,
            settings::dashboard_pages::open_file_page,
            settings::dashboard_pages::query_dashboard_data,
            settings::dashboards::list_dashboards,
            settings::dashboards::get_dashboard,
            settings::dashboards::delete_dashboard,
            settings::dashboards::query_dashboard_tool,
            settings::grants::list_grants,
            settings::grants::revoke_grant,
            settings::memories::clear_memories,
            settings::memories::delete_memory,
            settings::memories::list_memories,
            settings::memories::preview_memories,
            settings::memories::recall_sensitivity,
            settings::memories::set_recall_sensitivity,
            settings::memories::suggest_prompts,
            settings::memories::list_memory_graph,
            settings::memories::list_memory_audit,
            settings::memories::cached_memory_improvements,
            settings::memories::list_memory_improvements,
            settings::memories::start_memory_improvement,
            settings::memories::pause_memory_improvement,
            settings::memories::undo_memory_improvement,
            settings::memories::update_memory_relation,
            settings::memories::merge_memory_entities,
            settings::memories::list_memory_reads,
            settings::memories::list_memory_scopes,
            settings::memories::list_memory_history,
            settings::memories::update_memory,
            settings::memories::get_memory_backend,
            settings::memories::set_memory_backend,
            settings::memories::export_memories,
            settings::memories::save_memory_export,
            settings::memories::import_memories,
            settings::memories::copy_memories_from_backend,
            settings::profile::get_user_profile,
            settings::profile::set_user_timezone,
            settings::profile::location_sharing,
            settings::profile::set_location_sharing,
            settings::profile::upsert_profile_entry,
            settings::profile::delete_profile_entry,
            settings::profile::upsert_person_profile,
            settings::profile::delete_person_profile,
            settings::profile::curate_user_profile,
            settings::routines::create_cron,
            settings::routines::delete_cron,
            settings::routines::list_crons,
            settings::routines::open_cron_chat,
            settings::routines::run_cron,
            settings::routines::suggest_cron_name,
            settings::routines::toggle_cron,
            settings::routines::update_cron,
            settings::skills::delete_skill,
            settings::skills::list_skills,
            settings::skills::undo_skill,
            settings::skills::update_skill,
            settings::models::owner_models,
            settings::models::credits,
            settings::models::usage_details,
            settings::usage::agent_metrics,
            settings::usage::usage_breakdown,
            settings::usage::agent_log,
            settings::models::owner_model_choices,
            settings::models::test_owner_model,
            settings::models::set_owner_model,
            settings::models::set_job_thinking,
            settings::instructions::custom_instructions,
            settings::instructions::set_custom_instructions,
            settings::languages::speaking_languages,
            settings::languages::set_speaking_languages,
            settings::models::compaction_settings,
            settings::models::set_compaction_settings,
            settings::models::provider_routing,
            settings::models::set_provider_routing,
            settings::models::model_privacy,
            settings::models::set_model_privacy,
            settings::models::model_endpoints,
            settings::models::routed_models,
            settings::models::embedding_settings,
            settings::models::set_embedding_model,
            settings::models::retry_embedding_move,
            settings::models::provider_auth,
            settings::models::connect_provider_auth,
            settings::models::disconnect_provider_auth,
            settings::models::set_openrouter_chat,
            settings::models::set_direct_chat,
            settings::models::set_provider_media,
            settings::models::server_keys,
            settings::models::set_server_key,
            settings::models::firecrawl_integration,
            settings::models::set_firecrawl_integration,
            settings::models::maker_icon,
            settings::models::voice_models,
            settings::models::set_voice_model,
            settings::models::voice_sample,
            settings::secrets::list_secrets,
            settings::secrets::add_secret,
            settings::secrets::update_secret,
            settings::secrets::delete_secret,
            settings::secrets::forget_secret_allow,
            settings::listeners::list_listeners,
            settings::listeners::watch_listener,
            settings::listeners::stop_watching_listener,
            settings::people::list_people,
            settings::people::invite_person,
            settings::people::cancel_person_invite,
            settings::people::remove_person,
            settings::people::delete_person_data,
            settings::people::share_use,
            settings::webhooks::list_webhooks,
            settings::webhooks::create_webhook,
            settings::webhooks::update_webhook,
            settings::webhooks::delete_webhook,
            settings::webhooks::list_webhook_calls,
            settings::webhooks::set_public_url,
            settings::webhooks::get_cloudflare,
            settings::webhooks::connect_cloudflare,
            settings::webhooks::publish_on_cloudflare,
            settings::webhooks::stop_cloudflare,
            settings::webhooks::restart_cloudflare,
            settings::webhooks::sign_out_cloudflare,
            settings::webhooks::set_cloudflare_assistant,
            settings::webhooks::remove_cloudflare,
        ]))
        .build(context)
        .expect("the app failed to start")
        .run(|app, event| {
            match event {
                // Closing the last window leaves Thingy in the menu bar; only
                // Quit (an exit with a code) ends it. Mobile has no menu bar
                // and must let Android/iOS tear down and recreate the Activity.
                #[cfg(not(any(target_os = "android", target_os = "ios")))]
                RunEvent::ExitRequested {
                    code: None, api, ..
                } => {
                    if !platform::update::relaunching(app) {
                        api.prevent_exit();
                    }
                }
                // Quitting: the windows go at once, whatever stopping takes.
                RunEvent::ExitRequested { code: Some(_), .. } => hide_windows(app),
                RunEvent::Exit => quit(app),
                // Opening Thingy again while it runs shows the window.
                #[cfg(target_os = "macos")]
                RunEvent::Reopen { .. } => {
                    if let Err(e) = center::open(app) {
                        log::warn!("opening the window: {e}");
                    }
                }
                _ => {}
            }
        });
}

/// Counts each command a window runs, by name, for the desktop's metrics.
fn counted(
    handler: impl Fn(tauri::ipc::Invoke) -> bool + Send + Sync + 'static,
) -> impl Fn(tauri::ipc::Invoke) -> bool + Send + Sync + 'static {
    move |invoke| {
        let name = invoke.message.command().to_owned();
        let handled = handler(invoke);

        if handled {
            metrics::counter!("thingy_command_total", "name" => name).increment(1);
        }

        handled
    }
}

fn hide_windows(app: &AppHandle) {
    // Where the main window is, for the next launch, before it hides.
    center::window::save_main_frame(app);

    #[cfg(not(any(target_os = "android", target_os = "ios")))]
    for (label, window) in app.webview_windows() {
        if let Err(e) = window.hide() {
            log::debug!("hiding {label} to quit: {e}");
        }
    }
}

/// Everything quitting does.
fn quit(app: &AppHandle) {
    if let Some(sampling) = app.try_state::<platform::energy::Sampling>() {
        sampling.stop();
    }

    if let Some(link) = app.try_state::<desktop::DesktopLink>() {
        link.stop();
    }

    if let Some(local_mcp) = app.try_state::<thingy_desktop_core::desktop::LocalMcp>() {
        let local_mcp = local_mcp.inner().clone();
        tauri::async_runtime::block_on(local_mcp.stop_all());
    }

    hide_windows(app);
    // However Thingy quits, a downloaded update is installed for next time.
    // With none this returns at once.
    platform::update::install(app);
    // The lists the palette searches are kept for the next start.
    app.state::<Arc<center::view_cache::ViewCache>>().flush();

    if let Some(thingy) = app.try_state::<Arc<Thingy>>() {
        thingy.flush();
    }
}

fn setup(app: &mut App) -> anyhow::Result<()> {
    #[cfg(target_os = "macos")]
    app.set_activation_policy(ActivationPolicy::Accessory);
    #[cfg(target_os = "windows")]
    {
        use tauri_plugin_global_shortcut::{GlobalShortcutExt, ShortcutState};
        app.handle().plugin(
            tauri_plugin_global_shortcut::Builder::new()
                .with_handler(|app, _, event| {
                    if event.state == ShortcutState::Pressed {
                        bar::toggle(app);
                    }
                })
                .build(),
        )?;

        if let Err(e) = app.global_shortcut().register("Ctrl+Alt+Space") {
            log::warn!("could not register Ctrl+Alt+Space: {e}");
        }
    }
    let handle = app.handle().clone();
    // Before anything shows a notice, and early enough for the click that
    // launched the app.
    notices::notify::listen(&handle);
    let dir = thingy::identity::data_dir(&handle)?;
    #[cfg(any(target_os = "android", target_os = "ios"))]
    migrate_legacy_mobile(&dir);
    let identity = thingy::identity::load_or_create(&dir.join("identity.key"))?;
    let file = StateFile::new(dir.join("state.json"));
    let chats = Chats::load(dir.join("sync"));
    let views = Arc::new(center::view_cache::ViewCache::load(
        dir.join("views.json"),
        env!("CARGO_PKG_VERSION"),
    ));

    if !thingy::SERVER_ENABLED {
        chats.clear();
    }

    // Subscribed before anything can send, so the windows miss nothing.
    let events = Events::new();
    tauri::async_runtime::spawn(events::bridge(handle.clone(), events.subscribe()));
    app.manage(events.clone());
    let palette = Arc::new(palette::PaletteCache::load(
        views.clone(),
        events.clone(),
        thingy::SERVER_ENABLED,
    )?);
    app.manage(palette.clone());
    app.manage(views);

    match platform::metrics::Metrics::start(&dir.join("metrics")) {
        Ok(metrics) => {
            app.manage(metrics);

            if let Some(sampling) = platform::energy::start(handle.clone()) {
                app.manage(sampling);
            }
        }
        Err(e) => log::warn!("metrics unavailable: {e:#}"),
    }

    let (thingy, notices) = Thingy::start(Setup {
        identity,
        server: thingy::SERVER_ENABLED,
        file,
        chats,
        events: events.clone(),
        local: thingy::LOCAL_DEFAULT,
        version: env!("CARGO_PKG_VERSION"),
    });
    app.manage(thingy.clone());
    app.manage(thingy::connection::Connection::default());
    app.manage(thingy::location::Sharing::default());
    bar::zoom::apply_saved(&handle, &thingy);
    app.manage(tray::Recent::default());
    let local_mcp = thingy_desktop_core::desktop::LocalMcp::load(dir.join("local_mcp.json"));
    app.manage(local_mcp.clone());
    let sign_in = thingy_desktop_core::settings::apps::SignIn::with_local_mcp(
        thingy.clone(),
        events.clone(),
        local_mcp.clone(),
    );
    app.manage(sign_in.clone());
    app.manage(platform::update::Updates::default());
    app.manage(center::Shown::default());
    app.manage(center::window::OnScreen::default());
    app.manage(center::window::FrameSave::default());
    app.manage(center::window::Widened::default());
    app.manage(center::Pending::default());
    app.manage(notices::replies::Told::default());
    app.manage(center::CurrentTargets::default());
    app.manage(chat::shares::OpenedLinks::default());
    let voice = Voice::new(
        events.clone(),
        Arc::new(voice::AppShell(handle.clone())),
        thingy.clone(),
        tauri::async_runtime::handle().inner().clone(),
    );
    app.manage(voice.clone());
    app.manage(thingy_desktop_core::meeting::Meetings::new(
        events.clone(),
        thingy.clone(),
        Arc::new(meeting::AppShell(handle.clone())),
        tauri::async_runtime::handle().inner().clone(),
        dir.join("meeting"),
    ));
    let screen = Arc::new(desktop::ScreenOverlay::new(handle.clone()));
    app.manage(screen.clone());
    let desk = desktop::Desktop::with_local_mcp(screen, sign_in.connector(), local_mcp);
    app.manage(desk.clone());
    #[cfg(target_os = "macos")]
    {
        app.manage(Arc::new(meeting::MeetingDrag::default()));
        desktop::make_windows(app)?;
        voice::avatar::watch_screens(app.handle());
    }
    #[cfg(not(any(target_os = "android", target_os = "ios")))]
    {
        let link = desktop::DesktopLink::new(thingy.clone(), desk);
        let initial_access = if cfg!(target_os = "macos") {
            thingy.mac_access()
        } else {
            thingy_proto::desktop::Access {
                commands: false,
                screen: false,
            }
        };
        link.set_access(initial_access);
        app.manage(link);
    }
    #[cfg(any(target_os = "android", target_os = "ios"))]
    drop(desk);

    tauri::async_runtime::spawn(notices::serve(
        handle.clone(),
        thingy.clone(),
        voice.clone(),
        notices,
    ));
    tauri::async_runtime::spawn(thingy::connection::watch(handle.clone(), thingy.clone()));
    tauri::async_runtime::spawn(thingy::location::follow(handle.clone(), thingy.clone()));
    tauri::async_runtime::spawn(thingy_desktop_core::thingy::follow(thingy.clone()));
    tauri::async_runtime::spawn(thingy_desktop_core::palette::follow(
        palette,
        thingy.clone(),
    ));
    tauri::async_runtime::spawn(platform::update::follow(handle.clone()));
    app.manage(voice::avatar::Avatar::default());
    voice::avatar::start(&handle);
    voice::hotkey::start(move |input| voice.on_input(input));

    // Sign-ins come back as thingy:// links, while running or as the reason
    // macOS started Thingy.
    let links = handle.clone();
    app.deep_link().on_open_url(move |event| {
        for url in event.urls() {
            settings::apps::open_link(&links, url.as_str());
        }
    });

    center::app_menu::install(app)?;
    tray::install(app, &thingy)?;

    #[cfg(not(any(target_os = "android", target_os = "ios")))]
    {
        let as_login_item = std::env::args().any(|arg| arg == LOGIN_ARG);

        if !as_login_item {
            // Opened by the user, not as a login item: restore the saved windows.
            if let Err(e) = center::restore_workspace(&handle) {
                log::warn!("opening the windows at launch: {e}");
            }
        }

        // The bar is made after the main window, so its hidden page does not load
        // ahead of the chat, and zooms as it loads.
        let bar = app
            .config()
            .app
            .windows
            .iter()
            .find(|window| window.label == bar::LABEL)
            .ok_or_else(|| anyhow::anyhow!("bar window config missing"))?;
        navigation::guard(tauri::WebviewWindowBuilder::from_config(app, bar)?).build()?;
    }

    // A sign-in link that started Thingy may show the bar, so it waits for it.
    if let Ok(Some(urls)) = app.deep_link().get_current() {
        for url in urls {
            settings::apps::open_link(&handle, url.as_str());
        }
    }

    #[cfg(not(any(target_os = "android", target_os = "ios")))]
    refresh_login_item(&handle);
    Ok(())
}

/// Migrates a legacy mobile pairing (`identity` + `assistant`) into
/// `identity.key` + `state.json` so paired devices stay connected.
#[cfg(any(target_os = "android", target_os = "ios"))]
fn migrate_legacy_mobile(dir: &std::path::Path) {
    let key_dst = dir.join("identity.key");
    let key_src = dir.join("identity");
    if !key_dst.exists() && key_src.exists() {
        if let Err(e) = std::fs::copy(&key_src, &key_dst) {
            log::warn!("migrating legacy mobile identity: {e}");
        }
    }

    let state_dst = dir.join("state.json");
    let assistant_src = dir.join("assistant");
    if !state_dst.exists() && assistant_src.exists() {
        if let Ok(raw) = std::fs::read_to_string(&assistant_src) {
            let trimmed = raw.trim();
            if !trimmed.is_empty() {
                let addr_str = if trimmed.starts_with("iroh:")
                    || trimmed.starts_with("http://")
                    || trimmed.starts_with("https://")
                {
                    trimmed.to_owned()
                } else {
                    format!("iroh:{trimmed}")
                };
                if let Ok(address) = addr_str.parse() {
                    let mut saved = thingy::state::Saved::default();
                    saved.link = thingy::state::LinkState::Linked;
                    saved.assistant = Some(address);
                    StateFile::new(state_dst).save(&saved);
                }
            }
        }
    }
}

/// Login items made before they carried `LOGIN_ARG` open the window at
/// login; enabling again rewrites them with it.
#[cfg(not(any(target_os = "android", target_os = "ios")))]
fn refresh_login_item(app: &AppHandle) {
    let manager = app.autolaunch();

    match manager.is_enabled() {
        Ok(true) => {
            if let Err(e) = manager.enable() {
                log::warn!("refreshing the login item: {e}");
            }
        }
        Ok(false) => {}
        Err(e) => log::warn!("reading the login item: {e}"),
    }
}
