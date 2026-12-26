mod actions;
#[cfg(test)]
pub(crate) use actions::fixture;
mod automations;
mod calibration;
mod files;
mod gesture_debug;
mod icons;
mod input;
mod settings;
mod transfer;
mod ui;

use crate::Host;
use rune::{Cx, El, Key, KeyEvent, TextEdit, Tx, col, el, row};
use serde_json::{Value, json};
use std::collections::BTreeMap;
use std::rc::Rc;

use ui::*;

#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
enum Page {
    #[default]
    Actions,
    Notifications,
    Automations,
    Privacy,
    Transfer,
    Files,
    Printers,
    Input,
    Settings,
}

impl Page {
    const NAV: [(Self, &str, &str); 9] = [
        (Self::Actions, "快捷动作", "Lightning"),
        (Self::Notifications, "通知", "Bell"),
        (Self::Automations, "自动化", "SquaresFour"),
        (Self::Privacy, "投屏隐私", "Shield"),
        (Self::Transfer, "附近传输", "PaperPlaneTilt"),
        (Self::Files, "远程文件", "HardDrives"),
        (Self::Printers, "打印机共享", "Printer"),
        (Self::Input, "跨屏输入", "Keyboard"),
        (Self::Settings, "设置", "Gear"),
    ];
}

struct Confirmation {
    title: String,
    description: String,
    action: Rc<dyn Fn(&mut State)>,
}

#[derive(Default)]
pub struct State {
    pub host: Host,
    page: Page,
    settings_tab: &'static str,
    input_tab: &'static str,
    data: BTreeMap<String, Value>,
    fields: BTreeMap<String, TextEdit>,
    desktop: Value,
    actions: Vec<Value>,
    action_revision: Option<u64>,
    runtime_revision: Option<u64>,
    selected_action: String,
    selected_notification: String,
    selected_device: String,
    selected_automation: String,
    selected_activity: String,
    action_draft: Value,
    automation_draft: Value,
    input_draft: Value,
    preview_generation: u64,
    gesture_debug: gesture_debug::GestureDebug,
    calibration: calibration::Calibration,
    dialog_value: Value,
    modal: &'static str,
    confirm: Option<Confirmation>,
    toast: Option<(String, bool)>,
    open: bool,
    transfer_files: Vec<Value>,
    transfer_requests: Vec<String>,
    transfer_peer: String,
    transfer_detail: String,
    transfer_sending: bool,
    file_peer: String,
    file_share: String,
    file_path: String,
    file_selection: Vec<String>,
    file_history: Vec<String>,
    file_history_index: usize,
    file_generation: u64,
    file_location_generation: u64,
    file_writable: bool,
    file_sort: &'static str,
    file_sort_direction: &'static str,
    file_layout: &'static str,
    print_tab: &'static str,
}

impl State {
    pub fn shown(&mut self, payload: Value) {
        self.open = true;
        self.call("desktop", "get_bootstrap_state", Value::Null);
        self.call("settings", "get_app_settings", Value::Null);
        self.call("modules", "get_runtime_modules", Value::Null);
        if !self.destination(&payload) {
            self.refresh();
        }
        self.call("navigation", "take_pending_tray_navigation", Value::Null);
        self.call(
            "pending-transfer",
            "take_pending_transfer_request",
            Value::Null,
        );
        self.call(
            "system-share-list",
            "list_system_share_requests",
            Value::Null,
        );
    }

    pub fn hidden(&mut self) {
        if self.page == Page::Printers {
            self.call("quiet", "observe_print_jobs", json!({"enabled":false}));
        }
        if self.page == Page::Actions {
            self.call("quiet", "observe_action_output", json!({"actionId":null}));
        }
        if self.page == Page::Input {
            self.leave_input();
        }
        if self.page == Page::Files {
            self.cancel_file_thumbnails();
        }
        self.data.remove("shortcut-capture");
        self.open = false;
    }

    fn destination(&mut self, payload: &Value) -> bool {
        let where_to = payload
            .as_str()
            .or_else(|| payload.get("page").and_then(Value::as_str));
        match where_to {
            Some("actions") => self.navigate(Page::Actions),
            Some("notifications") => self.navigate(Page::Notifications),
            Some("workflows" | "automations") => self.navigate(Page::Automations),
            Some("privacy") => self.navigate(Page::Privacy),
            Some("transfer" | "transfers") => self.navigate(Page::Transfer),
            Some("printers") => self.navigate(Page::Printers),
            Some("input") => self.navigate(Page::Input),
            Some("settings" | "devices" | "settings:clipboard") => {
                self.settings_tab = if where_to == Some("settings:clipboard") {
                    "clipboard"
                } else {
                    "connection"
                };
                self.navigate(Page::Settings);
            }
            Some("files") => {
                self.navigate(Page::Files);
                if let Some(peer) = payload.get("peerId").and_then(Value::as_str) {
                    self.open_file_peer(peer.to_owned());
                }
            }
            Some(key) if key.starts_with("files:") => {
                self.navigate(Page::Files);
                self.open_file_peer(key["files:".len()..].to_owned());
            }
            _ => return false,
        }
        true
    }

    fn navigate(&mut self, page: Page) {
        if page != self.page {
            if self.page == Page::Printers {
                self.call("quiet", "observe_print_jobs", json!({"enabled":false}));
            }
            if self.page == Page::Actions {
                self.call("quiet", "observe_action_output", json!({"actionId":null}));
            }
            if self.page == Page::Files {
                self.cancel_file_thumbnails();
            }
            if self.page == Page::Input {
                self.leave_input();
            }
            self.confirm = None;
            self.modal = "";
            self.data.remove("shortcut-capture");
            self.toast = None;
        }
        self.page = page;
        self.refresh();
    }

    fn refresh(&mut self) {
        match self.page {
            Page::Actions => self.observe_action(),
            Page::Notifications => self.refresh_notifications(),
            Page::Automations => self.refresh_automations(),
            Page::Privacy => {}
            Page::Transfer => self.call("transfers", "get_transfer_state", Value::Null),
            Page::Files => {
                self.call("file-state", "get_remote_file_state", Value::Null);
                self.call("file-transfers", "list_remote_file_transfers", Value::Null);
                self.call("system-folders", "list_system_folders", Value::Null);
            }
            Page::Printers => {
                self.call("printers", "get_printer_sharing_state", Value::Null);
                self.call("print-jobs", "get_print_job_activity", Value::Null);
                self.call("quiet", "observe_print_jobs", json!({"enabled":true}));
            }
            Page::Input => {
                self.call("input", "get_input_runtime_snapshot", Value::Null);
                if self.input_tab == "gestures" {
                    self.show_gestures();
                }
                if self.input_tab == "gaze" {
                    self.refresh_gaze();
                }
            }
            Page::Settings => self.refresh_settings(),
        }
    }

    fn refresh_notifications(&mut self) {
        self.call(
            "notifications",
            "list_notifications",
            json!({
                "includeRead":true, "limit": 200
            }),
        );
    }

    fn call(&self, tag: impl Into<String>, command: &str, args: Value) {
        self.host
            .call(tag, command, if args.is_null() { json!({}) } else { args });
    }

    fn retrieve(&self, command: &str) {
        self.call(command, command, Value::Null);
    }

    fn store(&mut self, category: impl Into<String>, value: Value) {
        self.data.insert(category.into(), value);
    }

    fn datum(&self, category: &str) -> &Value {
        self.data.get(category).unwrap_or(&Value::Null)
    }

    fn field(&mut self, key: &str, value: impl Into<String>) {
        self.fields.insert(key.to_owned(), TextEdit::new(value));
    }

    fn field_text(&self, key: &str) -> &str {
        self.fields.get(key).map_or("", |edit| edit.text.as_str())
    }

    fn apply_desktop(&mut self, mut payload: Value) {
        let Some(revision) = payload["revision"].as_u64() else {
            return;
        };
        if self.desktop["pendingPairing"]["deviceId"] != payload["pendingPairing"]["deviceId"] {
            self.data.remove("pairing-grants");
        }
        if self
            .action_revision
            .is_none_or(|previous| revision >= previous)
            && let Some(actions) = payload
                .get_mut("actions")
                .and_then(|value| value.as_array_mut())
        {
            self.actions = std::mem::take(actions);
            self.action_revision = Some(revision);
            if !self
                .actions
                .iter()
                .any(|action| action["id"] == self.selected_action)
            {
                self.selected_action = self
                    .actions
                    .first()
                    .map_or("", |value| str_at(value, "id"))
                    .into();
                if self.page == Page::Actions {
                    self.observe_action();
                }
            }
        }
        if self
            .runtime_revision
            .is_none_or(|previous| revision >= previous)
        {
            self.runtime_revision = Some(revision);
            self.desktop = payload;
        }
    }

    fn patch(&self, patch: Value) {
        self.call("settings", "update_app_settings", json!({"patch":patch}));
    }

    fn ask(
        &mut self,
        title: impl Into<String>,
        description: impl Into<String>,
        action: impl Fn(&mut State) + 'static,
    ) {
        self.confirm = Some(Confirmation {
            title: title.into(),
            description: description.into(),
            action: Rc::new(action),
        });
    }

    fn feedback(&mut self, message: impl Into<String>, error: bool) {
        self.toast = Some((message.into(), error));
    }

    pub fn event(&mut self, name: &str, payload: Value) {
        match name {
            "close-requested" => self.host.hide(),
            "desktop-state" | "desktop-runtime" => self.apply_desktop(payload),
            "app-settings-changed" => self.apply_settings(payload),
            "runtime-modules" => self.store("modules", payload),
            "notification-count" => self.desktop["unreadNotificationCount"] = payload,
            "notifications-changed" if self.open && self.page == Page::Notifications => {
                self.refresh_notifications()
            }
            "privacy-state" => self.desktop["privacy"] = payload,
            "tray-navigation-pending" => {
                self.call("navigation", "take_pending_tray_navigation", Value::Null)
            }
            "app-update-checked" => self.store("update", payload),
            "app-update-progress" => self.store("update-progress", payload),
            "sound-mute-changed" => self.store("get_sound_mute_until", payload),
            "web-gateway-status" => self.store("web-status", payload),
            "desktop-notification" if self.open => {
                self.feedback(str_at(&payload, "body"), flag(&payload, "error"))
            }
            "transfer-state" => self.apply_transfers(payload),
            "transfer-progress" => self.transfer_progress(payload),
            "open-transfer-request" => {
                self.navigate(Page::Transfer);
                self.transfer_detail = payload
                    .as_str()
                    .unwrap_or_else(|| str_at(&payload, "transferId"))
                    .to_owned();
                if !self.transfer_detail.is_empty() {
                    self.modal = "transfer-detail";
                }
            }
            "open-system-share-request" => self.stage_system_share(payload),
            "print-job-activity" => self.store("print-jobs", payload),
            "print-job-activity-error" if self.page == Page::Printers => {
                self.feedback(str_at(&payload, "message"), true)
            }
            "automation-configuration" if self.page == Page::Automations => {
                self.refresh_automations()
            }
            "automation-activity" if self.page == Page::Automations => self.call(
                "activities",
                "list_automation_activities",
                json!({"automationId":null,"limit":100}),
            ),
            "action-output" if payload["actionId"] == self.selected_action => {
                self.store("action-output", payload)
            }
            "arc-input-state" => self.store("input", payload),
            "input-metrics" => {
                self.store("input-metrics", payload);
            }
            "gaze-state" => self.gaze_status(payload),
            "gaze-calibration-cancel" if payload == self.calibration.session => {
                self.cancel_calibration()
            }
            "tick" if self.open && self.page == Page::Input && self.input_tab == "gaze" => {
                self.calibration_tick()
            }
            "tick" if self.open && self.page == Page::Input && self.input_tab == "gestures" => {
                self.debug_event("tick", payload)
            }
            "gaze-preview" if self.open && self.page == Page::Input && self.input_tab == "gaze" => {
                self.store("gaze-preview", payload)
            }
            "remote-file-transfer" => self.remote_transfer_event(payload),
            "remote-file-edit-status" if self.page == Page::Files => {
                let synced = payload["status"] == "synced";
                self.feedback(str_at(&payload, "message"), !synced);
                if synced
                    && str_at(&payload, "relativePath")
                        .rsplit_once('/')
                        .map_or("", |(parent, _)| parent)
                        == self.file_path
                {
                    self.read_directory(None);
                }
            }
            _ => {}
        }
    }

    pub fn reply(&mut self, tag: String, result: Result<Value, String>) {
        if tag.starts_with("gesture:") {
            return self.debug_reply(&tag, result);
        }
        if tag.starts_with("workspace:") {
            return self.workspace_reply(&tag, result);
        }
        if tag.starts_with("cal:") {
            return self.calibration_reply(&tag, result);
        }
        if let Some(key) = tag.strip_prefix("transfer-auto:") {
            self.transfer_automatic_done(key, result.err());
            return;
        }
        let value = match result {
            Ok(value) => value,
            Err(error) => {
                if tag == "transfer-sent" {
                    self.transfer_sending = false;
                    self.data.remove("manual-transfer-batch");
                }
                if matches!(tag.as_str(), "validate-action-shortcut" | "refresh-actions") {
                    self.data.remove("action-pending");
                }
                if tag != "quiet" && !tag.starts_with("file-thumb:") {
                    self.feedback(error, true);
                }
                return;
            }
        };
        match tag.as_str() {
            "quiet" => {}
            "desktop" => self.apply_desktop(value),
            "settings" => self.apply_settings(value),
            "navigation" => {
                self.destination(&value);
            }
            "pending-transfer" if !value.is_null() => self.event("open-transfer-request", value),
            "pending-transfer" => {}
            "system-share-list" => {
                for request in list(&value) {
                    self.stage_system_share(request.clone());
                }
            }
            "refresh-desktop" => {
                if self.modal == "connect" {
                    self.modal = "";
                }
                self.call("desktop", "get_bootstrap_state", Value::Null);
            }
            "refresh-settings" => self.refresh_settings(),
            "action-result" => {
                if let Some(message) = value.as_str() {
                    self.feedback(message, false);
                }
                self.observe_action();
            }
            "validate-action-shortcut" => self.validated_action(),
            "refresh-actions" => {
                self.data.remove("action-pending");
                if value["actions"].is_array() {
                    self.apply_desktop(value);
                } else {
                    self.call("desktop", "get_bootstrap_state", Value::Null);
                }
                self.modal = "";
            }
            "refresh-notifications" | "notifications" => {
                if value.is_array() {
                    if !list(&value)
                        .iter()
                        .any(|entry| entry["id"] == self.selected_notification)
                    {
                        self.selected_notification =
                            list(&value).first().map(id).unwrap_or_default();
                    }
                    self.store("notifications", value);
                } else {
                    self.refresh_notifications();
                }
            }
            "refresh-automations" => {
                self.modal = "";
                self.refresh_automations();
            }
            "automation-run" => {
                self.modal = "";
                self.dialog_value = json!({"automationsPage":"activity"});
                self.refresh_automations();
            }
            "automation-calibration" => self.bluetooth_calibration(value),
            "automation-template-action" => self.apply_desktop(value),
            "automations" | "automation_capabilities" => {
                self.store(tag, value);
                self.check_loaded_automations();
            }
            tag if tag.starts_with("automation-path:") => {
                if let Some(path) = value.as_str() {
                    self.field(&tag["automation-path:".len()..], path);
                }
            }
            "refresh-files" => self.read_directory(None),
            "file-mutation" => {
                self.modal = "";
                self.read_directory(None);
            }
            "refresh-system-folders" => {
                self.call("system-folders", "list_system_folders", Value::Null)
            }
            "refresh-file-transfers" => {
                self.call("file-transfers", "list_remote_file_transfers", Value::Null)
            }
            "refresh-transfers" => self.call("transfers", "get_transfer_state", Value::Null),
            "transfers" => self.apply_transfers(value),
            "transfer-picked" => self.inspect_transfer_files(value),
            "transfer-inspected" => self.append_transfer_files(value),
            "transfer-sent" => {
                self.transfer_sending = false;
                self.transfer_detail.clear();
                self.finish_manual_transfer();
                self.call("transfers", "get_transfer_state", Value::Null);
            }
            "transfer-resolved" => {
                self.modal = "";
                self.call("transfers", "get_transfer_state", Value::Null);
            }
            "privacy" => self.desktop["privacy"] = value,
            "get_input_runtime_snapshot" | "input" => self.store("input", value),
            "gaze" => self.gaze_status(value),
            "cameras" => {
                if self.field_text("gaze-camera").is_empty()
                    && let Some(first) = list(&value).first()
                {
                    self.field("gaze-camera", str_at(first, "id"));
                }
                self.store("cameras", value);
            }
            "input-saved" => {
                self.reset_workspace();
                if value["configuration"].is_object() {
                    self.store("input", value);
                } else {
                    self.refresh();
                }
            }
            "action-output" if value["actionId"] != self.selected_action => {}
            "files-deleted" => {
                let failures = list(&value)
                    .iter()
                    .filter_map(|result| result["error"].as_str())
                    .collect::<Vec<_>>()
                    .join("\n");
                if !failures.is_empty() {
                    self.feedback(failures, true);
                }
                self.read_directory(None);
            }
            tag if tag.starts_with("file-open:") => self.file_edit_opened(tag, value),
            tag if tag.starts_with("file-stop:") => self.file_edit_stopped(tag),
            tag if tag.starts_with("file-thumb:") => {
                if tag
                    .split(':')
                    .nth(1)
                    .and_then(|generation| generation.parse::<u64>().ok())
                    == Some(self.file_generation)
                {
                    self.store(tag, value);
                }
            }
            "import-actions" => {
                self.modal = "";
                self.call("desktop", "get_bootstrap_state", Value::Null);
            }
            "install-preset" => {
                self.call("desktop", "get_bootstrap_state", Value::Null);
                self.call("presets", "get_action_presets", Value::Null);
            }
            "mcp-client-updated" => {
                self.modal = "";
                self.refresh_settings();
            }
            "mcp-client-created" => {
                self.call(
                    "mcp-config",
                    "get_mcp_client_config",
                    json!({"clientId":value["id"]}),
                );
                self.refresh_settings();
            }
            "mcp-config" => {
                self.modal = "mcp-config";
                self.store("mcp-config", value);
            }
            "file-qr" if self.modal == "file-qr" => self.store("file-qr", value),
            "file-qr" => {}
            "web-revoke" => self.call("web-status", "get_web_gateway_status", Value::Null),
            "local-shares-updated" => {
                if self.modal == "web-policy" {
                    self.modal = "";
                    self.fields.remove("web-password");
                    self.fields.remove("web-password-confirm");
                }
                self.call("local-shares", "get_local_file_shares", Value::Null);
            }
            tag if tag.starts_with("file-shares:") || tag.starts_with("file-directory:") => {
                self.file_reply(tag, value)
            }
            "show_test_system_notification"
            | "start_screenshot_capture"
            | "open_sniptra_settings" => {
                if let Some(message) = value.as_str() {
                    self.feedback(message, false);
                }
            }
            _ => self.store(tag, value),
        }
    }

    pub fn key(&mut self, event: &KeyEvent, tx: &mut Tx) -> bool {
        if self.shortcut_key(event) {
            return true;
        }
        if event.key == Key::Escape {
            if self.confirm.take().is_some() {
                return true;
            }
            if !self.modal.is_empty() {
                self.modal = "";
                return true;
            }
        }
        if event.is_command('k') {
            tx.focus(
                match self.page {
                    Page::Actions => "action-search",
                    Page::Notifications => "notification-search",
                    Page::Automations => "automation-search",
                    Page::Files => "file-search",
                    _ => return false,
                },
                true,
            );
            return true;
        }
        self.file_keyboard(event) || self.input_keys(event)
    }
}

pub fn view(s: &State, cx: &mut Cx<State>) -> El {
    let (width, height) = cx.window_size();
    let t = Theme::new(
        match str_at(s.datum("settings"), "theme") {
            "dark" => true,
            "light" => false,
            _ => cx.env().system_dark,
        },
        width,
        height,
    );
    let body = match s.page {
        Page::Actions => actions::view(s, t),
        Page::Notifications => actions::notifications(s, t),
        Page::Automations => automations::view(s, t),
        Page::Privacy => settings::privacy(s, t),
        Page::Transfer => transfer::view(s, t),
        Page::Files => files::view(s, t),
        Page::Printers => files::printers(s, t),
        Page::Input => input::view(s, t),
        Page::Settings => settings::view(s, t),
    };
    let titlebar = titlebar(s, t, cx.is_maximized());
    let mut root = col()
        .key("main-window-root")
        .w_full()
        .h_full()
        .fill(t.surface)
        .child(titlebar)
        .child(
            row()
                .min_h(0.0)
                .grow(1.0)
                .w_full()
                .child(sidebar(s, t))
                .child(body.grow(1.0).min_w(0.0).h_full()),
        );
    if let Some(overlay) = match s.modal {
        "action-editor" | "action-presets" | "action-import" | "action-export" => {
            Some(actions::dialog(s, t))
        }
        "transfer-settings" | "transfer-detail" | "transfer-peer" | "transfer-preview" => {
            Some(transfer::dialog(s, t))
        }
        "file-rename" | "file-create" | "file-jobs" | "file-devices" => Some(files::dialog(s, t)),
        "privacy-apps" | "mcp-create" | "mcp-config" | "connect" | "file-qr" | "web-policy" => {
            Some(settings::dialog(s, t))
        }
        "automation-editor"
        | "automation-check"
        | "automation-templates"
        | "automation-workday" => Some(automations::dialog(s, t)),
        "input-profile" | "input-portal" | "input-display" | "input-peer" => {
            Some(input::dialog(s, t))
        }
        _ => None,
    } {
        root = root.child(overlay);
    }
    if let Some(confirmation) = &s.confirm {
        let accept = s.tr("确认");
        let cancel = s.tr("取消");
        let action = Rc::clone(&confirmation.action);
        root = root.child(modal(
            t,
            &confirmation.title,
            col()
                .gap(16.0)
                .child(copy(t, &confirmation.description))
                .child(
                    row()
                        .justify_end()
                        .gap(8.0)
                        .child(button(t, cancel, Button::Secondary, |s| {
                            s.confirm = None;
                        }))
                        .child(button(t, accept, Button::Primary, move |s| {
                            s.confirm = None;
                            action(s);
                        })),
                ),
            |s| {
                s.confirm = None;
            },
        ));
    }
    if let Some((message, error)) = &s.toast {
        root = root.child(toast(t, message, *error));
    }
    root
}

fn titlebar(s: &State, t: Theme, maximized: bool) -> El {
    let mut leading = row()
        .w(t.sidebar_width)
        .h_full()
        .center_y()
        .gap(8.0)
        .pl(15.0)
        .fill(t.sidebar)
        .child(
            el().w(1.0)
                .h_full()
                .fill(t.border)
                .absolute(t.sidebar_width - 1.0, 0.0),
        );
    let mut controls = row().w_full().h(37.0).justify_end().center_y();
    if !cfg!(target_os = "macos") {
        leading = leading
            .child(logo(16.0))
            .child(label_text("ArcRelay", 12.0, 650.0, t.secondary));
        for (symbol, label) in [
            ("Minus", "最小化"),
            (
                if maximized { "CopySimple" } else { "Square" },
                if maximized {
                    "还原窗口"
                } else {
                    "最大化窗口"
                },
            ),
            ("X", "关闭窗口"),
        ] {
            let label = s.tr(label);
            controls = controls.child(
                row()
                    .size(46.0, 37.0)
                    .center_y()
                    .justify_center()
                    .hover(if symbol == "X" {
                        t.danger.alpha(0.7)
                    } else {
                        t.hover
                    })
                    .role("button")
                    .label(label)
                    .on_press(move |s: &mut State, tx: &mut Tx| match symbol {
                        "X" => s.host.hide(),
                        "Minus" => tx.minimize(),
                        _ => tx.toggle_maximized(),
                    })
                    .child(icon(symbol, 16.0, t.secondary, false)),
            );
        }
    }
    row()
        .w_full()
        .min_h(38.0)
        .h(38.0)
        .window_drag()
        .child(leading)
        .child(col().grow(1.0).h_full().child(controls).child(line(t)))
}

fn sidebar(s: &State, t: Theme) -> El {
    let mut nav = col().gap(6.0);
    for (page, label, symbol) in Page::NAV {
        let active = s.page == page;
        let color = if active { t.accent_text } else { t.muted };
        let translated = s.tr(label);
        let mut item = row()
            .key(format!("nav-{symbol}"))
            .h(if t.short {
                44.0
            } else if t.compact {
                48.0
            } else {
                50.0
            })
            .w_full()
            .gap(10.0)
            .center_y()
            .radius(12.0)
            .px(12.0)
            .hover(t.hover)
            .role("button")
            .label(translated.clone())
            .tab_index(0)
            .on_press(move |s: &mut State| s.navigate(page))
            .child(icon(symbol, 21.0, color, active))
            .child(
                label_text(
                    translated,
                    if t.compact { 15.0 } else { 16.0 },
                    if active { 620.0 } else { 400.0 },
                    color,
                )
                .grow(1.0)
                .min_w(0.0),
            );
        if active {
            item = item.fill(t.accent_soft);
        }
        let count = s.desktop["unreadNotificationCount"].as_u64().unwrap_or(0);
        if page == Page::Notifications && count > 0 {
            item = item.child(chip(t, count.to_string()));
        }
        if (page == Page::Settings && s.desktop["pendingPairing"].is_object())
            || (page == Page::Privacy && flag(&s.desktop["privacy"], "active"))
        {
            item = item.child(dot(t.accent));
        }
        nav = nav.child(item);
    }
    let online = flag(&s.desktop, "serverRunning");
    let count = list(&s.desktop["connectedDevices"]).len();
    let status = s.tr(if online {
        "服务运行中"
    } else {
        "服务已停止"
    });
    let connected = if s.tr("设置") == "Settings" {
        format!("Connected: {count}")
    } else {
        s.tr("{count} 台设备已连接")
            .replace("{count}", &count.to_string())
    };
    let mut footer = col().gap(12.0).child(line(t)).child(
        row()
            .center_y()
            .gap(10.0)
            .px(12.0)
            .pt(12.0)
            .child(dot(if online { t.success } else { t.muted }))
            .child(label_text(status, 14.0, 440.0, t.secondary)),
    );
    for module in list(s.datum("modules"))
        .iter()
        .filter(|entry| entry["state"] == "unavailable")
    {
        footer = footer.child(copy(
            t,
            s.tr(if module["name"] == "print" {
                "打印服务暂不可用"
            } else {
                "文件传输正在重试"
            }),
        ));
    }
    col()
        .w(t.sidebar_width)
        .h_full()
        .min_h(0.0)
        .fill(t.sidebar)
        .px(16.0)
        .pt(if t.short { 12.0 } else { 14.0 })
        .pb(if t.short { 14.0 } else { 18.0 })
        .child(
            row()
                .h(36.0)
                .px(12.0)
                .center_y()
                .gap(11.0)
                .child(logo(24.0))
                .child(label_text("ArcRelay", 18.0, 680.0, t.text)),
        )
        .child(el().h(if t.short {
            18.0
        } else if t.compact {
            22.0
        } else {
            24.0
        }))
        .child(nav)
        .child(el().grow(1.0))
        .child(
            footer.child(
                row()
                    .h(32.0)
                    .center_y()
                    .gap(10.0)
                    .px(10.0)
                    .radius(8.0)
                    .hover(t.hover)
                    .label(connected.clone())
                    .role("button")
                    .tab_index(0)
                    .on_press(|s: &mut State| {
                        s.settings_tab = "connection";
                        s.navigate(Page::Settings);
                    })
                    .child(icon("DesktopTower", 17.0, t.secondary, false))
                    .child(label_text(connected, 14.0, 440.0, t.secondary)),
            ),
        )
        .child(
            el().w(1.0)
                .h_full()
                .fill(t.border)
                .absolute(t.sidebar_width - 1.0, 0.0),
        )
}
