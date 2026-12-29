use super::*;

#[arcrelay_desktop_ipc::command]
pub fn take_pending_tray_navigation() -> Option<String> {
    crate::windowing::take_pending_tray_navigation()
}

#[arcrelay_desktop_ipc::command]
pub async fn preview_sound(event: crate::sound::SoundEvent) -> Result<(), String> {
    crate::sound::preview(event).await
}

#[arcrelay_desktop_ipc::command]
pub fn get_sound_mute_until() -> Option<i64> {
    crate::sound::temporary_mute_until()
}

#[arcrelay_desktop_ipc::command]
pub fn set_sound_temporary_mute(app: DesktopHost, muted: bool) -> Result<Option<i64>, String> {
    crate::sound::set_temporary_mute(muted);
    let until = crate::sound::temporary_mute_until();
    let _ = app.emit("sound-mute-changed", until);
    Ok(until)
}

#[arcrelay_desktop_ipc::command]
pub async fn reset_sound_preferences(
    app: DesktopHost,
    state: State<'_, DesktopState>,
) -> Result<AppSettings, String> {
    let defaults = crate::sound::SoundPreferences::default();
    let patch = serde_json::from_value(serde_json::to_value(defaults).map_err(|e| e.to_string())?)
        .map_err(|e| e.to_string())?;
    crate::application::settings_service::update(
        &app,
        &state,
        crate::settings::AppSettingsPatch {
            sounds: Some(patch),
            ..Default::default()
        },
    )
    .await
}

#[arcrelay_desktop_ipc::command]
pub async fn get_app_settings(state: State<'_, DesktopState>) -> Result<AppSettings, String> {
    Ok(state.settings.snapshot().for_ui())
}

fn require_main(window: &crate::native_ui::NativeWindow) -> Result<(), String> {
    if window.label() != "main" {
        return Err("only the main window can activate a product".into());
    }
    Ok(())
}

#[arcrelay_desktop_ipc::command]
pub fn show_clipboard_window(
    window: crate::native_ui::NativeWindow,
    app: DesktopHost,
) -> Result<(), String> {
    require_main(&window)?;
    if crate::product::is_input() {
        return Err("clipboard is not included in this product".into());
    }
    crate::windowing::show_clipboard_window(&app).map_err(|error| error.to_string())
}

#[arcrelay_desktop_ipc::command]
pub fn activate_input_owner(window: crate::native_ui::NativeWindow) -> Result<(), String> {
    require_main(&window)?;
    if crate::product::is_clipboard() || crate::product::input_active() {
        return Err("no external input owner is available".into());
    }
    crate::product::activate_input()
}

#[arcrelay_desktop_ipc::command]
pub fn restart_product(
    window: crate::native_ui::NativeWindow,
    app: DesktopHost,
) -> Result<(), String> {
    require_main(&window)?;
    app.restart();
    Ok(())
}

#[arcrelay_desktop_ipc::command]
pub async fn show_test_system_notification(
    app: DesktopHost,
    state: State<'_, DesktopState>,
) -> Result<String, String> {
    crate::desktop_notification::show_test(&app, &state.settings)?;
    Ok(crate::desktop_notification::localized(
        state.settings.snapshot().language,
        "测试通知已发送",
        "Test notification sent",
    ))
}

#[arcrelay_desktop_ipc::command]
pub async fn update_app_settings(
    app: DesktopHost,
    state: State<'_, DesktopState>,
    patch: crate::settings::AppSettingsPatch,
) -> Result<AppSettings, String> {
    crate::application::settings_service::update(&app, &state, patch).await
}

#[arcrelay_desktop_ipc::command]
pub async fn open_sniptra_settings(state: State<'_, DesktopState>) -> Result<String, String> {
    if !state.settings.snapshot().enhanced_screenshot_enabled {
        return Err("enable Sniptra enhanced screenshots first".to_string());
    }
    state.screenshot.ensure_available()?;
    match state.screenshot.open_settings()? {
        crate::screenshot::StartOutcome::Started(pid) => {
            Ok(format!("Sniptra 截图设置已打开（pid {pid}）"))
        }
        crate::screenshot::StartOutcome::AlreadyRunning => {
            Ok("Sniptra 截图或设置界面已经打开".to_string())
        }
    }
}

#[arcrelay_desktop_ipc::command]
pub fn open_full_disk_access_settings() -> Result<(), String> {
    #[cfg(target_os = "macos")]
    {
        std::process::Command::new("open")
            .arg("x-apple.systempreferences:com.apple.preference.security?Privacy_AllFiles")
            .spawn()
            .map(|_| ())
            .map_err(|error| format!("failed to open Full Disk Access settings: {error}"))
    }

    #[cfg(not(target_os = "macos"))]
    {
        Err("Full Disk Access settings are only available on macOS".to_string())
    }
}

#[arcrelay_desktop_ipc::command]
pub async fn start_screenshot_capture(state: State<'_, DesktopState>) -> Result<String, String> {
    if !state.settings.snapshot().enhanced_screenshot_enabled {
        return Err("enable enhanced screenshots first".to_string());
    }
    state.screenshot.ensure_available()?;
    match state.screenshot.capture_region()? {
        crate::screenshot::StartOutcome::Started(_) => Ok("区域截图已打开".to_string()),
        crate::screenshot::StartOutcome::AlreadyRunning => Ok("截图界面已经打开".to_string()),
    }
}

pub(crate) fn apply_launch_at_startup(app: &DesktopHost, enabled: bool) -> Result<(), String> {
    if enabled {
        crate::autostart::enable(app)
    } else {
        crate::autostart::disable(app)
    }
    .map_err(|error| format!("failed to update launch-at-login setting: {error}"))
}

pub fn apply_configured_shortcuts(app: &DesktopHost) -> Result<(), String> {
    let state = app.state::<DesktopState>();
    let settings = state.settings.snapshot();
    register_clipboard_shortcut(app, &settings)?;
    register_screenshot_shortcut(app, &settings)
}

fn configured_shortcuts(settings: &AppSettings) -> [Option<&str>; 2] {
    [
        (crate::product::clipboard_active() && settings.clipboard_enabled)
            .then_some(settings.clipboard_shortcut.as_str()),
        (crate::product::is_suite() && settings.enhanced_screenshot_enabled)
            .then_some(settings.screenshot_shortcut.as_str()),
    ]
}

pub(crate) fn replace_global_shortcuts(
    app: &DesktopHost,
    previous: &AppSettings,
    next: &AppSettings,
) -> Result<(), String> {
    let shortcuts = app.global_shortcut();
    let previous_shortcuts = configured_shortcuts(previous);
    // Check ownership before changing anything: a failed registration must
    // never cause rollback to unregister another feature's shortcut.
    let previous_ids = previous_shortcuts
        .iter()
        .flatten()
        .filter_map(|key| key.parse::<crate::host::shortcuts::Shortcut>().ok())
        .collect::<HashSet<_>>();
    for key in configured_shortcuts(next).into_iter().flatten() {
        let shortcut = key
            .parse::<crate::host::shortcuts::Shortcut>()
            .map_err(|e| e.to_string())?;
        if shortcuts.is_registered(shortcut) && !previous_ids.contains(&shortcut) {
            return Err("global shortcut is already used by another ArcRelay feature".to_string());
        }
    }
    for shortcut in previous_shortcuts.into_iter().flatten() {
        if shortcuts.is_registered(shortcut) {
            shortcuts
                .unregister(shortcut)
                .map_err(|error| format!("failed to update global shortcut: {error}"))?;
        }
    }
    if let Err(error) =
        register_clipboard_shortcut(app, next).and_then(|_| register_screenshot_shortcut(app, next))
    {
        for shortcut in configured_shortcuts(next).into_iter().flatten() {
            let _ = shortcuts.unregister(shortcut);
        }
        let _ = register_clipboard_shortcut(app, previous);
        let _ = register_screenshot_shortcut(app, previous);
        return Err(error);
    }
    Ok(())
}

fn register_clipboard_shortcut(app: &DesktopHost, settings: &AppSettings) -> Result<(), String> {
    let [Some(shortcut), _] = configured_shortcuts(settings) else {
        return Ok(());
    };
    app.global_shortcut()
        .on_shortcut(shortcut, |app, _shortcut, event| {
            if event.state != ShortcutState::Pressed {
                return;
            }
            if !app
                .state::<DesktopState>()
                .settings
                .snapshot()
                .clipboard_enabled
            {
                return;
            }
            if crate::commands::clipboard_continuous_paste_active() {
                let app = app.clone();
                crate::application_runtime::spawn(async move {
                    if let Err(error) =
                        crate::commands::paste_next_continuous_record(app.clone()).await
                    {
                        tracing::warn!(%error, "Failed to execute continuous clipboard paste");
                        let _ = crate::commands::clipboard_stop_continuous_paste(app.clone()).await;
                        let _ = app.emit("clipboard-continuous-paste-error", error);
                    }
                });
                return;
            }
            if let Err(error) = crate::windowing::toggle_clipboard_window(app) {
                tracing::warn!(%error, "failed to toggle clipboard window");
            }
        })
        .map_err(|error| format!("failed to register clipboard shortcut; it may conflict with another application: {error}"))
}

fn register_screenshot_shortcut(app: &DesktopHost, settings: &AppSettings) -> Result<(), String> {
    let [_, Some(shortcut)] = configured_shortcuts(settings) else {
        return Ok(());
    };
    app.global_shortcut()
        .on_shortcut(shortcut, |app, _shortcut, event| {
            if event.state != ShortcutState::Pressed {
                return;
            }
            let state = app.state::<DesktopState>();
            if !state.screenshot.is_enabled() {
                return;
            }
            let screenshot = state.screenshot.clone();
            crate::application_runtime::spawn_blocking(move || {
                if let Err(error) = screenshot.capture_region() {
                    tracing::warn!(%error, "failed to start screenshot from global shortcut");
                }
            });
        })
        .map_err(|error| format!("failed to register screenshot shortcut; it may conflict with another application: {error}"))
}

#[cfg(test)]
include!(concat!(env!("OUT_DIR"), "/src_commands_settings_ipc.rs"));
