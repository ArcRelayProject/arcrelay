//! Native Rune desktop runtime shared by the suite and focused installers.
mod product;
pub use product::{Product, Standalone};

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
mod host;
use host::DesktopHost;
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

use crate::host::shortcuts::ShortcutState;
const PRIVACY_UNLOCK_SHORTCUT: &str = "CmdOrCtrl+Shift+U";
const INPUT_EMERGENCY_SHORTCUT: &str = "CmdOrCtrl+Alt+Shift+Escape";
const INPUT_RECENTER_SHORTCUT: &str = "CmdOrCtrl+Alt+Shift+M";
static APP_EVENT_LOOP_READY: AtomicBool = AtomicBool::new(false);

pub fn run_standalone(application: Standalone) {
    product::install(application);
    if std::env::args_os().nth(1).as_deref()
        == Some(std::ffi::OsStr::new("--arcrelay-verify-release"))
    {
        let directory = std::env::args_os()
            .nth(2)
            .expect("missing release directory");
        if let Err(error) = app_update::verify_release_assets(
            std::path::Path::new(&directory),
            product::bundle_id(),
            product::name(),
            product::repo(),
            product::version(),
            application.updater_key,
        ) {
            eprintln!("Invalid update assets: {error}");
            std::process::exit(1);
        }
        return;
    }
    run();
}

pub fn run() {
    if std::env::args_os().nth(1).as_deref() == Some(std::ffi::OsStr::new(native_ui::UI_ARGUMENT)) {
        arcrelay_rune_ui::run_product_with_icon(
            product::code(),
            product::version(),
            product::tray_icon(),
        );
        return;
    }
    if product::is_suite() && mcp::stdio::requested(std::env::args_os()) {
        if let Err(error) = mcp::stdio::run() {
            eprintln!("ArcRelay MCP: {error}");
            std::process::exit(1);
        }
        return;
    }
    use tao::{
        event::{Event, StartCause},
        event_loop::{ControlFlow, EventLoopBuilder},
        platform::run_return::EventLoopExtRunReturn,
    };
    let mut events = EventLoopBuilder::<host::Event>::with_user_event().build();
    let app = DesktopHost::new(events.create_proxy());
    if std::env::args_os().nth(1).as_deref() == Some(std::ffi::OsStr::new("--arcrelay-host-smoke"))
    {
        return host::smoke::run(events, app);
    }
    let _observability = observability::init();
    let runtime = application_runtime::build().expect("failed to create application runtime");
    application_runtime::install(&runtime);
    application_runtime::configure_image_workers().expect("failed to configure image workers");

    app.manage(startup::PendingActivations::default());
    let receiver = app.clone();
    let Some(instance) = host::instance::acquire(
        host::config_dir()
            .expect("configuration directory")
            .join("activations"),
        move |args| {
            let app = &receiver;
            if let Some(args) = app.state::<startup::PendingActivations>().push(args) {
                if !product::is_suite() {
                    let host = app.clone();
                    let _ = app.run_on_main_thread(move || {
                        let _ = windowing::open_product_window(&host);
                    });
                    return;
                }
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
        },
    )
    .expect("initialize single instance") else {
        return;
    };
    let hooks = product::acquire(&app).expect("reserve native feature hooks");
    let executable = std::env::current_exe().expect("desktop executable");
    let mut restart = false;
    let code = events.run_return(|event, target, flow| {
        host::TARGET.set(target, || match event {
            Event::NewEvents(StartCause::Init) => {
                *flow = ControlFlow::Wait;
                if let Err(error) = setup(&app) {
                    tracing::error!(%error,"failed to initialize native desktop");
                    *flow = ControlFlow::ExitWithCode(1);
                }
            }
            Event::MainEventsCleared => APP_EVENT_LOOP_READY.store(true, Ordering::SeqCst),
            Event::UserEvent(host::Event::Task(task)) => task(),
            Event::UserEvent(host::Event::Exit(code)) => *flow = ControlFlow::ExitWithCode(code),
            Event::UserEvent(host::Event::Restart) => {
                restart = true;
                *flow = ControlFlow::Exit;
            }
            Event::Resumed => {
                if let Some(state) = app.try_state::<backend::DesktopState>() {
                    state.request_input_permission_refresh();
                    state.privacy.request_refresh();
                }
            }
            #[cfg(target_os = "macos")]
            Event::Reopen { .. } if APP_EVENT_LOOP_READY.load(Ordering::SeqCst) => {
                let _ = windowing::open_product_window(&app);
            }
            _ => {}
        })
    });
    shutdown(&app);
    runtime.shutdown_timeout(std::time::Duration::from_secs(3));
    drop(hooks);
    drop(instance);
    if restart {
        if let Err(e) = std::process::Command::new(executable).spawn() {
            tracing::error!(%e,"failed to restart ArcRelay");
        }
    }
    tracing::info!(event = "app.stopped", "ArcRelay desktop stopped");
    observability::flush();
    if code != 0 {
        std::process::exit(code);
    }
}

fn shutdown(app: &DesktopHost) {
    host::shortcuts::shutdown();
    if let Some(input) = app.try_state::<Arc<arc_input::ArcInputRuntime>>() {
        if let Err(error) = input.shutdown() {
            tracing::warn!(%error,"failed to stop Arc Input");
        }
    }
    if let Some(gaze) = app.try_state::<Arc<gaze::GazeService>>() {
        if let Err(error) = application_runtime::block_on(gaze.stop()) {
            tracing::warn!(%error,"failed to stop gaze tracking");
        }
    }
    native_ui::shutdown(app);
    clipboard_drag::shutdown(app);
    #[cfg(target_os = "windows")]
    windowing::clipboard_windows::shutdown();
    if let Some(gestures) = app.try_state::<Arc<gesture_debug::GestureDebugState>>() {
        gestures.stop();
    }
}

fn setup(app: &DesktopHost) -> Result<(), Box<dyn std::error::Error>> {
    app.manage(commands::ClipboardEditorSessions::default());
    app.manage(app_update::AppUpdateState::default());
    app.manage(Arc::new(clipboard_drag::ClipboardDragService::default()));
    app.manage(Arc::new(gesture_debug::GestureDebugState::default()));
    if let Err(error) = host::shortcuts::init(app) {
        tracing::warn!(%error,"global shortcuts unavailable");
    }
    let system_share = product::is_suite()
        .then(system_share::SystemShareService::for_user)
        .transpose()
        .map_err(std::io::Error::other)?;
    let prepared = crate::application_runtime::block_on(backend::PreparedBackend::initialize())
        .unwrap_or_else(|error| {
            tracing::error!(%error, "Failed to prepare ArcRelay backend");
            std::process::exit(1);
        });
    let desktop_state = prepared.state.clone();
    let input_runtime = if product::input_active() {
        let input_paths = arc_input::ProductPaths::for_application(product::config_name())
            .unwrap_or_else(|error| {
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
        let input_runtime = crate::application_runtime::block_on(arc_input::ArcInputRuntime::load(
            input_paths,
            input_identity,
            desktop_state.network.clone(),
        ))
        .unwrap_or_else(|error| {
            tracing::error!(%error, "cannot start Arc Input runtime");
            std::process::exit(1);
        });
        if product::is_suite() {
            app.manage(gaze::GazeService::new(
                input_runtime.clone(),
                desktop_state.presence_access.clone(),
            ));
        }
        app.manage(input_runtime.clone());
        Some(input_runtime)
    } else {
        None
    };
    let (input_sessions_tx, input_sessions_rx) = tokio::sync::oneshot::channel();
    app.manage(desktop_state);
    if let Some(service) = &system_share {
        app.manage(service.clone());
    }
    if product::clipboard_active() {
        commands::prepare_clipboard_preview_cache(app).map_err(std::io::Error::other)?;
        app.state::<Arc<clipboard_drag::ClipboardDragService>>()
            .start_maintenance(app);
    }
    native_ui::start(app)?;
    windowing::setup_tray(app)?;
    windowing::setup_main_window(app)?;
    let pending_activations = app.state::<startup::PendingActivations>().take();
    for args in pending_activations {
        if args.len() == 2 && args[0] == "--show-feature" {
            product::open(app, &args[1]);
            continue;
        }
        if let Some(service) = &system_share {
            if let Err(error) =
                service.handle_activation_args(args.into_iter().map(std::ffi::OsString::from))
            {
                tracing::warn!(%error, "Could not import queued system share request");
            }
        }
        windowing::open_product_window(app)?;
    }
    if let Some(system_share) = system_share {
        system_share.initialize().map_err(std::io::Error::other)?;
        if let Err(error) = system_share.handle_activation_args(std::env::args_os()) {
            tracing::warn!(%error, "Could not import the launch system share request");
        }
        system_share::announce_pending(app, &system_share);
        system_share::start_external_monitor(app.clone(), system_share.clone());
        #[cfg(target_os = "linux")]
        if let Err(error) = system_share::install_linux_user_integrations() {
            tracing::warn!(%error, "Could not install Linux file-manager share integrations");
        }
    }
    if product::clipboard_active() {
        let clipboard_enabled = app
            .state::<backend::DesktopState>()
            .settings
            .snapshot()
            .clipboard_enabled;
        windowing::sync_clipboard_window(app, clipboard_enabled)?;
        crate::application_runtime::block_on(presence_access::reconcile_clipboard_runtime(
            app,
            &app.state::<backend::DesktopState>(),
        ))
        .map_err(std::io::Error::other)?;
    }
    observability::start_health_reporter();
    hang_watchdog::start(app.clone());
    if product::is_suite() {
        if let Err(error) = app.global_shortcut().on_shortcut(
            PRIVACY_UNLOCK_SHORTCUT,
            |app, _shortcut, event| {
                if event.state != ShortcutState::Pressed {
                    return;
                }
                let privacy = app.state::<backend::DesktopState>().privacy.clone();
                crate::application_runtime::spawn_blocking(move || {
                    match privacy.disable_frontmost_app() {
                        Ok(Some(app_name)) => {
                            tracing::info!(%app_name, "Disabled privacy mask from global shortcut");
                        }
                        Ok(None) => {
                            tracing::debug!(
                                "Privacy unlock shortcut ignored: frontmost app is not protected"
                            );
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
    }
    if let Some(input_runtime) = &input_runtime {
        let emergency_runtime = input_runtime.clone();
        if let Err(error) = app.global_shortcut().on_shortcut(
            INPUT_EMERGENCY_SHORTCUT,
            move |app, _shortcut, event| {
                if event.state != ShortcutState::Pressed {
                    return;
                }
                let runtime = emergency_runtime.clone();
                let gesture_debug = app
                    .state::<Arc<gesture_debug::GestureDebugState>>()
                    .inner()
                    .clone();
                crate::application_runtime::spawn_blocking(move || {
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
                crate::application_runtime::spawn_blocking(move || {
                    if let Err(error) = runtime.recenter_local_pointer() {
                        tracing::error!(%error, "Arc Input pointer recenter failed");
                    }
                });
            },
        ) {
            tracing::warn!(%error, "could not register Arc Input pointer recenter shortcut");
        }
    }
    if let Err(error) = commands::apply_configured_shortcuts(app) {
        tracing::warn!(%error, "Failed to register configured shortcuts");
    }
    if product::is_suite() {
        let shortcut_app = app.clone();
        crate::application_runtime::spawn(async move {
            crate::action_shortcuts::restore(shortcut_app).await;
        });
    }
    let state = app.state::<backend::DesktopState>();
    let mut settings = state.settings.snapshot();
    match autostart::sync_on_startup(app) {
        Ok(launch_at_startup) if settings.launch_at_startup != launch_at_startup => {
            settings.launch_at_startup = launch_at_startup;
            let _ = state.settings.save(settings);
        }
        Ok(_) => {}
        Err(error) => {
            tracing::warn!(%error, "failed to synchronize launch-at-login registration");
        }
    }
    if let Some(input_runtime) = &input_runtime {
        let input_service_id = input_runtime.identity().service_instance_id.clone();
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
        let input_app = app.clone();
        crate::application_runtime::spawn(async move {
            loop {
                match input_events.recv().await {
                    Ok(arc_input::runtime::RuntimeEvent::SnapshotChanged) => {}
                    Ok(arc_input::runtime::RuntimeEvent::GazeCalibrationOverlay(event)) => {
                        if let Err(error) =
                            gaze::apply_gaze_calibration_overlay_event(&input_app, &event)
                        {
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
        crate::application_runtime::spawn(async move {
            match input_sessions_rx.await {
                Ok(incoming) => {
                    if let Err(error) = input_background.run_with_reserved_incoming(incoming).await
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
    }
    prepared.start(
        app.clone(),
        input_sessions_tx,
        input_runtime.map(|runtime| runtime.workspace_input_adapter()),
    );
    Ok(())
}
