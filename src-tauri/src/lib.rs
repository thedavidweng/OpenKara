#![allow(clippy::too_many_arguments, clippy::type_complexity)]

pub mod airplay_stream;
mod app_menu;
mod app_runtime;
pub mod audio;
#[cfg(feature = "automation-smoke")]
pub mod automation_driver;
#[cfg(feature = "automation-smoke")]
pub mod automation_faults;
#[cfg(feature = "automation-smoke")]
pub mod automation_report;
#[cfg(feature = "automation-smoke")]
pub mod automation_smoke;
pub mod cache;
pub mod catalog;
pub mod cdg;
pub mod commands;
pub mod config;
pub mod hash;
pub mod library;
pub mod library_root;
pub mod logging;
pub mod lyrics;
pub mod media_g;
pub mod metadata;
pub mod perf;
mod platform_capabilities;
pub mod release_evidence;
pub mod remote;
#[cfg(feature = "automation-smoke")]
pub mod runtime_bootstrap_regression;
pub mod separator;
pub mod services;
pub mod smoke;
#[cfg(feature = "streaming-sources")]
pub mod source_host;
#[cfg(feature = "streaming-sources")]
pub mod source_registry_link;
pub mod state;
pub mod system_credentials;
mod window_shell;

pub use state::AppState;

#[cfg(all(target_os = "ios", feature = "streaming-sources"))]
compile_error!("iOS builds ship without Streaming Sources: build with --no-default-features");

use std::path::{Path, PathBuf};

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct StartupModelBootstrapPlan {
    pub model_path: PathBuf,
    pub managed_model_path: PathBuf,
    pub status: commands::bootstrap::ModelBootstrapStatusSnapshot,
    pub should_spawn_bootstrap_worker: bool,
}

pub fn derive_startup_model_bootstrap(
    app_data_dir: &Path,
    development_model_path: &Path,
    active_variant: config::ModelVariant,
    expected_sha256: &str,
) -> anyhow::Result<StartupModelBootstrapPlan> {
    let descriptor = separator::bootstrap::descriptor_for(active_variant);
    let managed_model_path = separator::bootstrap::managed_model_path_for(app_data_dir, descriptor);
    let resolution = separator::bootstrap::resolve_model_installation(
        &managed_model_path,
        development_model_path,
        expected_sha256,
    )?;
    let (model_path, status, should_spawn_bootstrap_worker) = match resolution {
        separator::bootstrap::ModelInstallationResolution::Ready(resolved) => (
            resolved.path.clone(),
            commands::bootstrap::ready_status(resolved.path.display().to_string()),
            false,
        ),
        separator::bootstrap::ModelInstallationResolution::LegacyManaged(path) => (
            path.clone(),
            commands::bootstrap::outdated_status(path.display().to_string()),
            false,
        ),
        separator::bootstrap::ModelInstallationResolution::Absent => (
            managed_model_path.clone(),
            commands::bootstrap::pending_status(managed_model_path.display().to_string()),
            true,
        ),
    };

    Ok(StartupModelBootstrapPlan {
        model_path,
        managed_model_path,
        status,
        should_spawn_bootstrap_worker,
    })
}

#[cfg_attr(mobile, tauri::mobile_entry_point)]
pub fn run() {
    let builder = tauri::Builder::default()
        // First plugin: short-circuit a second launch before any state init
        // (single SQLite writer + remote outbox assume one process).
        .plugin(tauri_plugin_single_instance::init(|app, _argv, _cwd| {
            use tauri::Manager;
            if let Some(window) = app.get_webview_window("main") {
                let _ = window.show();
                let _ = window.set_focus();
            }
        }));
    #[cfg(feature = "streaming-sources")]
    let builder = builder
        .manage(std::sync::Arc::new(catalog::TrackMetadataCache::default()))
        .manage(std::sync::Arc::new(
            catalog::artwork::ArtworkRegistry::default(),
        ))
        .register_asynchronous_uri_scheme_protocol(
            catalog::artwork::SCHEME,
            |context, request, responder| {
                catalog::artwork::serve(context.app_handle(), request, responder)
            },
        )
        .manage(commands::catalog::SourceAuthentication::default())
        .plugin(tauri_plugin_deep_link::init());
    let builder = builder
        .plugin(tauri_plugin_opener::init())
        .plugin(tauri_plugin_dialog::init())
        .plugin(tauri_plugin_notification::init())
        .setup(|app| app_runtime::setup_app(app))
        .invoke_handler(tauri::generate_handler![
            commands::bootstrap::get_model_bootstrap_status,
            commands::diagnostics::get_debug_info,
            commands::import::import_songs,
            commands::import::get_import_candidate_details,
            commands::import::expand_import_paths,
            commands::import::pick_import_paths,
            commands::import::get_library,
            commands::import::search_library,
            commands::import::get_cover_art,
            commands::import::delete_songs,
            commands::import::extract_embedded_cover_art,
            commands::import::update_song_metadata,
            commands::import::set_songs_instrumental,
            commands::import::set_songs_language,
            commands::import::get_song_properties,
            commands::integrity::check_library_integrity,
            commands::integrity::remove_missing_library_entries,
            commands::library_setup::create_library,
            commands::library_setup::open_library,
            commands::library_setup::switch_library,
            commands::library_setup::get_library_path,
            commands::library_setup::get_library_registry,
            commands::library_setup::get_active_library,
            commands::library_setup::remove_library,
            commands::library_setup::rename_library,
            commands::library_setup::delete_library,
            commands::remote_library::begin_remote_auth,
            commands::remote_library::poll_remote_auth,
            commands::remote_library::cancel_remote_auth,
            commands::remote_library::open_external_url,
            commands::remote_library::list_remote_library_roots,
            commands::remote_library::create_remote_library,
            commands::remote_library::resolve_remote_library_candidate,
            commands::remote_library::register_remote_library,
            commands::remote_library::reauthorize_remote_repository,
            commands::remote_library::relocate_remote_repository,
            commands::remote_library::mirror_local_library_to_remote,
            commands::remote_library::refresh_remote_repository,
            commands::remote_library::resolve_remote_conflict,
            commands::remote_library::publish_song_to_remote,
            commands::remote_library::publish_songs_to_remote,
            commands::remote_library::get_all_upload_statuses,
            commands::remote_library::get_remote_cache_usage,
            commands::remote_library::clear_remote_cache,
            commands::remote_library::get_remote_diagnostics,
            commands::lyrics::fetch_lyrics,
            commands::lyrics::set_lyrics_offset,
            commands::lyrics::save_manual_lyrics,
            commands::lyrics::import_lyrics_files,
            commands::lyrics::extract_embedded_lyrics,
            commands::lyrics::fetch_lyrics_online,
            commands::maintenance::delete_all_stems,
            commands::maintenance::estimate_stems_size,
            commands::maintenance::delete_all_cached_lyrics,
            commands::maintenance::downgrade_all_to_two_stem,
            commands::maintenance::estimate_downgrade_savings,
            commands::playback::play,
            commands::playback::resume,
            commands::playback::pause,
            commands::playback::seek,
            commands::playback::set_volume,
            commands::playback::set_pitch_semitones,
            commands::playback::set_tempo_rate,
            commands::playback::set_stem_volume,
            commands::playback::set_preview_stem_state,
            commands::playback::load_stems,
            commands::playback::get_playback_state,
            commands::playback::get_audio_peaks,
            commands::playback::get_waveform,
            commands::playback::set_preload_candidate,
            commands::youtube_watch::control_youtube_watch,
            commands::cdg::get_cdg_frame,
            commands::cdg::get_cdg_status,
            commands::airplay::sync_airplay_route_picker,
            commands::airplay::sync_airplay_audience_state,
            commands::airplay::step_airplay_plain_text_page,
            commands::batch_separation::batch_separate,
            commands::batch_separation::cancel_batch_separation,
            commands::separation::separate,
            commands::separation::cancel_separation,
            commands::separation::get_separation_status,
            commands::separation::get_all_separation_statuses,
            commands::separation::upgrade_to_four_stem,
            commands::separation::re_separate,
            commands::separation::downgrade_single_to_two_stem,
            commands::playlist::list_playlists,
            commands::playlist::create_playlist,
            commands::playlist::rename_playlist,
            commands::playlist::delete_playlist,
            commands::playlist::add_songs_to_playlist,
            commands::playlist::remove_songs_from_playlist,
            commands::playlist::get_playlist_songs,
            commands::playlist::set_rotation_state,
            commands::playlist::get_rotation_state,
            commands::playlist::advance_rotation,
            commands::playlist::set_queue_entry_singer,
            commands::settings::get_settings,
            commands::settings::set_stem_mode,
            commands::settings::set_model_variant,
            commands::settings::set_language,
            commands::settings::list_online_sources,
            commands::settings::set_online_source_enabled,
            commands::settings::streaming_sources_supported,
            #[cfg(feature = "streaming-sources")]
            commands::catalog::get_streaming_session,
            #[cfg(feature = "streaming-sources")]
            commands::catalog::open_streaming_sign_in,
            #[cfg(feature = "streaming-sources")]
            commands::catalog::sign_out_streaming_source,
            #[cfg(feature = "streaming-sources")]
            commands::catalog::poll_streaming_sign_in,
            #[cfg(feature = "streaming-sources")]
            commands::catalog::cancel_streaming_sign_in,
            #[cfg(feature = "streaming-sources")]
            commands::source_host::list_streaming_sources,
            #[cfg(feature = "streaming-sources")]
            commands::source_host::refresh_streaming_sources,
            #[cfg(feature = "streaming-sources")]
            commands::source_host::install_streaming_source,
            #[cfg(feature = "streaming-sources")]
            commands::source_host::add_source_registry,
            #[cfg(feature = "streaming-sources")]
            commands::source_host::remove_source_registry,
            #[cfg(feature = "streaming-sources")]
            commands::source_host::list_source_registries,
            #[cfg(feature = "streaming-sources")]
            commands::source_host::take_source_registry_links,
            #[cfg(feature = "streaming-sources")]
            commands::source_host::list_source_market,
            #[cfg(feature = "streaming-sources")]
            commands::source_host::install_market_package,
            #[cfg(feature = "streaming-sources")]
            commands::source_host::get_source_replacement_notice,
            #[cfg(feature = "streaming-sources")]
            commands::source_host::dismiss_source_replacement_notice,
            #[cfg(feature = "streaming-sources")]
            commands::source_host::cancel_streaming_source_install,
            #[cfg(feature = "streaming-sources")]
            commands::source_host::set_streaming_source_enabled,
            #[cfg(feature = "streaming-sources")]
            commands::source_host::uninstall_streaming_source,
            #[cfg(feature = "streaming-sources")]
            commands::source_host::pin_streaming_source,
            #[cfg(feature = "streaming-sources")]
            commands::catalog::list_streaming_liked_tracks,
            #[cfg(feature = "streaming-sources")]
            commands::catalog::list_streaming_playlists,
            #[cfg(feature = "streaming-sources")]
            commands::catalog::get_streaming_playlist,
            #[cfg(feature = "streaming-sources")]
            commands::catalog::get_streaming_tracks,
            #[cfg(feature = "streaming-sources")]
            commands::catalog::search_streaming_source,
            #[cfg(feature = "streaming-sources")]
            commands::catalog::find_playable_matches,
            #[cfg(feature = "streaming-sources")]
            commands::catalog::remember_playable_match,
            #[cfg(feature = "streaming-sources")]
            commands::catalog::streaming_playlist_library_id,
            #[cfg(feature = "streaming-sources")]
            commands::catalog::start_streaming_import,
            #[cfg(feature = "streaming-sources")]
            commands::catalog::continue_streaming_import,
            #[cfg(feature = "streaming-sources")]
            commands::catalog::cancel_streaming_import,
            #[cfg(feature = "streaming-sources")]
            commands::catalog::get_streaming_import_status,
            commands::video_source::resolve_video_source_url,
            commands::reveal::get_reveal_targets,
            commands::reveal::reveal_in_folder,
            commands::settings::set_hide_batch_separate,
            commands::settings::set_cover_art_backdrop,
            commands::settings::set_lyrics_blur_inactive,
            commands::settings::set_hide_upgrade_all,
            commands::settings::set_lyrics_font_step,
            commands::settings::set_execution_provider,
            commands::settings::set_eq_enabled,
            commands::settings::set_eq_gains,
            commands::settings::set_crossfade_enabled,
            commands::settings::set_crossfade_duration_ms,
            commands::settings::set_library_sort_mode,
            commands::settings::set_theme_preference,
            commands::settings::set_update_policy,
            commands::settings::restart_app,
            crate::app_menu::set_native_app_menu_labels,
            crate::window_shell::get_window_shell_state,
            crate::window_shell::set_native_sidebar_visibility,
            crate::window_shell::window_ready,
            commands::bootstrap::download_model,
            commands::bootstrap::delete_model,
            commands::bootstrap::get_model_status,
            commands::bootstrap::check_model_updates,
            commands::runtime_bootstrap::get_runtime_bootstrap_status,
            commands::runtime_bootstrap::download_runtime,
            commands::runtime_bootstrap::check_runtime_updates,
            commands::runtime_bootstrap::delete_runtime,
            commands::self_update::self_update_supported
        ]);

    // Desktop-only: updater has no mobile implementation.
    #[cfg(desktop)]
    let builder = builder
        .plugin(tauri_plugin_updater::Builder::new().build())
        .plugin(tauri_plugin_process::init())
        // SIZE|POSITION|MAXIMIZED only — VISIBLE races the hidden-start reveal,
        // FULLSCREEN fights window_shell.m zoom retarget, DECORATIONS fights the
        // native titlebar config. Deny fullscreen-player: geometry is monitor-derived.
        .plugin(
            tauri_plugin_window_state::Builder::new()
                .with_state_flags(
                    tauri_plugin_window_state::StateFlags::SIZE
                        | tauri_plugin_window_state::StateFlags::POSITION
                        | tauri_plugin_window_state::StateFlags::MAXIMIZED,
                )
                .with_denylist(&["fullscreen-player"])
                .build(),
        );

    #[cfg(target_os = "macos")]
    let builder = builder
        .menu(app_menu::build_app_menu)
        .on_menu_event(app_menu::handle_menu_event);

    builder
        .build(tauri::generate_context!())
        .expect("error while building tauri application")
        .run(|app_handle, event| {
            if matches!(event, tauri::RunEvent::Exit) {
                remote::startup::shutdown_durable_operation_executor(app_handle);
            }
        });
}
