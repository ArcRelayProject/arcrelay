mod actions;
#[cfg(test)]
pub(crate) use actions::fixture;
mod automations;
mod calibration;
mod files;
mod focused;
mod gesture_debug;
mod icons;
mod input;
mod settings;
mod transfer;
mod transitions;
mod ui;

use crate::{Host, Product};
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
    turn: std::cell::RefCell<Option<transitions::Turn>>,
    mirror: transitions::Mirror,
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
    automation_refresh: automations::Refresh,
    input_draft: Value,
    preview_generation: u64,
    gesture_debug: gesture_debug::GestureDebug,
    calibration: calibration::Calibration,
    dialog_value: Value,
    modal: &'static str,
    confirm: Option<Confirmation>,
    toast: Option<(String, Feedback)>,
    success_generation: u64,
    sound_preview: settings::sounds::Preview,
    open: bool,
    transfer_sync: transfer::SyncState,
    transfer_files: Vec<Value>,
    transfer_requests: Vec<String>,
    transfer_peer: String,
    transfer_detail: String,
    transfer_sending: bool,
    transfer_undo: Option<transfer::DraftUndo>,
    transfer_inspection_generation: u64,
    transfer_inspecting: usize,
    file_peer: String,
    file_share: String,
    file_path: String,
    file_selection: Vec<String>,
    file_history: Vec<String>,
    file_history_index: usize,
    file_generation: u64,
    file_view_revision: u64,
    file_page_waiting: bool,
    file_page_failed: bool,
    file_search_due: Option<std::time::Instant>,
    file_visible: std::ops::Range<usize>,
    file_thumbnail_jobs: std::collections::BTreeSet<String>,
    file_thumbnail_generation: u64,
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
        if self.host.product == Product::Suite {
            self.call("modules", "get_runtime_modules", Value::Null);
        }
        if !self.destination(&payload) {
            self.refresh();
        }
        if self.page == Page::Automations
            && self.modal == "automation-editor"
            && self.datum("automation-section") == 1
        {
            automations::criteria::resume(self);
        }
        self.call("navigation", "take_pending_tray_navigation", Value::Null);
        if self.host.product != Product::Suite {
            return;
        }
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
        if self.page == Page::Automations {
            automations::criteria::leave(self);
            self.host.input_timer(None);
        }
        if self.page == Page::Input {
            self.leave_input();
        }
        if self.page == Page::Files {
            self.leave_file_browser();
        }
        if self.page == Page::Transfer {
            self.discard_transfer_undo();
        }
        self.data.remove("shortcut-capture");
        self.data.remove("mcp-config");
        if self.modal == "mcp-config" {
            self.modal = "";
        }
        *self.turn.get_mut() = None;
        self.mirror.reset();
        self.open = false;
    }

    fn destination(&mut self, payload: &Value) -> bool {
        let where_to = payload
            .as_str()
            .or_else(|| payload.get("page").and_then(Value::as_str));
        if self.host.product != Product::Suite {
            return self.product_destination(where_to);
        }
        match where_to {
            Some("settings:about") => self.show_preferences("general"),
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
                self.navigate_files(payload.get("peerId").and_then(Value::as_str));
            }
            Some(key) if key.starts_with("files:") => {
                self.navigate_files(Some(&key["files:".len()..]));
            }
            _ => return false,
        }
        true
    }

    fn navigate_files(&mut self, peer: Option<&str>) {
        self.navigate(Page::Files);
        let Some(peer) = peer.map(str::to_owned) else {
            return;
        };
        if self.page == Page::Files {
            self.open_file_peer(peer);
        } else if let Some(confirm) = self.confirm.as_mut() {
            let leave = confirm.action.clone();
            confirm.action = Rc::new(move |s| {
                leave(s);
                if s.page == Page::Files {
                    s.open_file_peer(peer.clone());
                }
            });
        }
    }

    fn navigate(&mut self, page: Page) {
        if !self.can_open(page) {
            return;
        }
        if self.page == Page::Input && page != self.page && self.input_draft.is_object() {
            self.ask(
                self.tr("放弃未保存的更改？"),
                self.tr("离开后，尚未保存的更改将丢失。"),
                move |s| {
                    s.reset_workspace();
                    s.navigate(page);
                },
            );
            return;
        }
        if self.page == Page::Automations
            && page != self.page
            && (matches!(self.modal, "automation-editor" | "automation-check")
                || self.datum("automation-action-editor").is_object()
                || flag(&self.dialog_value, "fromEditor")
                || flag(self.datum("automation-trial"), "fromEditor"))
        {
            self.request_automation_leave(page);
            return;
        }
        if page != self.page {
            *self.turn.get_mut() = (self.open && self.datum("settings").is_object())
                .then(|| transitions::Turn::between(self.page, page));
            if self.page == Page::Printers {
                self.call("quiet", "observe_print_jobs", json!({"enabled":false}));
            }
            if self.page == Page::Actions {
                self.call("quiet", "observe_action_output", json!({"actionId":null}));
            }
            if self.page == Page::Files {
                self.leave_file_browser();
            }
            if self.page == Page::Transfer {
                self.discard_transfer_undo();
            }
            if self.page == Page::Automations {
                automations::criteria::leave(self);
                self.host.input_timer(None);
            }
            if self.page == Page::Input {
                self.leave_input();
            }
            self.confirm = None;
            self.modal = "";
            self.data.remove("shortcut-capture");
            self.data.remove("preference-choice");
            self.data.remove("input-menu");
            self.data.remove("layout-menu");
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
            Page::Transfer => self.request_transfers(),
            Page::Files => {
                self.call("file-state", "get_remote_file_state", Value::Null);
                self.call("file-transfers", "list_remote_file_transfers", Value::Null);
                self.call("system-folders", "list_system_folders", Value::Null);
            }
            Page::Printers => {
                self.call("printer:initial", "get_printer_sharing_state", Value::Null);
                self.call("print-jobs", "get_print_job_activity", Value::Null);
                self.call("quiet", "observe_print_jobs", json!({"enabled":true}));
            }
            Page::Input => {
                if !self.input_active() {
                    return;
                }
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
        let kind = if error {
            Feedback::Error
        } else {
            self.success_generation = self.success_generation.wrapping_add(1);
            Feedback::Success(self.success_generation)
        };
        self.toast = Some((message.into(), kind));
    }

    fn inform(&mut self, message: impl Into<String>) {
        self.toast = Some((message.into(), Feedback::Info));
    }

    pub(crate) fn poll(&mut self, dt: f64, tx: &mut Tx) -> bool {
        if !self.open {
            return false;
        }
        let due = match self.page {
            Page::Transfer => self.transfer_undo.as_ref().map(|undo| undo.expires),
            Page::Files => self.file_search_due,
            _ => return self.poll_sound_mute(dt, tx),
        };
        let Some(due) = due else {
            return false;
        };
        let now = std::time::Instant::now();
        if now < due {
            tx.wake_after_key(rune::WakeKey::new(2), due - now);
            return false;
        }
        if self.page == Page::Files {
            self.cancel_file_search();
            self.read_directory(None);
        } else {
            self.discard_transfer_undo();
        }
        true
    }

    pub fn event(&mut self, name: &str, payload: Value) -> bool {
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
                let body = str_at(&payload, "body");
                if flag(&payload, "error") {
                    self.feedback(body, true);
                } else {
                    self.inform(body);
                }
            }
            "transfer-state" => {
                if num(&payload, "revision") < num(self.datum("transfers"), "revision") {
                    return false;
                }
                self.apply_transfers(payload);
                return self.open && self.page == Page::Transfer;
            }
            "transfer-progress" => return self.transfer_progress(payload),
            "open-transfer-request" if self.host.product == Product::Suite => {
                self.navigate(Page::Transfer);
                let id = payload
                    .as_str()
                    .unwrap_or_else(|| str_at(&payload, "transferId"))
                    .to_owned();
                if !id.is_empty() {
                    self.open_transfer_task(&id);
                }
            }
            "open-system-share-request" if self.host.product == Product::Suite => {
                self.stage_system_share(payload)
            }
            "print-job-activity" => self.apply_print_jobs(payload),
            "print-job-activity-error" if self.page == Page::Printers => {
                self.feedback(str_at(&payload, "message"), true)
            }
            "automation-configuration" if self.page == Page::Automations => {
                self.refresh_automations();
                return false;
            }
            "automation-activity" if self.page == Page::Automations => {
                self.refresh_activities(false);
                return false;
            }
            "action-output" if payload["actionId"] == self.selected_action => {
                self.store("action-output", payload)
            }
            "arc-input-state" if self.open && self.page == Page::Input => {
                self.accept_input(payload)
            }
            "input-metrics" => {
                self.store("input-metrics", payload);
                return self.open && self.page == Page::Input;
            }
            "gaze-state" if self.open && self.page == Page::Input && self.input_tab == "gaze" => {
                self.gaze_status(payload)
            }
            "gaze-calibration-cancel" if payload == self.calibration.session => {
                self.cancel_calibration()
            }
            "tick" if self.open && self.page == Page::Automations => {
                automations::criteria::tick(self)
            }
            "tick" if self.open && self.page == Page::Input && self.input_tab == "gaze" => {
                self.calibration_tick()
            }
            "tick" if self.open && self.page == Page::Input && self.input_tab == "gestures" => {
                self.debug_event("tick", payload);
                return false;
            }
            "gaze-preview" if self.open && self.page == Page::Input && self.input_tab == "gaze" => {
                self.store("gaze-preview", payload)
            }
            "remote-file-transfer" if self.open && self.page == Page::Files => {
                self.remote_transfer_event(payload)
            }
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
            _ => return false,
        }
        true
    }

    pub(crate) fn reply_changed(&mut self, tag: String, result: Result<Value, String>) -> bool {
        if let Some(key) = tag.strip_prefix("automation-list:") {
            return self.automation_list_reply(key, result)
                && self.open
                && self.page == Page::Automations;
        }
        if tag == "quiet" {
            return false;
        }
        let redraw = self.open
            && !(tag.starts_with("file-thumb:") && !self.file_thumbnail_jobs.contains(&tag));
        self.apply_reply(tag, result);
        redraw
    }

    pub fn reply(&mut self, tag: String, result: Result<Value, String>) {
        self.reply_changed(tag, result);
    }

    fn apply_reply(&mut self, tag: String, result: Result<Value, String>) {
        if tag == "manual-update" {
            self.data.remove("checking-update");
        }
        if tag == "install_app_update" && result.is_err() {
            self.data.remove("update-progress");
        }
        if matches!(tag.as_str(), "activities" | "automation-history:refresh") {
            return self.activities_reply(&tag, result);
        }
        if tag == "transfers" {
            return self.transfer_snapshot_reply(result);
        }
        if let Some(id) = tag.strip_prefix("sound-preview:") {
            return self.sound_preview_reply(id, result);
        }
        if tag.starts_with("automation-criteria:") {
            return automations::criteria::reply(self, &tag, result);
        }
        if tag.starts_with("automation-preflight:") {
            if self.modal == "automation-check"
                && self.datum("automation-preflight") == tag.as_str()
            {
                self.data.remove("automation-preflight");
                match result {
                    Ok(value) => self.store("automation-issues", value),
                    Err(error) => self.feedback(error, true),
                }
            }
            return;
        }
        if tag.starts_with("automation-history:") {
            return automations::history::reply(self, &tag, result);
        }
        if tag.starts_with("automation-change:") {
            return self.automation_change_reply(&tag, result);
        }
        if tag.starts_with("capture:") {
            return settings::capture::reply(self, &tag, result);
        }
        if tag.starts_with("sharing:") {
            return settings::sharing::reply(self, &tag, result);
        }
        if tag.starts_with("printer:") {
            return self.printer_reply(&tag, result);
        }
        if tag.starts_with("notification:") {
            return self.notification_reply(&tag, result);
        }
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
            self.transfer_automatic_done(key, result);
            return;
        }
        if let Some(id) = tag.strip_prefix("transfer-retry:") {
            return self.transfer_retry_reply(id, result);
        }
        if let Some(id) = tag.strip_prefix("transfer-retried:") {
            return self.transfer_retried_reply(id, result);
        }
        if tag.starts_with("transfer-inspected:") {
            return self.transfer_inspection_reply(&tag, result);
        }
        if tag.starts_with("file-thumb:") {
            return self.file_thumbnail_reply(tag, result);
        }
        if tag.starts_with("file-tree:") {
            return self.file_tree_reply(&tag, result);
        }
        if tag.starts_with("file-directory:") {
            return match result {
                Ok(value) => self.file_reply(&tag, value),
                Err(error) => self.file_directory_failed(&tag, error),
            };
        }
        let value = match result {
            Ok(value) => value,
            Err(error) => {
                if matches!(tag.as_str(), "automation-run" | "automation-run-editor") {
                    if self.modal == "automation-trial" {
                        return self.fail_trial(error);
                    }
                    self.complete_trial();
                }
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
            "manual-update" => {
                if !value["update"].is_object() && value["source"] != "microsoftStore" {
                    self.inform(
                        self.tr("当前已是最新版本")
                            .replace("ArcRelay", self.host.product.name()),
                    );
                }
                self.store("update", value);
            }
            "desktop" => self.apply_desktop(value),
            "settings" => self.apply_settings(value),
            "navigation" => {
                self.destination(&value);
            }
            "pending-transfer" if !value.is_null() => {
                self.event("open-transfer-request", value);
            }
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
                if !self.return_to_automation(true) {
                    self.modal = "";
                }
            }
            "print-jobs" => self.apply_print_jobs(value),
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
            "automation-run" | "automation-run-editor" => {
                let trial = self.datum("automation-trial");
                let detached = flag(trial, "submitting") && self.modal != "automation-trial";
                let definition_id = str_at(&trial["definition"], "id").to_owned();
                self.complete_trial();
                if self.page == Page::Automations
                    && !detached
                    && matches!(self.modal, "" | "automation-trial")
                {
                    self.modal = "";
                    self.open_history(&definition_id, value.as_str().unwrap_or_default());
                    self.dialog_value["fromEditor"] = json!(tag == "automation-run-editor");
                }
            }
            "installed-apps" => {
                self.store("installed-apps", value);
                self.fill_meeting_apps();
                self.data.remove("meeting-discovery");
            }
            "automation-template-action" => self.apply_desktop(value),
            tag if tag.starts_with("automation-path:") => {
                if let Some(path) = value.as_str() {
                    self.field(&tag["automation-path:".len()..], path);
                }
            }
            "file-state" => self.apply_file_state(value),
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
            "refresh-transfers" => self.request_transfers(),
            "refreshed-devices" => self.apply_transfers(value),
            "transfer-picked" => self.inspect_transfer_files(value),
            "transfer-sent" => {
                self.transfer_sending = false;
                self.transfer_detail.clear();
                self.finish_manual_transfer(&value);
                self.request_transfers();
            }
            "transfer-resolved" => {
                self.modal = "";
                self.request_transfers();
            }
            "sound-defaults" => {
                self.apply_settings(value);
                self.patch(settings::sounds::notification_defaults());
            }
            "privacy" => self.desktop["privacy"] = value,
            "get_input_runtime_snapshot" | "input" => self.accept_input(value),
            "edge-test" => {
                let hit = !list(&value["portalIds"]).is_empty();
                let name = str_at(
                    &self.input_config()["layout"]["displays"][str_at(&value, "displayId")],
                    "name",
                );
                let hint = if hit {
                    self.tr("边缘测试成功，已进入 {part0}")
                        .replace("{part0}", name)
                } else {
                    self.tr("未检测到可用跨屏通道")
                };
                self.feedback(hint, !hit);
                self.store("edge-test", value);
            }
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
                    self.accept_input(value);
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
            "mcp-config"
                if !self.open || self.page != Page::Settings || self.settings_tab != "agent" => {}
            "mcp-config" => {
                self.modal = "mcp-config";
                self.store("mcp-config", value);
            }
            tag if tag.starts_with("file-shares:") => self.file_reply(tag, value),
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
            if self.modal == "automation-trial" {
                self.cancel_trial();
                return true;
            }
            if self.automation_back() {
                return true;
            }
            if settings::capture::escape(self) {
                return true;
            }
            if self.modal.starts_with("sharing-") {
                settings::sharing::dismiss(self);
                return true;
            }
            if !self.modal.is_empty() {
                self.data.remove("mcp-config");
                self.modal = "";
                return true;
            }
            for key in [
                "automation-menu",
                "preference-choice",
                "input-menu",
                "layout-menu",
                "input-selection",
            ] {
                if self
                    .data
                    .remove(key)
                    .is_some_and(|v| v != false && !v.is_null())
                {
                    return true;
                }
            }
        }
        if event.is_command('k') && self.modal.is_empty() && self.confirm.is_none() {
            tx.focus(
                match self.page {
                    Page::Actions => "action-search",
                    Page::Notifications => "notification-search",
                    Page::Automations if self.dialog_value["automationsPage"] == "activity" => {
                        "automation-history-search"
                    }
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
    let dark = match str_at(s.datum("settings"), "theme") {
        "dark" => true,
        "light" => false,
        _ => cx.env().system_dark,
    };
    let t = Theme::new(dark, width, height);
    let reduced = cx.is_reduced_motion();
    let body = match s.page {
        Page::Actions => actions::view(s, t),
        Page::Notifications => actions::notifications(s, t),
        Page::Automations => automations::view(s, t),
        Page::Privacy => settings::privacy(s, t),
        Page::Transfer => transfer::view(s, t),
        Page::Files => files::view(s, t),
        Page::Printers => files::printers(s, t),
        Page::Input if !s.input_active() => focused::owner(s, t, Product::Input),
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
                .child(transitions::page(s, t, body, reduced)),
        );
    if let Some(overlay) = match s.modal {
        "action-editor" | "action-presets" | "action-import" | "action-export" => {
            Some(actions::dialog(s, t))
        }
        "transfer-settings" | "transfer-detail" | "transfer-peer" | "transfer-preview" => {
            Some(transfer::dialog(s, t))
        }
        "file-rename" | "file-create" | "file-jobs" | "file-devices" | "file-upload"
        | "file-system" | "file-sort" | "file-more" => Some(files::dialog(s, t)),
        "clipboard-sensitive" => Some(settings::capture::dialog(s, t)),
        tag if tag.starts_with("sharing-") => Some(settings::sharing::dialog(s, t)),
        "privacy-apps" | "mcp-create" | "mcp-config" | "connect" => Some(settings::dialog(s, t)),
        "automation-editor" => automations::criteria::calibration(s, t),
        "automation-trial" | "automation-workday" => Some(automations::dialog(s, t)),
        "input-ports" | "input-add" | "input-profile" | "input-portal" | "input-display"
        | "input-peer" => Some(input::dialog(s, t)),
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
    if let Some((message, kind)) = &s.toast {
        root = root.child(toast(t, message, *kind, &s.tr("关闭")));
    }
    if s.open && s.datum("settings").is_object() {
        s.mirror
            .apply(root, dark, t, reduced || cx.system_reduced_transparency())
    } else {
        root
    }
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
        leading = leading.child(logo(16.0)).child(label_text(
            s.host.product.name(),
            12.0,
            650.0,
            t.secondary,
        ));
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
    if s.host.product != Product::Suite {
        return focused::sidebar(s, t);
    }
    let height = if t.short {
        44.
    } else if t.compact {
        48.
    } else {
        50.
    };
    let gap = 6.;
    let mut nav = col()
        .gap(gap)
        .child(transitions::selection(t, s.page, height, gap));
    for (page, label, symbol) in Page::NAV {
        let active = s.page == page;
        let color = if active { t.accent_text } else { t.muted };
        let translated = s.tr(label);
        let mut item = row()
            .key(format!("nav-{symbol}"))
            .h(height)
            .w_full()
            .gap(10.0)
            .center_y()
            .radius(12.0)
            .px(12.0)
            .hover(t.accent.alpha(if active { 0.028 } else { 0.05 }))
            .press(t.accent.alpha(0.09))
            .focus_ring(1.5, 2., t.accent)
            .role("button")
            .label(translated.clone())
            .tab_index(0)
            .on_press(move |s: &mut State| s.navigate(page))
            .child(
                icon(symbol, 21.0, color, active)
                    .scale(if active { 1.06 } else { 1. })
                    .scale_motion(rune::Spring::new(0.26, 0.32)),
            )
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
        let count = s.desktop["unreadNotificationCount"].as_u64().unwrap_or(0);
        if page == Page::Notifications && count > 0 {
            let label = if count > 99 {
                "99+".to_owned()
            } else {
                count.to_string()
            };
            item = item.child(
                row()
                    .min_w(21.0)
                    .h(21.0)
                    .px(5.0)
                    .center_y()
                    .justify_center()
                    .radius(10.5)
                    .fill(t.accent)
                    .child(label_text(
                        label,
                        12.0,
                        650.0,
                        rune::hex("#ffffff").unwrap(),
                    )),
            );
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
                .child(crate::motion::brand(logo(24.0)))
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
