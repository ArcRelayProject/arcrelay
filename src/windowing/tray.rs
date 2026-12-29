use super::*;
use std::sync::{Arc, Mutex};
use tray_icon::menu::{CheckMenuItem, PredefinedMenuItem, Submenu};

use crate::settings::{AppSettingsPatch, LanguagePreference};

mod collaboration;
use collaboration::{CollaborationState, MAX_DEVICES};

thread_local! {
    static ICON:std::cell::RefCell<Option<tray_icon::TrayIcon>>=const{std::cell::RefCell::new(None)};
    #[cfg(target_os="linux")]
    static LINUX_MENU:std::cell::RefCell<Option<Menu>>=const{std::cell::RefCell::new(None)};
}

#[cfg(target_os = "macos")]
pub(super) fn tray_icon() -> Option<tray_icon::TrayIcon> {
    ICON.with(|slot| slot.borrow().clone())
}

pub(crate) struct TrayRuntime {
    collaboration: Mutex<CollaborationState>,
}

#[derive(Default)]
struct PendingNavigation(Mutex<Option<String>>);

impl PendingNavigation {
    fn set(&self, destination: &str) {
        *self.0.lock().unwrap_or_else(|e| e.into_inner()) = Some(destination.to_owned());
    }

    fn take(&self) -> Option<String> {
        self.0.lock().unwrap_or_else(|e| e.into_inner()).take()
    }
}

static PENDING_NAVIGATION: PendingNavigation = PendingNavigation(Mutex::new(None));

pub fn take_pending_tray_navigation() -> Option<String> {
    PENDING_NAVIGATION.take()
}

// Both native menus and the web UI read these keys from the same catalogs.
const TEXTS: &[&str] = &[
    "打开 ArcRelay",
    "打开剪贴板",
    "发送文件…",
    "打开接收文件夹",
    "剪贴板同步",
    "投屏隐私模式",
    "提示音",
    "提示音静音 1 小时",
    "恢复提示音",
    "已静音，直到 {time}",
    "设置…",
    "帮助与诊断",
    "打开日志文件夹",
    "导出诊断包…",
    "重启 ArcRelay",
    "退出 ArcRelay",
    "选择要发送的文件",
    "操作未完成",
    "无法完成托盘操作，请重试。",
    "诊断包已导出至：{path}",
    "诊断包已导出",
    "ArcRelay · 已连接 {count} 台设备",
    "设备",
    "管理设备…",
    "暂无可用设备",
    "已连接",
    "附近",
    "离线",
    "浏览文件…",
    "断开连接",
    "传输未结束，暂不可断开",
    "附近传输尚未就绪",
    "暂无进行中的附近传输",
    "附近传输：进行中 {active} · 等待确认 {waiting} · 已暂停 {paused}",
    "进入跨屏输入",
    "应用更新",
];

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[repr(usize)]
enum Label {
    Open,
    Clipboard,
    SendFiles,
    ReceiveDirectory,
    Sync,
    Privacy,
    Sounds,
    Mute,
    Unmute,
    MuteStatus,
    Settings,
    Help,
    Logs,
    Diagnostics,
    Restart,
    Quit,
    ChooseFiles,
    ErrorTitle,
    ErrorMessage,
    ExportedPath,
    ExportedTitle,
    ConnectionSummary,
    Devices,
    ManageDevices,
    NoDevices,
    Connected,
    Nearby,
    Offline,
    BrowseFiles,
    Disconnect,
    DisconnectBusy,
    TransferUnavailable,
    TransferIdle,
    TransferSummary,
    OpenInput,
    Updates,
}

fn text(language: LanguagePreference, index: Label) -> String {
    crate::localization::translate(language, TEXTS[index as usize], TEXTS[index as usize])
        .replace("ArcRelay", crate::product::name())
}

#[derive(Debug, PartialEq, Eq)]
struct MenuState {
    language: LanguagePreference,
    clipboard_enabled: bool,
    clipboard_shortcut: String,
    sync_enabled: bool,
    privacy_active: bool,
    mute_until: Option<i64>,
    collaboration: CollaborationState,
}

impl MenuState {
    fn read(app: &DesktopHost) -> Self {
        let state = app.state::<DesktopState>();
        let settings = state.settings.snapshot();
        Self {
            language: settings.language.resolve(),
            clipboard_enabled: settings.clipboard_enabled,
            clipboard_shortcut: settings.clipboard_shortcut,
            sync_enabled: settings.clipboard_sync_enabled,
            privacy_active: crate::product::is_suite() && state.privacy.snapshot().active,
            mute_until: crate::sound::temporary_mute_until(),
            collaboration: app
                .try_state::<TrayRuntime>()
                .map(|runtime| {
                    runtime
                        .collaboration
                        .lock()
                        .unwrap_or_else(|e| e.into_inner())
                        .clone()
                })
                .unwrap_or_default(),
        }
    }

    fn sound_action(&self) -> (&'static str, Label) {
        if self.mute_until.is_some() {
            ("sound-unmute", Label::Unmute)
        } else {
            ("sound-mute", Label::Mute)
        }
    }
}

fn standalone_actions(clipboard: bool) -> [(&'static str, Label); 5] {
    [
        if clipboard {
            ("clipboard", Label::Clipboard)
        } else {
            ("input", Label::OpenInput)
        },
        ("devices", Label::ManageDevices),
        ("settings", Label::Settings),
        ("updates", Label::Updates),
        ("quit", Label::Quit),
    ]
}

fn standalone_menu(state: &MenuState) -> crate::host::Result<Menu> {
    let [open, devices, settings, updates, quit] =
        standalone_actions(crate::product::is_clipboard()).map(|(id, label)| {
            let shortcut = if id == "clipboard"
                && state.clipboard_enabled
                && crate::product::clipboard_active()
            {
                state.clipboard_shortcut.parse().ok()
            } else {
                None
            };
            MenuItem::with_id(id, text(state.language, label), true, shortcut)
        });
    Ok(Menu::with_items(&[
        &open,
        &PredefinedMenuItem::separator(),
        &devices,
        &settings,
        &updates,
        &PredefinedMenuItem::separator(),
        &quit,
    ])?)
}

fn build_menu(state: &MenuState) -> crate::host::Result<Menu> {
    if !crate::product::is_suite() {
        return standalone_menu(state);
    }
    let label = |index| text(state.language, index);
    let item = |id, index| MenuItem::with_id(id, label(index), true, None);
    let show = item("show", Label::Open);
    let status = MenuItem::with_id(
        "devices",
        label(Label::ConnectionSummary)
            .replace("{count}", &state.collaboration.connected_count.to_string()),
        true,
        None,
    );
    let summary = &state.collaboration.transfers;
    let summary_label = if !summary.ready {
        label(Label::TransferUnavailable)
    } else if summary.active + summary.waiting + summary.paused == 0 {
        label(Label::TransferIdle)
    } else {
        label(Label::TransferSummary)
            .replace("{active}", &summary.active.to_string())
            .replace("{waiting}", &summary.waiting.to_string())
            .replace("{paused}", &summary.paused.to_string())
    };
    let transfers = MenuItem::with_id("transfers", summary_label, true, None);
    let devices = Submenu::new(label(Label::Devices), true);
    for device in state.collaboration.devices.iter().take(MAX_DEVICES) {
        let status_label = if device.connected {
            Label::Connected
        } else if device.nearby {
            Label::Nearby
        } else {
            Label::Offline
        };
        let mut name = collaboration::device_name(&device.name);
        if state
            .collaboration
            .devices
            .iter()
            .filter(|peer| peer.name == device.name)
            .count()
            > 1
        {
            let suffix: String = device
                .id
                .chars()
                .rev()
                .take(6)
                .collect::<Vec<_>>()
                .into_iter()
                .rev()
                .collect();
            name = format!("{name} ({})", collaboration::device_name(&suffix));
        }
        let submenu = Submenu::new(format!("{name} · {}", label(status_label)), true);
        if device.can_send {
            submenu.append(&MenuItem::with_id(
                format!("device-send:{}", device.id),
                label(Label::SendFiles),
                true,
                None,
            ))?;
        }
        if device.can_browse {
            submenu.append(&MenuItem::with_id(
                format!("device-files:{}", device.id),
                label(Label::BrowseFiles),
                true,
                None,
            ))?;
        }
        if device.connected {
            submenu.append(&MenuItem::with_id(
                format!("device-disconnect:{}", device.id),
                label(if device.transfer_pending {
                    Label::DisconnectBusy
                } else {
                    Label::Disconnect
                }),
                device.can_disconnect(),
                None,
            ))?;
        }
        submenu.append(&item("devices", Label::ManageDevices))?;
        devices.append(&submenu)?;
    }
    if state.collaboration.devices.is_empty() {
        devices.append(&MenuItem::with_id(
            "no-devices",
            label(Label::NoDevices),
            false,
            None,
        ))?;
    }
    devices.append(&PredefinedMenuItem::separator())?;
    devices.append(&item("devices", Label::ManageDevices))?;
    let clipboard = MenuItem::with_id(
        "clipboard",
        label(Label::Clipboard),
        state.clipboard_enabled || !crate::product::clipboard_active(),
        if crate::product::clipboard_active() {
            state.clipboard_shortcut.parse().ok()
        } else {
            None
        },
    );
    let send = item("send-files", Label::SendFiles);
    let receive = item("receive-directory", Label::ReceiveDirectory);
    let sync = CheckMenuItem::with_id(
        "clipboard-sync",
        label(Label::Sync),
        true,
        state.sync_enabled,
        None,
    );
    let privacy = CheckMenuItem::with_id(
        "privacy",
        label(Label::Privacy),
        true,
        state.privacy_active,
        None,
    );
    let sounds = Submenu::new(label(Label::Sounds), true);
    if let Some(until) = state
        .mute_until
        .and_then(chrono::DateTime::from_timestamp_millis)
    {
        let time = until
            .with_timezone(&chrono::Local)
            .format("%H:%M")
            .to_string();
        sounds.append(&MenuItem::with_id(
            "mute-status",
            label(Label::MuteStatus).replace("{time}", &time),
            false,
            None,
        ))?;
    }
    let (sound_id, sound_label) = state.sound_action();
    sounds.append(&item(sound_id, sound_label))?;
    let settings = item("settings", Label::Settings);
    let help = Submenu::with_items(
        label(Label::Help),
        true,
        &[
            &item("logs", Label::Logs),
            &item("diagnostics", Label::Diagnostics),
            &PredefinedMenuItem::separator(),
            &item("restart", Label::Restart),
        ],
    )?;
    let quit = item("quit", Label::Quit);
    let menu = Menu::with_items(&[
        &status,
        &transfers,
        &PredefinedMenuItem::separator(),
        &show,
        &clipboard,
        &send,
        &receive,
        &PredefinedMenuItem::separator(),
        &devices,
        &PredefinedMenuItem::separator(),
    ])?;
    if crate::product::clipboard_active() {
        menu.append(&sync)?;
    }
    if !crate::product::input_active() {
        menu.append(&item("input", Label::OpenInput))?;
    }
    // Linux currently has no native screen-protection backend.
    if cfg!(any(target_os = "macos", target_os = "windows")) {
        menu.append(&privacy)?;
    }
    menu.append_items(&[
        &sounds,
        &PredefinedMenuItem::separator(),
        &settings,
        &help,
        &PredefinedMenuItem::separator(),
        &quit,
    ])?;
    Ok(menu)
}

fn product_icon() -> crate::host::Result<tray_icon::Icon> {
    #[cfg(target_os = "macos")]
    let fallback = include_bytes!("../../icons/tray-icon.png");
    #[cfg(not(target_os = "macos"))]
    let fallback = include_bytes!("../../icons/icon.png");
    let image = image::load_from_memory(crate::product::tray_icon().unwrap_or(fallback))?;
    let rgba = image.into_rgba8();
    let (width, height) = rgba.dimensions();
    Ok(tray_icon::Icon::from_rgba(rgba.into_raw(), width, height)?)
}

/// Build native items on the actual host main thread, without installing the
/// tray or opening the user's settings, clipboard, or network.
pub(crate) fn smoke_standalone_tray() -> crate::host::Result<()> {
    let state = MenuState {
        language: LanguagePreference::EnUs,
        clipboard_enabled: false,
        clipboard_shortcut: String::new(),
        sync_enabled: false,
        privacy_active: false,
        mute_until: None,
        collaboration: CollaborationState::default(),
    };
    let menu = build_menu(&state)?;
    let items = menu.items();
    let commands = items
        .iter()
        .filter(|item| !matches!(item, tray_icon::menu::MenuItemKind::Predefined(_)))
        .map(|item| item.id().as_ref())
        .collect::<Vec<_>>();
    assert_eq!(
        commands,
        standalone_actions(crate::product::is_clipboard()).map(|(id, _)| id)
    );
    assert!(
        crate::product::tray_icon().is_some(),
        "missing product icon"
    );
    product_icon()?;
    Ok(())
}

pub fn setup_tray(app: &DesktopHost) -> crate::host::Result<()> {
    let state = MenuState::read(app);
    let menu = build_menu(&state)?;
    app.manage(TrayRuntime {
        collaboration: Mutex::new(CollaborationState::default()),
    });
    #[cfg(target_os = "linux")]
    LINUX_MENU.with(|slot| slot.replace(Some(menu.clone())));
    let actions = app.clone();
    tray_icon::menu::MenuEvent::set_event_handler(Some(
        move |event: tray_icon::menu::MenuEvent| {
            let app = actions.clone();
            let id = event.id.as_ref().to_owned();
            crate::application_runtime::spawn(async move {
                if let Err(error) = handle_action(&app, &id).await {
                    tracing::warn!(%error, action = %id, "Tray action failed");
                    let language = app.state::<DesktopState>().settings.snapshot().language;
                    rfd::AsyncMessageDialog::new()
                        .set_title(text(language, Label::ErrorTitle))
                        .set_description(text(language, Label::ErrorMessage))
                        .set_level(rfd::MessageLevel::Error)
                        .show()
                        .await;
                }
                if let Err(error) = refresh_tray_menu(&app) {
                    tracing::warn!(%error, "Could not refresh tray menu");
                }
            });
        },
    ));
    let clicks = app.clone();
    TrayIconEvent::set_event_handler(Some(move |event: TrayIconEvent| {
        if matches!(
            event,
            TrayIconEvent::Click {
                button: MouseButton::Left,
                button_state: MouseButtonState::Up,
                ..
            }
        ) && !(crate::product::is_suite() && super::tray_transfer::reopen(&clicks))
        {
            if let Err(error) = open_product_window(&clicks) {
                tracing::warn!(%error, "Could not open product from tray");
            }
        }
    }));
    let builder = TrayIconBuilder::new()
        .with_id("main-tray")
        .with_menu(Box::new(menu))
        .with_icon(product_icon()?);
    #[cfg(not(target_os = "linux"))]
    let builder = builder
        .with_tooltip(crate::product::name())
        .with_menu_on_left_click(false);
    #[cfg(target_os = "macos")]
    let builder = builder.with_icon_as_template(crate::product::tray_icon().is_none());
    let tray = builder.build()?;
    ICON.with(|slot| slot.replace(Some(tray)));
    // Standalone menus have no live transfer summary or file drop target.
    // Settings changes refresh the menu explicitly.
    if !crate::product::is_suite() {
        return Ok(());
    }
    #[cfg(target_os = "macos")]
    if let Err(error) = super::tray_transfer::setup(app) {
        tracing::warn!(%error, "Could not enable menu bar file drop");
    }

    // Run in the long-lived runtime; constructors above need no Tokio context.
    // Observe backend changes even when the main window has never been created.
    let app = app.clone();
    crate::application_runtime::spawn(async move {
        let mut previous = state;
        let mut interval = tokio::time::interval(std::time::Duration::from_secs(1));
        interval.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Skip);
        loop {
            interval.tick().await;
            if app.state::<DesktopState>().quitting.load(Ordering::Acquire) {
                break;
            }
            let collaboration = CollaborationState::read(&app.state::<DesktopState>()).await;
            *app.state::<TrayRuntime>()
                .collaboration
                .lock()
                .unwrap_or_else(|e| e.into_inner()) = collaboration;
            let next = MenuState::read(&app);
            if next != previous {
                match refresh_tray_menu(&app) {
                    Ok(()) => previous = next,
                    Err(error) => tracing::warn!(%error, "Could not refresh tray state"),
                }
            }
        }
    });
    Ok(())
}

pub(super) fn navigate(app: &DesktopHost, destination: &str) -> Result<(), String> {
    PENDING_NAVIGATION.set(destination);
    ensure_main_window(app).map_err(|e| e.to_string())?;
    crate::native_ui::window(app, "main")
        .ok_or("missing main window")?
        .emit("tray-navigation-pending", ())
        .map_err(|e| e.to_string())
}

async fn handle_action(app: &DesktopHost, id: &str) -> Result<(), String> {
    if !crate::product::is_suite()
        && !standalone_actions(crate::product::is_clipboard())
            .iter()
            .any(|(allowed, _)| id == *allowed)
    {
        return Err("tray action unavailable in this product".into());
    }
    for (prefix, capability) in [
        ("device-send:", "send"),
        ("device-files:", "files"),
        ("device-disconnect:", "disconnect"),
    ] {
        if let Some(peer_id) = id.strip_prefix(prefix) {
            let current = CollaborationState::read(&app.state::<DesktopState>()).await;
            let device = current
                .devices
                .iter()
                .find(|device| device.id == peer_id)
                .ok_or("device is no longer available")?;
            match capability {
                "send" if device.can_send => stage_files(app, Some(peer_id.to_owned())).await?,
                "files" if device.can_browse => navigate(app, &format!("files:{peer_id}"))?,
                "disconnect" if device.can_disconnect() => crate::commands::disconnect_device(
                    app.state::<DesktopState>(),
                    peer_id.to_owned(),
                )
                .await
                .map_err(|e| e.message)?,
                _ => return Err("device capability is no longer available".into()),
            }
            return Ok(());
        }
    }
    match id {
        "show" => ensure_main_window(app).map_err(|e| e.to_string())?,
        "clipboard" if crate::product::is_clipboard() && crate::product::clipboard_active() => {
            open_product_window(app).map_err(|e| e.to_string())?
        }
        "clipboard" => show_clipboard_window(app).map_err(|e| e.to_string())?,
        "input" => open_input_window(app)?,
        "updates" => navigate(app, "settings:about")?,
        "privacy" => {
            app.state::<DesktopState>().privacy.toggle_local();
        }
        "clipboard-sync" if crate::product::clipboard_active() => {
            let state = app.state::<DesktopState>();
            let enabled = !state.settings.snapshot().clipboard_sync_enabled;
            crate::application::settings_service::update(
                app,
                &state,
                AppSettingsPatch {
                    clipboard_sync_enabled: Some(enabled),
                    ..Default::default()
                },
            )
            .await?;
        }
        "sound-mute" | "sound-unmute" => {
            crate::commands::set_sound_temporary_mute(app.clone(), id == "sound-mute")
                .map_err(|e| e.message)?;
        }
        "settings" => navigate(app, "settings")?,
        "devices" => navigate(app, "devices")?,
        "transfers" => navigate(app, "transfers")?,
        "send-files" => stage_files(app, None).await?,
        "receive-directory" => {
            crate::commands::open_transfer_receive_directory(app.state::<DesktopState>())
                .await
                .map_err(|e| e.message)?
        }
        "logs" => {
            crate::application_runtime::spawn_blocking(crate::commands::open_log_directory)
                .await
                .map_err(|e| e.to_string())?
                .map_err(|e| e.message)?;
        }
        "diagnostics" => {
            let bundle = crate::commands::export_diagnostic_bundle(
                app.try_state::<Arc<crate::arc_input::ArcInputRuntime>>()
                    .ok_or("input diagnostics unavailable in this process")?,
            )
            .await
            .map_err(|e| e.message)?;
            let language = app.state::<DesktopState>().settings.snapshot().language;
            rfd::AsyncMessageDialog::new()
                .set_title(text(language, Label::ExportedTitle))
                .set_description(
                    text(language, Label::ExportedPath).replace("{path}", &bundle.path),
                )
                .show()
                .await;
        }
        "restart" => app.restart(),
        "quit" => {
            app.state::<DesktopState>()
                .inner()
                .clone()
                .shutdown_and_exit(app.clone())
                .await;
        }
        _ => {}
    }
    Ok(())
}

async fn stage_files(app: &DesktopHost, target_peer_id: Option<String>) -> Result<(), String> {
    let language = app.state::<DesktopState>().settings.snapshot().language;
    if let Some(files) = rfd::AsyncFileDialog::new()
        .set_title(text(language, Label::ChooseFiles))
        .pick_files()
        .await
    {
        if files.is_empty() {
            return Ok(());
        }
        if let Some(peer_id) = &target_peer_id {
            let current = CollaborationState::read(&app.state::<DesktopState>()).await;
            if !current
                .devices
                .iter()
                .any(|device| &device.id == peer_id && device.can_send)
            {
                return Err("recipient is no longer available".into());
            }
        }
        let service = app
            .state::<Arc<crate::system_share::SystemShareService>>()
            .inner()
            .clone();
        crate::application_runtime::spawn_blocking(move || {
            service.enqueue_paths(
                crate::system_share::SystemShareSource::Tray,
                target_peer_id,
                files
                    .into_iter()
                    .map(|file| file.path().to_path_buf())
                    .collect(),
            )
        })
        .await
        .map_err(|e| e.to_string())?
        .map_err(|e| e.to_string())?;
        ensure_main_window(app).map_err(|e| e.to_string())?;
        crate::system_share::announce_pending(
            app,
            &app.state::<Arc<crate::system_share::SystemShareService>>(),
        );
    }
    Ok(())
}

pub fn refresh_tray_menu(app: &DesktopHost) -> crate::host::Result<()> {
    let state = MenuState::read(app);
    app.on_main(move || {
        let next = build_menu(&state)?;
        #[cfg(target_os = "linux")]
        return LINUX_MENU.with(|slot| {
            let slot = slot.borrow();
            if let Some(menu) = slot.as_ref() {
                replace_menu_contents(menu, next)?;
            }
            Ok(())
        });
        #[cfg(not(target_os = "linux"))]
        {
            ICON.with(|slot| {
                if let Some(tray) = slot.borrow().as_ref() {
                    tray.set_menu(Some(Box::new(next)))
                }
            });
            Ok(())
        }
    })?
}

// Compile this path on every host even though only AppIndicator requires it.
#[cfg_attr(not(target_os = "linux"), allow(dead_code))]
fn replace_menu_contents(current: &Menu, next: Menu) -> crate::host::Result<()> {
    fn as_item(item: &tray_icon::menu::MenuItemKind) -> &dyn tray_icon::menu::IsMenuItem {
        use tray_icon::menu::MenuItemKind::*;
        match item {
            MenuItem(i) => i,
            Submenu(i) => i,
            Predefined(i) => i,
            Check(i) => i,
            Icon(i) => i,
        }
    }
    let previous = current.items();
    let replacements = next.items();
    for item in &replacements {
        next.remove(as_item(item))?;
    }
    let result = (|| {
        for item in &previous {
            current.remove(as_item(item))?;
        }
        for item in &replacements {
            current.append(as_item(item))?;
        }
        Ok(())
    })();
    if result.is_err() {
        // Preserve access to Open/Quit if a native menu mutation fails.
        {
            let items = current.items();
            for item in &items {
                let _ = current.remove(as_item(item));
            }
        }
        for item in &previous {
            let _ = current.append(as_item(item));
        }
    }
    result
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn standalone_trays_are_scoped_before_any_service_starts() {
        assert!(tokio::runtime::Handle::try_current().is_err());
        assert_eq!(
            standalone_actions(true).map(|(id, _)| id),
            ["clipboard", "devices", "settings", "updates", "quit"]
        );
        assert_eq!(
            standalone_actions(false).map(|(id, _)| id),
            ["input", "devices", "settings", "updates", "quit"]
        );
    }

    #[test]
    fn pending_navigation_survives_window_startup_without_runtime() {
        let pending = PendingNavigation::default();
        assert_eq!(pending.take(), None);
        pending.set("settings");
        assert_eq!(pending.take().as_deref(), Some("settings"));
        assert_eq!(pending.take(), None);
    }

    #[test]
    fn mute_action_tracks_backend_expiry_without_runtime() {
        let mut state = MenuState {
            language: LanguagePreference::EnUs,
            clipboard_enabled: true,
            clipboard_shortcut: String::new(),
            sync_enabled: true,
            privacy_active: false,
            mute_until: None,
            collaboration: CollaborationState::default(),
        };
        assert_eq!(state.sound_action(), ("sound-mute", Label::Mute));
        state.mute_until = Some(1234);
        assert_eq!(state.sound_action(), ("sound-unmute", Label::Unmute));
        state.mute_until = None;
        assert_eq!(state.sound_action(), ("sound-mute", Label::Mute));
    }

    #[test]
    fn all_tray_texts_exist_in_every_frontend_catalog() {
        for (language, json) in [
            (
                LanguagePreference::EnUs,
                include_str!("../../frontend/src/locales/en.json"),
            ),
            (
                LanguagePreference::JaJp,
                include_str!("../../frontend/src/locales/ja.json"),
            ),
            (
                LanguagePreference::KoKr,
                include_str!("../../frontend/src/locales/ko.json"),
            ),
            (
                LanguagePreference::DeDe,
                include_str!("../../frontend/src/locales/de.json"),
            ),
            (
                LanguagePreference::FrFr,
                include_str!("../../frontend/src/locales/fr.json"),
            ),
            (
                LanguagePreference::EsEs,
                include_str!("../../frontend/src/locales/es.json"),
            ),
            (
                LanguagePreference::PtBr,
                include_str!("../../frontend/src/locales/pt.json"),
            ),
        ] {
            let catalog: std::collections::HashMap<String, String> =
                serde_json::from_str(json).unwrap();
            for key in TEXTS {
                assert!(
                    catalog.get(*key).is_some_and(|value| !value.is_empty()),
                    "missing {key}"
                );
                assert_eq!(
                    crate::localization::translate(language, key, "missing translation"),
                    catalog[*key],
                    "{language:?}: {key}"
                );
            }
        }
    }
}
