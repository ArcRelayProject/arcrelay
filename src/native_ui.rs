//! One Rune UI process shares the existing host services. Both AppKit event
//! loops must run on their process main thread. Pipes are inherited directly
//! by our child; there is no network listener, shell or URL command surface.
use crate::host::DesktopHost;
use arcrelay_rune_ui::protocol::{self, Message, Request};
use serde::{de::DeserializeOwned, Serialize};
use serde_json::Value;
use std::{
    collections::HashMap,
    io,
    process::{Command, Stdio},
    sync::{
        atomic::{AtomicU32, Ordering},
        mpsc, Arc, Mutex,
    },
    thread,
};

pub const UI_ARGUMENT: &str = "--arcrelay-rune-ui";
static UI_PID: AtomicU32 = AtomicU32::new(0);

#[cfg(any(target_os = "macos", target_os = "windows"))]
pub fn is_ui_process(pid: u32) -> bool {
    pid != 0 && UI_PID.load(Ordering::Acquire) == pid
}

#[derive(Default)]
struct Status {
    visible: bool,
    focused: bool,
    presentation: u64,
}

#[derive(Default)]
pub(crate) struct Bridge {
    windows: Mutex<HashMap<String, Status>>,
    sink: Mutex<Option<mpsc::Sender<Message>>>,
}

impl Bridge {
    pub(crate) fn broadcast(&self, name: &str, data: impl Serialize) -> crate::host::Result<()> {
        self.broadcast_lazy(name, |_| serde_json::to_value(data))
    }

    fn broadcast_lazy(
        &self,
        name: &str,
        encode: impl FnOnce(bool) -> serde_json::Result<Value>,
    ) -> crate::host::Result<()> {
        let peers_only = {
            let windows = self.windows.lock().unwrap_or_else(|e| e.into_inner());
            let mut listeners = windows
                .iter()
                .filter(|(label, status)| status.visible && protocol::subscribed(label, name));
            let Some((label, _)) = listeners.next() else {
                return Ok(());
            };
            name == "transfer-state" && label == "clipboard" && listeners.next().is_none()
        };
        let payload = encode(peers_only)?;
        self.send(Message::Event {
            window: peers_only.then(|| "clipboard".to_owned()),
            name: name.into(),
            payload,
        })?;
        Ok(())
    }

    fn send(&self, msg: Message) -> io::Result<()> {
        let sink = self.sink.lock().unwrap_or_else(|e| e.into_inner());
        sink.as_ref()
            .and_then(|tx| tx.send(msg).ok())
            .ok_or_else(|| io::Error::new(io::ErrorKind::BrokenPipe, "Rune UI is unavailable"))
    }
}

impl DesktopHost {
    pub(crate) fn emit_transfer(
        &self,
        snapshot: &arcrelay_transfer::TransferSnapshot,
    ) -> crate::host::Result<()> {
        if let Some(bridge) = self.try_state::<Bridge>() {
            bridge.broadcast_lazy("transfer-state", |peers_only| {
                // Project before serialization to avoid cloning tasks or thumbnails.
                if peers_only {
                    Ok(serde_json::json!({"revision": snapshot.revision, "peers": snapshot.peers}))
                } else {
                    serde_json::to_value(snapshot)
                }
            })?;
        }
        Ok(())
    }
}

#[derive(Clone)]
pub struct NativeWindow {
    app: DesktopHost,
    label: String,
}

impl NativeWindow {
    pub fn label(&self) -> &str {
        &self.label
    }
    pub fn app_handle(&self) -> &DesktopHost {
        &self.app
    }
    pub fn is_visible(&self) -> io::Result<bool> {
        Ok(visible(&self.app, &self.label))
    }
    #[cfg(target_os = "macos")]
    pub fn is_focused(&self) -> io::Result<bool> {
        Ok(self
            .app
            .state::<Bridge>()
            .windows
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .get(&self.label)
            .is_some_and(|s| s.focused))
    }
    pub fn set_focus(&self) -> crate::host::Result<()> {
        show(&self.app, self.label(), serde_json::json!({"resume":true}))
    }
    pub fn destroy(&self) -> crate::host::Result<()> {
        let bridge = self.app.state::<Bridge>();
        bridge
            .windows
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .remove(&self.label);
        bridge.send(Message::Destroy {
            window: self.label.clone(),
        })?;
        Ok(())
    }
    pub fn emit(&self, name: &str, payload: impl Serialize) -> io::Result<()> {
        // A hidden window reloads its snapshot on the next presentation. Avoid
        // serializing background device updates and sensitive clipboard data.
        if !visible(&self.app, &self.label)
            && !matches!(name, "clipboard-drag-ended" | "native-drag")
        {
            return Ok(());
        }
        self.app.state::<Bridge>().send(Message::Event {
            window: Some(self.label.clone()),
            name: name.into(),
            payload: serde_json::to_value(payload)?,
        })
    }
}

pub fn window(app: &DesktopHost, label: &str) -> Option<NativeWindow> {
    app.try_state::<Bridge>()?
        .windows
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .contains_key(label)
        .then(|| NativeWindow {
            app: app.clone(),
            label: label.into(),
        })
}

pub fn visible(app: &DesktopHost, label: &str) -> bool {
    app.try_state::<Bridge>().is_some_and(|b| {
        b.windows
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .get(label)
            .is_some_and(|s| s.visible)
    })
}

pub fn visible_labels(app: &DesktopHost) -> Vec<String> {
    app.state::<Bridge>()
        .windows
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .iter()
        .filter(|(_, s)| s.visible)
        .map(|(k, _)| k.clone())
        .collect()
}

pub fn show(app: &DesktopHost, label: &str, payload: Value) -> crate::host::Result<()> {
    let bridge = app.state::<Bridge>();
    let mut windows = bridge.windows.lock().unwrap_or_else(|e| e.into_inner());
    bridge.send(Message::Show {
        window: label.into(),
        payload,
    })?;
    let status = windows.entry(label.into()).or_default();
    status.visible = true;
    status.presentation = status.presentation.wrapping_add(1);
    Ok(())
}

pub fn hide(app: &DesktopHost, label: &str) -> crate::host::Result<()> {
    let bridge = app.state::<Bridge>();
    let mut windows = bridge.windows.lock().unwrap_or_else(|e| e.into_inner());
    if let Some(status) = windows.get_mut(label) {
        bridge.send(Message::Hide {
            window: label.into(),
        })?;
        status.visible = false;
        status.focused = false;
    }
    Ok(())
}

fn argument<T: DeserializeOwned>(args: &mut Value, key: &str) -> Result<T, String> {
    let value = args.get_mut(key).map(Value::take).unwrap_or_default();
    serde_json::from_value(value).map_err(|_| format!("invalid or missing argument: {key}"))
}

// This preference only preselects the visible permissions in the new-client
// dialog. Changing it never grants permissions to an existing client.
fn agent_preset(dir: &std::path::Path, requested: Option<&str>) -> Result<Value, String> {
    let path = dir.join("agent-default-permission");
    let allowed = |v: &str| matches!(v, "readOnly" | "daily" | "full");
    if let Some(preset) = requested {
        if !allowed(preset) {
            return Err("Unknown agent permission preset".into());
        }
        std::fs::create_dir_all(dir).map_err(|e| e.to_string())?;
        std::fs::write(&path, preset).map_err(|e| e.to_string())?;
        return Ok(Value::from(preset));
    }
    let current = std::fs::read_to_string(path)
        .ok()
        .filter(|s| allowed(s))
        .unwrap_or_else(|| "daily".into());
    Ok(Value::from(current))
}

// Check the capability *before* generated argument extraction. A focused
// host never registers services belonging exclusively to a different app.
fn supports_command(command: &str, suite: bool, clipboard: bool, input: bool) -> bool {
    match command {
        "activate_input_owner"
        | "show_clipboard_window"
        | "restart_product"
        | "claim_product_feature"
        | "get_bootstrap_state"
        | "get_app_settings"
        | "update_app_settings"
        | "take_pending_tray_navigation"
        | "get_log_status"
        | "set_detailed_logging"
        | "open_log_directory"
        | "frontend_log"
        | "check_for_app_update"
        | "get_app_update_status"
        | "open_microsoft_store"
        | "install_app_update"
        | "preview_sound"
        | "get_sound_mute_until"
        | "set_sound_temporary_mute"
        | "reset_sound_preferences"
        | "show_test_system_notification"
        | "quit_app"
        | "respond_pairing"
        | "discover_desktop_devices"
        | "connect_desktop_device"
        | "connect_desktop_address"
        | "forget_paired_device"
        | "disconnect_device"
        | "set_device_auto_connect"
        | "open_input_permission_settings"
        | "close_input_permission_guide"
        | "permission_guide_ready"
        | "start_permission_guide_window_drag"
        | "open_accessibility_system_settings"
        | "refresh_input_permission"
        | "get_application_bundle_path"
        | "get_application_drag_icon_path" => true,
        "clipboard_send_files" => suite && clipboard,
        "get_input_runtime_snapshot"
        | "save_input_workspace"
        | "preview_input_workspace"
        | "arrange_input_workspace"
        | "set_input_sharing_enabled"
        | "take_input_control"
        | "release_input_control"
        | "connect_input_peer"
        | "forget_input_peer"
        | "test_input_edge"
        | "export_diagnostic_bundle" => input,
        "collection_request" | "native_drag_completed" | "native_stop_continuous_paste" => {
            clipboard
        }
        name if name.contains("clipboard") => clipboard,
        name if name.contains("gesture_debug") => input,
        name if name.contains("gaze")
            || name.contains("presence_")
            || name == "open_camera_permission_settings" =>
        {
            suite && input
        }
        _ => suite,
    }
}

async fn dispatch(window: NativeWindow, command: &str, mut args: Value) -> Result<Value, String> {
    let app = window.app_handle();
    if !supports_command(
        command,
        crate::product::is_suite(),
        crate::product::clipboard_active(),
        crate::product::input_active(),
    ) {
        return Err("command unavailable in the active product".into());
    }
    if command == "claim_product_feature" && window.label() == "main" {
        let feature = argument::<String>(&mut args, "feature")?;
        let import = argument::<Option<bool>>(&mut args, "importHistory")?.unwrap_or(false);
        let settings = app.state::<crate::backend::DesktopState>().settings.clone();
        let _mutation = crate::action_shortcuts::MUTATION.lock().await;
        crate::application_runtime::spawn_blocking(move || {
            crate::host::ownership::claim(&feature, import, &settings)
        })
        .await
        .map_err(|e| e.to_string())??;
        app.restart();
        return Ok(Value::Null);
    }
    if command == "native_agent_preset" && window.label() == "main" {
        let dir = crate::host::config_dir().map_err(|e| e.to_string())?;
        let requested = argument::<Option<String>>(&mut args, "preset")?;
        return crate::application_runtime::spawn_blocking(move || {
            agent_preset(&dir, requested.as_deref())
        })
        .await
        .map_err(|e| e.to_string())?;
    }
    #[cfg(target_os = "windows")]
    if command == "native_clipboard_hwnd" && window.label() == "clipboard" {
        crate::windowing::clipboard_windows::register_handle(argument(&mut args, "hwnd")?)?;
        return Ok(Value::Null);
    }
    if command == "native_clipboard_preview_size" && window.label() == "clipboard" {
        crate::windowing::save_preview_size(
            argument(&mut args, "width")?,
            argument(&mut args, "height")?,
        )?;
        return Ok(Value::Null);
    }
    if command == "native_clipboard_size" && window.label() == "clipboard" {
        crate::windowing::save_clipboard_size(
            argument(&mut args, "width")?,
            argument(&mut args, "height")?,
        )?;
        return Ok(Value::Null);
    }
    #[cfg(target_os = "macos")]
    if command == "native_tray_hover" && window.label() == "tray-transfer" {
        crate::windowing::tray_transfer::panel_hover(app, argument(&mut args, "hovering")?);
        return Ok(Value::Null);
    }
    if command == "native_stop_continuous_paste" && window.label() == "continuous-paste-hud" {
        crate::commands::clipboard_stop_continuous_paste(app.clone()).await;
        return Ok(Value::Null);
    }
    #[cfg(target_os = "macos")]
    if command == "native_tray_drop" && window.label() == "tray-transfer" {
        crate::windowing::tray_transfer::receive(app, argument(&mut args, "paths")?);
        return Ok(Value::Null);
    }
    if command == "native_drag_completed" && window.label() == "clipboard" {
        app.state::<Arc<crate::clipboard_drag::ClipboardDragService>>()
            .native_complete(
                app,
                &argument::<String>(&mut args, "token")?,
                argument(&mut args, "dropped")?,
            );
        return Ok(Value::Null);
    }
    if command == "get_transfer_state" && window.label() == "clipboard" {
        let state = crate::commands::get_transfer_state(app.state())
            .await
            .map_err(|error| error.to_string())?;
        return Ok(serde_json::json!({"revision":state.revision, "peers":state.peers}));
    }
    include!(concat!(env!("OUT_DIR"), "/native_dispatch.rs"))
}

fn request(app: &DesktopHost, req: Request) -> crate::host::Result<()> {
    match req {
        Request::Call {
            window: label,
            tag,
            command,
            args,
        } => {
            let Some(source) = window(app, &label) else {
                return Ok(());
            };
            let handle = app.clone();
            crate::application_runtime::spawn(async move {
                let result = Box::pin(dispatch(source, &command, args)).await;
                let _ = handle.state::<Bridge>().send(Message::Reply {
                    window: label,
                    tag,
                    result,
                });
            });
        }
        Request::Hide { window: label } => match label.as_str() {
            "clipboard" => crate::windowing::hide_clipboard_window(app)?,
            "tray-transfer" => crate::windowing::tray_transfer::hide(app)?,
            "main" => {
                hide(app, "main")?;
                app.state::<Arc<crate::gesture_debug::GestureDebugState>>()
                    .stop();
                app.state::<crate::backend::DesktopState>()
                    .print_activity
                    .stop("main");
                crate::windowing::main_window_destroyed(app);
            }
            _ => hide(app, &label)?,
        },
        Request::Focus {
            window: label,
            focused,
        } => {
            let bridge = app.state::<Bridge>();
            let (visible, presentation) = {
                let mut windows = bridge.windows.lock().unwrap_or_else(|e| e.into_inner());
                let Some(w) = windows.get_mut(&label) else {
                    return Ok(());
                };
                w.focused = focused && w.visible;
                (w.visible, w.presentation)
            };
            if label == "main" {
                crate::windowing::set_main_window_active(focused && visible);
                if focused {
                    let state = app.state::<crate::backend::DesktopState>();
                    state.request_input_permission_refresh();
                    state.privacy.request_refresh();
                }
            } else if label == "clipboard" && !focused && visible && !cfg!(target_os = "windows") {
                let app = app.clone();
                crate::application_runtime::spawn(async move {
                    // Native menus temporarily take focus. In particular, on Linux
                    // the focus-out can precede the picker menu-open notification.
                    tokio::time::sleep(std::time::Duration::from_millis(
                        if cfg!(target_os = "linux") { 120 } else { 30 },
                    ))
                    .await;
                    let same_panel = app
                        .state::<Bridge>()
                        .windows
                        .lock()
                        .unwrap_or_else(|e| e.into_inner())
                        .get("clipboard")
                        .is_some_and(|s| s.visible && !s.focused && s.presentation == presentation);
                    if same_panel
                        && !crate::windowing::clipboard_window_pinned()
                        && !crate::windowing::clipboard_context_menu_open()
                    {
                        let _ = crate::windowing::hide_clipboard_window(&app);
                    }
                });
            }
        }
        #[cfg(target_os = "windows")]
        Request::ClipboardPreview { hwnd } => {
            crate::windowing::clipboard_windows::register_preview(hwnd);
        }
        Request::Quit => app.exit(0),
    }
    Ok(())
}

pub fn start(app: &DesktopHost) -> io::Result<()> {
    let mut child = Command::new(std::env::current_exe()?)
        .arg(UI_ARGUMENT)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .spawn()?;
    UI_PID.store(child.id(), Ordering::Release);
    let mut input = child.stdout.take().expect("piped stdout");
    let mut output = child.stdin.take().expect("piped stdin");
    let (send, receive) = mpsc::channel();
    app.manage(Bridge {
        sink: Mutex::new(Some(send)),
        ..Bridge::default()
    });
    thread::Builder::new()
        .name("arcrelay-ui-write".into())
        .spawn(move || {
            for msg in receive {
                if let Err(error) = protocol::write(&mut output, &msg) {
                    if error.kind() == io::ErrorKind::InvalidData {
                        // No bytes have been written for an oversized response.
                        if let Message::Reply { window, tag, .. } = msg {
                            let fallback = Message::Reply {
                                window,
                                tag,
                                result: Err(
                                    "Native response exceeds the window message limit".into()
                                ),
                            };
                            if protocol::write(&mut output, &fallback).is_ok() {
                                continue;
                            }
                        } else {
                            tracing::warn!("Dropped oversized native event");
                            continue;
                        }
                    }
                    tracing::error!(%error, "Rune write failed");
                    break;
                }
            }
        })?;
    let handle = app.clone();
    thread::Builder::new()
        .name("arcrelay-ui-read".into())
        .spawn(move || {
            while let Ok(req) = protocol::read(&mut input) {
                if let Err(error) = request(&handle, req) {
                    tracing::warn!(%error, "native window request failed");
                }
            }
            // A malformed or interrupted response must not strand the child with
            // an open request pipe while this thread waits for it to exit.
            let bridge = handle.state::<Bridge>();
            let disconnected = bridge
                .sink
                .lock()
                .unwrap_or_else(|e| e.into_inner())
                .take()
                .is_some();
            if disconnected && child.try_wait().ok().flatten().is_none() {
                let _ = child.kill();
            }
            let _ = child.wait();
            UI_PID.store(0, Ordering::Release);
            if disconnected {
                tracing::error!("Rune UI disconnected");
                handle.exit(1);
            }
        })?;
    Ok(())
}

pub fn shutdown(app: &DesktopHost) {
    if let Some(bridge) = app.try_state::<Bridge>() {
        if let Some(tx) = bridge.sink.lock().unwrap_or_else(|e| e.into_inner()).take() {
            let _ = tx.send(Message::Quit);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn bridge_omits_unobserved_events_and_projects_clipboard_snapshots_without_tokio() {
        let bridge = Bridge::default();
        let (tx, rx) = mpsc::channel();
        *bridge.sink.lock().unwrap() = Some(tx);
        let show = |label: &str| {
            bridge.windows.lock().unwrap().insert(
                label.into(),
                Status {
                    visible: true,
                    ..Default::default()
                },
            );
        };
        show("clipboard");
        show("clipboard-editor-1");
        bridge
            .broadcast_lazy("transfer-progress", |_| panic!("unobserved event encoded"))
            .unwrap();
        assert!(rx.try_recv().is_err());
        let snapshot = serde_json::json!({"revision":7,"transfers":[{"id":"private"}],"peers":[{"id":"peer"}]});
        bridge
            .broadcast_lazy("transfer-state", |peers_only| {
                Ok(if peers_only {
                    protocol::peer_snapshot(&snapshot)
                } else {
                    snapshot.clone()
                })
            })
            .unwrap();
        assert!(
            matches!(rx.try_recv(), Ok(Message::Event { window: Some(label), payload, .. })
            if label == "clipboard" && payload == protocol::peer_snapshot(&snapshot))
        );
        show("main");
        bridge
            .broadcast_lazy("transfer-state", |peers_only| {
                Ok(if peers_only {
                    protocol::peer_snapshot(&snapshot)
                } else {
                    snapshot.clone()
                })
            })
            .unwrap();
        assert!(
            matches!(rx.try_recv(), Ok(Message::Event { window: None, payload, .. }) if payload == snapshot)
        );
    }

    #[test]
    fn permission_default_round_trips_without_an_async_runtime() {
        let dir = tempfile::tempdir().unwrap();
        assert_eq!(agent_preset(dir.path(), None).unwrap(), "daily");
        assert_eq!(
            agent_preset(dir.path(), Some("readOnly")).unwrap(),
            "readOnly"
        );
        assert!(agent_preset(dir.path(), Some("invalid")).is_err());
        assert_eq!(agent_preset(dir.path(), None).unwrap(), "readOnly");
    }
    #[test]
    fn construction_and_argument_dispatch_need_no_runtime() {
        let b = Bridge::default();
        assert!(b.send(Message::Quit).is_err());
        let mut args = serde_json::json!({"plainCopy":true,"text":"sensitive"});
        assert!(argument::<bool>(&mut args, "plainCopy").unwrap());
        assert_eq!(argument::<Option<u64>>(&mut args, "id").unwrap(), None);
        assert!(!argument::<u64>(&mut args, "text")
            .unwrap_err()
            .contains("sensitive"));
    }
}

#[cfg(test)]
mod product_tests {
    use super::supports_command;
    #[test]
    fn focused_native_calls_cannot_initialize_other_products() {
        assert!(tokio::runtime::Handle::try_current().is_err());
        for command in [
            "get_transfer_state",
            "get_printer_sharing_state",
            "run_automation",
            "native_agent_preset",
            "clipboard_send_files",
            "get_gaze_status",
        ] {
            assert!(!supports_command(command, false, true, false), "{command}");
            assert!(!supports_command(command, false, false, true), "{command}");
        }
        assert!(!supports_command(
            "get_input_runtime_snapshot",
            false,
            true,
            false
        ));
        assert!(supports_command(
            "get_input_runtime_snapshot",
            false,
            false,
            true
        ));
        assert!(!supports_command("clipboard_history", false, false, true));
        assert!(supports_command("clipboard_history", false, true, false));
        assert!(!supports_command("get_gaze_status", true, true, false));
        assert!(!supports_command("collection_request", true, false, true));
        assert!(supports_command(
            "claim_product_feature",
            true,
            false,
            false
        ));
    }
}
