#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod action_shortcuts;
mod app_update;
mod application;
mod application_runtime;
mod arc_input;
mod autostart;
mod backend;
mod clipboard_drag;
mod clipboard_sync;
mod commands;
mod continuous_paste_trigger;
mod desktop_notification;
mod domain;
mod gaze;
mod gesture_debug;
mod hang_watchdog;
mod infrastructure;
mod ipc;
#[cfg(test)]
mod ipc_contract;
mod legacy_collection_cleanup;
mod localization;

mod mcp;
mod native_ui;
mod notification;
mod observability;
mod pairing_prompt;
mod presence_access;
mod privacy;
mod remote_files;
mod retry;
mod screenshot;
mod settings;
mod sound;
mod startup;
mod system_folders;
mod system_share;
mod windowing;

use std::sync::{
    atomic::{AtomicBool, Ordering},
    Arc,
};

use tauri::{Emitter, Manager};
use tauri_plugin_global_shortcut::{GlobalShortcutExt, ShortcutState};
const PRIVACY_UNLOCK_SHORTCUT: &str = "CmdOrCtrl+Shift+U";
const INPUT_EMERGENCY_SHORTCUT: &str = "CmdOrCtrl+Alt+Shift+Escape";
const INPUT_RECENTER_SHORTCUT: &str = "CmdOrCtrl+Alt+Shift+M";
static APP_EVENT_LOOP_READY: AtomicBool = AtomicBool::new(false);

fn main() {
    if std::env::args_os().nth(1).as_deref() == Some(std::ffi::OsStr::new(native_ui::UI_ARGUMENT)) {
        arcrelay_rune_ui::run();
        return;
    }
    if mcp::stdio::requested(std::env::args_os()) {
        if let Err(error) = mcp::stdio::run() {
            eprintln!("ArcRelay MCP: {error}");
            std::process::exit(1);
        }
        return;
    }
    let _observability = observability::init();
    let runtime = application_runtime::build().expect("failed to create application runtime");
    tauri::async_runtime::set(runtime.handle().clone());
    application_runtime::configure_image_workers().expect("failed to configure image workers");

    let builder = tauri::Builder::default()
        // Keep this plugin first: share activations must be forwarded before
        // any second process can initialize durable application services.
        .manage(startup::PendingActivations::default())
        .plugin(tauri_plugin_single_instance::init(|app, args, _cwd| {
            if let Some(args) = app.state::<startup::PendingActivations>().push(args) {
                let service = app.state::<Arc<system_share::SystemShareService>>();
                if let Err(error) =
                    service.handle_activation_args(args.into_iter().map(std::ffi::OsString::from))
                {
                    tracing::warn!(%error, "Could not import forwarded system share request");
                    return;
                }
                system_share::announce_pending(app, service.inner());
                // A second launch is an explicit request to reopen the app,
                // even when the first instance started silently in the tray.
                windowing::request_main_window(app.clone());
            }
        }))
        .plugin(tauri_plugin_global_shortcut::Builder::new().build())
        .plugin({
            let builder = tauri_plugin_autostart::Builder::new().app_name("ArcRelay");
            #[cfg(target_os = "macos")]
            let builder =
                builder.macos_launcher(tauri_plugin_autostart::MacosLauncher::AppleScript);
            builder.build()
        })
        .plugin(tauri_plugin_notification::init())
        .plugin(tauri_plugin_dialog::init())
        .plugin(tauri_plugin_updater::Builder::new().build())
        .manage(commands::ClipboardEditorSessions::default())
        .manage(app_update::AppUpdateState::default())
        .manage(Arc::new(clipboard_drag::ClipboardDragService::default()))
        .manage(Arc::new(gesture_debug::GestureDebugState::default()));

    let app = builder
        .setup(move |app| {
            let system_share = system_share::SystemShareService::for_user().unwrap_or_else(|error| {
                tracing::error!(%error, "Failed to prepare ArcRelay system share inbox");
                std::process::exit(1);
            });
            let prepared = tauri::async_runtime::block_on(backend::PreparedBackend::initialize()).unwrap_or_else(|error| {
                tracing::error!(%error, "Failed to prepare ArcRelay backend");
                std::process::exit(1);
            });
            let desktop_state = prepared.state.clone();
            let input_paths = arc_input::ProductPaths::default_for_user().unwrap_or_else(|error| {
                tracing::error!(%error, "cannot locate Arc Input data directory");
                std::process::exit(1);
            });
            let input_identity = Arc::new(
                arc_input::ProductIdentity::from_device_id(desktop_state.local_device_id.clone())
                    .unwrap_or_else(|error| {
                        tracing::error!(%error, "cannot load Arc Input identity");
                        std::process::exit(1);
                    }),
            );
            let input_runtime = tauri::async_runtime::block_on(arc_input::ArcInputRuntime::load(
                input_paths,
                input_identity,
                desktop_state.network.clone(),
            ))
            .unwrap_or_else(|error| {
                tracing::error!(%error, "cannot start Arc Input runtime");
                std::process::exit(1);
            });
            let input_service_id = input_runtime.identity().service_instance_id.clone();
            let (input_sessions_tx, input_sessions_rx) = tokio::sync::oneshot::channel();
            let presence_access = desktop_state.presence_access.clone();
            app.manage(desktop_state);
            app.manage(system_share.clone());
            app.manage(input_runtime.clone());
            app.manage(gaze::GazeService::new(
                input_runtime.clone(),
                presence_access,
            ));
            let pending_activations = app.state::<startup::PendingActivations>().take();
            let reopen_requested = !pending_activations.is_empty();
            for args in pending_activations {
                if let Err(error) = system_share.handle_activation_args(args.into_iter().map(std::ffi::OsString::from)) {
                    tracing::warn!(%error, "Could not import queued system share request");
                }
            }

            commands::prepare_clipboard_preview_cache(app.handle()).map_err(std::io::Error::other)?;
            app.state::<Arc<clipboard_drag::ClipboardDragService>>().start_maintenance(app.handle());
            native_ui::start(app.handle())?;
            windowing::setup_tray(app)?;
            windowing::setup_main_window(app.handle())?;
            if reopen_requested {
                windowing::ensure_main_window(app.handle())?;
            }
            system_share.initialize().map_err(std::io::Error::other)?;
            if let Err(error) = system_share.handle_activation_args(std::env::args_os()) {
                tracing::warn!(%error, "Could not import the launch system share request");
            }
            system_share::announce_pending(app.handle(), &system_share);
            system_share::start_external_monitor(app.handle().clone(), system_share.clone());
            #[cfg(target_os = "linux")]
            if let Err(error) = system_share::install_linux_user_integrations() {
                tracing::warn!(%error, "Could not install Linux file-manager share integrations");
            }
            let clipboard_enabled = app
                .state::<backend::DesktopState>()
                .settings
                .snapshot()
                .clipboard_enabled;
            windowing::sync_clipboard_window(app.handle(), clipboard_enabled)?;
            tauri::async_runtime::block_on(presence_access::reconcile_clipboard_runtime(
                app.handle(),
                &app.state::<backend::DesktopState>(),
            ))
            .map_err(std::io::Error::other)?;
            observability::start_health_reporter();
            hang_watchdog::start(app.handle().clone());
            if let Err(error) = app.global_shortcut().on_shortcut(
                PRIVACY_UNLOCK_SHORTCUT,
                |app, _shortcut, event| {
                    if event.state != ShortcutState::Pressed {
                        return;
                    }
                    let privacy = app.state::<backend::DesktopState>().privacy.clone();
                    tauri::async_runtime::spawn_blocking(move || {
                        match privacy.disable_frontmost_app() {
                            Ok(Some(app_name)) => {
                                tracing::info!(%app_name, "Disabled privacy mask from global shortcut");
                            }
                            Ok(None) => {
                                tracing::debug!("Privacy unlock shortcut ignored: frontmost app is not protected");
                            }
                            Err(error) => {
                                tracing::warn!(%error, "Failed to disable privacy mask from shortcut");
                            }
                        }
                    });
                },
            ) {
                tracing::warn!(%error, "Failed to register privacy unlock shortcut");
            }
            let emergency_runtime = input_runtime.clone();
            if let Err(error) = app.global_shortcut().on_shortcut(
                INPUT_EMERGENCY_SHORTCUT,
                move |app, _shortcut, event| {
                    if event.state != ShortcutState::Pressed {
                        return;
                    }
                    let runtime = emergency_runtime.clone();
                    let gesture_debug = app.state::<Arc<gesture_debug::GestureDebugState>>().inner().clone();
                    tauri::async_runtime::spawn_blocking(move || {
                        gesture_debug.stop();
                        if let Err(error) = runtime.release_control() {
                            tracing::error!(%error, "Arc Input emergency release failed");
                        } else {
                            tracing::warn!("Arc Input emergency release activated");
                        }
                    });
                },
            ) {
                tracing::warn!(%error, "could not register Arc Input emergency shortcut");
            }
            let recenter_runtime = input_runtime.clone();
            if let Err(error) = app.global_shortcut().on_shortcut(
                INPUT_RECENTER_SHORTCUT,
                move |_app, _shortcut, event| {
                    if event.state != ShortcutState::Pressed {
                        return;
                    }
                    let runtime = recenter_runtime.clone();
                    tauri::async_runtime::spawn_blocking(move || {
                        if let Err(error) = runtime.recenter_local_pointer() {
                            tracing::error!(%error, "Arc Input pointer recenter failed");
                        }
                    });
                },
            ) {
                tracing::warn!(%error, "could not register Arc Input pointer recenter shortcut");
            }
            if let Err(error) = commands::apply_configured_shortcuts(app.handle()) {
                tracing::warn!(%error, "Failed to register configured shortcuts");
            }
            let shortcut_app = app.handle().clone();
            tauri::async_runtime::spawn(async move {
                crate::action_shortcuts::restore(shortcut_app).await;
            });
            let state = app.state::<backend::DesktopState>();
            let mut settings = state.settings.snapshot();
            match autostart::sync_on_startup(app.handle()) {
                Ok(launch_at_startup) if settings.launch_at_startup != launch_at_startup => {
                    settings.launch_at_startup = launch_at_startup;
                    let _ = state.settings.save(settings);
                }
                Ok(_) => {}
                Err(error) => {
                    tracing::warn!(%error, "failed to synchronize launch-at-login registration");
                }
            }
            tracing::info!(
                event = "input.runtime_ready",
                product_id = arcrelay_input::PRODUCT_ID,
                service_instance_id = %observability::pseudonym(input_service_id.as_str()),
                workspace_persisted = input_runtime.paths().workspace_store.exists(),
                "Arc Input feature ready"
            );
            let mut input_events = input_runtime.subscribe();
            let input_event_runtime = input_runtime.clone();
            let input_desktop_state = state.inner().clone();
            let input_app = app.handle().clone();
            tauri::async_runtime::spawn(async move {
                loop {
                    match input_events.recv().await {
                        Ok(arc_input::runtime::RuntimeEvent::SnapshotChanged) => {}
                        Ok(arc_input::runtime::RuntimeEvent::GazeCalibrationOverlay(event)) => {
                            if let Err(error) = gaze::apply_gaze_calibration_overlay_event(
                                &input_app,
                                &event,
                            ) {
                                tracing::warn!(%error, "failed to apply gaze calibration overlay event");
                            }
                            continue;
                        }
                        Err(tokio::sync::broadcast::error::RecvError::Lagged(skipped)) => {
                            tracing::debug!(skipped, "Arc Input UI event stream lagged");
                        }
                        Err(tokio::sync::broadcast::error::RecvError::Closed) => break,
                    }
                    let snapshot = input_event_runtime.snapshot();
                    let connected_devices = snapshot
                        .connected_peers
                        .iter()
                        .map(|device_id| {
                            let name = snapshot
                                .nearby_peers
                                .iter()
                                .find(|peer| &peer.service_instance_id == device_id)
                                .and_then(|peer| peer.display_name.clone())
                                .unwrap_or_else(|| device_id.clone());
                            backend::ConnectedDeviceView {
                                id: device_id.clone(),
                                name,
                                auto_connect: true,
                            }
                        })
                        .collect();
                    input_desktop_state.set_input_connected_devices(connected_devices, &input_app);
                    let _ = input_app.emit("arc-input-state", snapshot);
                }
            });
            let input_background = input_runtime.clone();
            tauri::async_runtime::spawn(async move {
                match input_sessions_rx.await {
                    Ok(incoming) => {
                        if let Err(error) = input_background
                            .run_with_reserved_incoming(incoming)
                            .await
                        {
                            tracing::error!(%error, "Arc Input background runtime stopped");
                        }
                    }
                    Err(_) => tracing::error!(
                        event = "input.connection.receiver_reservation_failed",
                        "Arc Input could not reserve its startup session receiver"
                    ),
                }
            });
            prepared.start(
                app.handle().clone(),
                input_sessions_tx,
                input_runtime.workspace_input_adapter(),
            );
            Ok(())
        })
        .build(tauri::generate_context!())
        .expect("failed to build ArcRelay");

    app.run(|app_handle, event| match event {
        tauri::RunEvent::Exit => {
            native_ui::shutdown(app_handle);
            clipboard_drag::shutdown(app_handle);
            #[cfg(target_os = "windows")]
            windowing::clipboard_windows::shutdown();
            app_handle
                .state::<Arc<gesture_debug::GestureDebugState>>()
                .stop();
            let gaze = app_handle.state::<Arc<gaze::GazeService>>();
            if let Err(error) = tauri::async_runtime::block_on(gaze.stop()) {
                tracing::warn!(%error, "failed to stop gaze tracking during exit");
            }
        }
        tauri::RunEvent::Ready => {
            APP_EVENT_LOOP_READY.store(true, Ordering::SeqCst);
        }
        tauri::RunEvent::ExitRequested { api, code, .. } => {
            let state = app_handle.state::<backend::DesktopState>();
            let prevented = code.is_none() && !state.quitting.load(Ordering::SeqCst);
            tracing::info!(
                event = "app.exit_requested",
                ?code,
                prevented,
                "ArcRelay desktop exit requested"
            );
            if prevented {
                api.prevent_exit();
            } else {
                let gaze = app_handle.state::<Arc<gaze::GazeService>>();
                if let Err(error) = tauri::async_runtime::block_on(gaze.stop()) {
                    tracing::warn!(%error, "failed to stop gaze tracking during exit");
                }
                if let Err(error) = app_handle
                    .state::<Arc<arc_input::ArcInputRuntime>>()
                    .shutdown()
                {
                    tracing::warn!(%error, "failed to stop Arc Input during exit");
                }
            }
        }
        tauri::RunEvent::Resumed => {
            let state = app_handle.state::<backend::DesktopState>();
            state.request_input_permission_refresh();
            state.privacy.request_refresh();
        }
        #[cfg(target_os = "macos")]
        tauri::RunEvent::Reopen {
            has_visible_windows: false,
            ..
        } if APP_EVENT_LOOP_READY.load(Ordering::SeqCst) => {
            // macOS can send Reopen during launch, before setup has applied
            // the silent-start preference. Only honor subsequent user requests.
            windowing::request_main_window(app_handle.clone());
        }
        _ => {}
    });
    tracing::info!(event = "app.stopped", "ArcRelay desktop stopped");
    observability::flush();
}
