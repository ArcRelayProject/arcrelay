use super::*;
use crate::motion::{self, MotionExt};
use std::time::{Duration, Instant};

const MAX_DRAFT_FILES: usize = 256;

pub(super) struct DraftUndo {
    files: Vec<Value>,
    requests: Vec<String>,
    peer: String,
    pub(super) expires: Instant,
}

#[derive(Default)]
pub(super) struct SyncState {
    // A queried snapshot can include progress newer than the last broadcast
    // baseline. It covers all earlier baselines, even after more deltas arrive.
    covered: u64,
    fetching: bool,
    refresh_pending: bool,
    missed: Option<u64>,
}

impl State {
    pub(super) fn request_transfers(&mut self) {
        if self.transfer_sync.fetching {
            // An explicit refresh (e.g. a new send) may be newer than the
            // in-flight reply, even without a progress event.
            self.transfer_sync.refresh_pending = true;
        } else {
            self.transfer_sync.fetching = true;
            self.call("transfers", "get_transfer_state", Value::Null);
        }
    }

    fn recover_transfers(&mut self, revision: u64) {
        if self.transfer_sync.fetching {
            let missed = self.transfer_sync.missed.get_or_insert(revision);
            *missed = (*missed).max(revision);
        } else {
            self.request_transfers();
        }
    }

    pub(super) fn transfer_snapshot_reply(&mut self, result: Result<Value, String>) {
        self.transfer_sync.fetching = false;
        let missed = self.transfer_sync.missed.take();
        let pending = std::mem::take(&mut self.transfer_sync.refresh_pending);
        let success = result.is_ok();
        match result {
            Ok(value) => self.apply_transfers(value),
            Err(error) => self.feedback(error, true),
        }
        // A second gap may have arrived after the host took its snapshot.
        if pending
            || (success
                && self.open
                && self.page == Page::Transfer
                && missed.is_some_and(|r| r > num(self.datum("transfers"), "revision")))
        {
            self.request_transfers();
        }
    }

    pub(super) fn apply_transfers(&mut self, snapshot: Value) {
        let revision = num(&snapshot, "revision");
        if revision >= num(self.datum("transfers"), "revision") {
            self.transfer_sync.covered = revision;
            let mut peers = list(self.datum("known-transfer-peers")).to_vec();
            for peer in list(&snapshot["peers"]) {
                if let Some(previous) = peers.iter_mut().find(|item| item["id"] == peer["id"]) {
                    *previous = peer.clone();
                } else {
                    peers.push(peer.clone());
                }
            }
            self.store("known-transfer-peers", json!(peers));
            self.store("transfers", snapshot);
            self.try_automatic_transfer();
        }
    }

    pub(super) fn transfer_progress(&mut self, progress: Value) -> bool {
        if !self.open || self.page != Page::Transfer {
            return false;
        }
        let revision = num(&progress, "revision");
        let current = num(self.datum("transfers"), "revision");
        if revision <= current {
            return false;
        }
        // A progress message carries only dirty files. Never skip a missing
        // revision, including one emitted for a different transfer.
        if revision != current + 1 || num(&progress, "baseRevision") > self.transfer_sync.covered {
            self.recover_transfers(revision);
            return false;
        }
        let Some(snapshot) = self.data.get_mut("transfers") else {
            self.recover_transfers(revision);
            return false;
        };
        let Some(transfer) = snapshot["transfers"].as_array_mut().and_then(|entries| {
            entries
                .iter_mut()
                .find(|entry| entry["id"] == progress["transferId"])
        }) else {
            self.recover_transfers(revision);
            return false;
        };
        for key in [
            "completedBytes",
            "speedBytesPerSecond",
            "remainingSeconds",
            "updatedAtMs",
        ] {
            transfer[key] = progress[key].clone();
        }
        if let Some(files) = transfer["files"].as_array_mut() {
            for file in files {
                if let Some(update) = list(&progress["files"])
                    .iter()
                    .find(|entry| entry["id"] == file["id"])
                {
                    file["completedBytes"] = update["completedBytes"].clone();
                }
            }
        }
        snapshot["revision"] = json!(revision);
        true
    }

    pub(super) fn inspect_transfer_files(&mut self, paths: Value) {
        let paths = list(&paths);
        if paths.is_empty() {
            return;
        }
        if paths.len() > MAX_DRAFT_FILES {
            self.feedback(self.tr("最多可添加 256 个文件"), true);
            return;
        }
        self.transfer_inspecting += 1;
        self.call(
            format!("transfer-inspected:{}", self.transfer_inspection_generation),
            "inspect_transfer_files",
            json!({"paths":paths}),
        );
    }

    pub(super) fn transfer_inspection_reply(&mut self, tag: &str, result: Result<Value, String>) {
        if tag
            .split_once(':')
            .and_then(|(_, generation)| generation.parse().ok())
            != Some(self.transfer_inspection_generation)
        {
            return;
        }
        self.transfer_inspecting = self.transfer_inspecting.saturating_sub(1);
        match result {
            Ok(files) => self.append_transfer_files(files),
            Err(error) => self.feedback(error, true),
        }
    }

    fn append_transfer_files(&mut self, files: Value) {
        let incoming = list(&files);
        if let Some(merged) = merge_transfer_files(&self.transfer_files, incoming) {
            let added = merged.len().saturating_sub(self.transfer_files.len());
            self.transfer_files = merged;
            if added > 0 {
                self.transfer_notice(
                    self.tr("已添加 {count} 个文件，尚未发送")
                        .replace("{count}", &added.to_string()),
                );
            }
        } else {
            self.feedback(self.tr("最多可添加 256 个文件"), true);
        }
        self.try_automatic_transfer();
    }

    pub(super) fn stage_system_share(&mut self, request: Value) {
        if !request.is_object()
            || self
                .transfer_requests
                .iter()
                .any(|key| key == str_at(&request, "id"))
            || self.transfer_undo.as_ref().is_some_and(|undo| {
                undo.requests
                    .iter()
                    .any(|key| key == str_at(&request, "id"))
            })
        {
            return;
        }
        self.navigate(Page::Transfer);
        let target = str_at(&request, "targetPeerId");
        let paths: Vec<_> = list(&request["items"])
            .iter()
            .filter_map(|item| item["path"].as_str())
            .collect();
        if paths.is_empty() {
            return;
        }
        if !target.is_empty() {
            self.transfer_peer = target.to_owned();
        }
        let key = id(&request);
        self.transfer_requests.push(key.clone());
        self.inspect_transfer_files(json!(paths));
        self.store(format!("system-share:{key}"), request);
    }

    fn try_automatic_transfer(&mut self) {
        if self.transfer_sending
            || self.transfer_inspecting != 0
            || self.page != Page::Transfer
            || !self.open
        {
            return;
        }
        for key in &self.transfer_requests {
            let request = self.datum(&format!("system-share:{key}"));
            let target = str_at(request, "targetPeerId");
            if target.is_empty()
                || request["source"] == "tray"
                || !self.datum(&format!("transfer-auto-failed:{key}")).is_null()
                || !list(&self.datum("transfers")["peers"])
                    .iter()
                    .any(|peer| peer["id"] == target)
            {
                continue;
            }
            let pending = list(&self.datum("transfers")["transfers"])
                .iter()
                .any(|item| {
                    item["direction"] == "sending"
                        && item["peerId"] == target
                        && matches!(
                            str_at(item, "status"),
                            "preparing"
                                | "awaitingApproval"
                                | "connecting"
                                | "transferring"
                                | "paused"
                        )
                });
            if pending {
                continue;
            }
            let paths: Vec<_> = list(&request["items"])
                .iter()
                .filter_map(|item| item["path"].as_str())
                .collect();
            if paths.is_empty()
                || paths.iter().any(|path| {
                    !self
                        .transfer_files
                        .iter()
                        .any(|file| file["path"] == *path && file["error"].is_null())
                })
            {
                continue;
            }
            let args = json!({"peerId":target,"paths":paths,"requestIds":[key]});
            self.transfer_sending = true;
            self.call(
                format!("transfer-auto:{key}"),
                "send_system_share_transfer",
                args,
            );
            break;
        }
    }

    pub(super) fn transfer_automatic_done(&mut self, key: &str, result: Result<Value, String>) {
        self.transfer_sending = false;
        let transfer_id = match result {
            Ok(id) => id,
            Err(error) => {
                self.store(format!("transfer-auto-failed:{key}"), Value::Bool(true));
                self.feedback(error, true);
                return;
            }
        };
        let consumed = self
            .data
            .remove(&format!("system-share:{key}"))
            .unwrap_or(Value::Null);
        self.transfer_requests.retain(|request| request != key);
        let paths = list(&consumed["items"])
            .iter()
            .filter_map(|item| item["path"].as_str())
            .collect::<Vec<_>>();
        self.remember_transfer_batch(&transfer_id, str_at(&consumed, "targetPeerId"), &paths);
        self.remove_submitted_files(&paths);
        self.request_transfers();
    }

    pub(super) fn finish_manual_transfer(&mut self, transfer_id: &Value) {
        let sent = self
            .data
            .remove("manual-transfer-batch")
            .unwrap_or(Value::Null);
        for key in list(&sent["requestIds"]).iter().filter_map(Value::as_str) {
            self.data.remove(&format!("system-share:{key}"));
            self.data.remove(&format!("transfer-auto-failed:{key}"));
            self.transfer_requests.retain(|request| request != key);
        }
        let paths = list(&sent["paths"])
            .iter()
            .filter_map(Value::as_str)
            .collect::<Vec<_>>();
        self.remember_transfer_batch(transfer_id, str_at(&sent, "peerId"), &paths);
        self.remove_submitted_files(&paths);
    }

    fn remember_transfer_batch(&mut self, transfer_id: &Value, peer_id: &str, paths: &[&str]) {
        if let Some(id) = transfer_id.as_str() {
            let files: Vec<_> = paths
                .iter()
                .filter_map(|path| {
                    self.transfer_files
                        .iter()
                        .find(|file| file["path"] == *path)
                })
                .collect();
            if !files.is_empty() && files.len() == paths.len() {
                self.save_transfer_batch(id, json!({"peerId":peer_id,"paths":paths,"files":files}));
            }
        }
    }

    fn save_transfer_batch(&mut self, id: &str, batch: Value) {
        let mut batch_ids = list(self.datum("transfer-batch-ids")).to_vec();
        batch_ids.retain(|existing| existing != id);
        if batch_ids.len() >= 64
            && let Some(old) = batch_ids.remove(0).as_str()
        {
            self.data.remove(&format!("transfer-batch:{old}"));
        }
        batch_ids.push(json!(id));
        self.store("transfer-batch-ids", json!(batch_ids));
        self.store(format!("transfer-batch:{id}"), batch);
    }

    fn target_available(&self, peer_id: &str) -> bool {
        let snapshot = self.datum("transfers");
        list(&snapshot["peers"])
            .iter()
            .any(|peer| peer["id"] == peer_id)
            && !list(&snapshot["transfers"]).iter().any(|task| {
                task["peerId"] == peer_id && task["direction"] == "sending" && active_transfer(task)
            })
    }

    fn retry_transfer(&mut self, id: &str) {
        if self.transfer_sending {
            return;
        }
        let batch = self.datum(&format!("transfer-batch:{id}"));
        if batch.is_null() || !self.target_available(str_at(batch, "peerId")) {
            self.feedback(self.tr("原接收设备不在线，不会改发其他设备"), true);
            return;
        }
        let args = json!({"paths":batch["paths"]});
        self.transfer_sending = true;
        self.call(
            format!("transfer-retry:{id}"),
            "inspect_transfer_files",
            args,
        );
    }

    pub(super) fn transfer_retry_reply(&mut self, id: &str, result: Result<Value, String>) {
        let checked = match result {
            Ok(value) => value,
            Err(error) => {
                self.transfer_sending = false;
                self.feedback(error, true);
                return;
            }
        };
        let batch = self.datum(&format!("transfer-batch:{id}"));
        if !same_transfer_sources(list(&batch["files"]), list(&checked)) {
            self.transfer_sending = false;
            self.feedback(self.tr("文件已发生变化，请重新添加文件"), true);
            return;
        }
        if !self.target_available(str_at(batch, "peerId")) {
            self.transfer_sending = false;
            self.feedback(self.tr("原接收设备不在线，不会改发其他设备"), true);
            return;
        }
        self.call(
            format!("transfer-retried:{id}"),
            "send_transfer",
            json!({"peerId":batch["peerId"],"paths":batch["paths"]}),
        );
    }

    pub(super) fn transfer_retried_reply(&mut self, id: &str, result: Result<Value, String>) {
        self.transfer_sending = false;
        match result {
            Ok(value) => {
                if let Some(next) = value.as_str() {
                    self.save_transfer_batch(
                        next,
                        self.datum(&format!("transfer-batch:{id}")).clone(),
                    );
                }
                self.modal = "";
                self.request_transfers();
            }
            Err(error) => self.feedback(error, true),
        }
    }

    fn restore_transfer(&mut self, id: &str) {
        let paths = self.datum(&format!("transfer-batch:{id}"))["paths"].clone();
        self.inspect_transfer_files(paths);
        self.modal = "";
        self.transfer_notice(self.tr("文件仅添加到此处，点击设备后才会发送。"));
    }

    pub(super) fn open_transfer_task(&mut self, id: &str) {
        self.transfer_detail = id.to_owned();
        self.store("transfer-incoming-automatic", Value::Bool(false));
        self.modal = "transfer-detail";
    }

    fn toggle_transfer_peer_policy(&mut self, peer_id: String, automatic: bool) {
        let apply = move |s: &mut State| {
            s.call(
                "refresh-transfers",
                "set_transfer_receive_policy",
                json!({"peerId":peer_id,"automatic":!automatic}),
            );
        };
        if automatic {
            apply(self);
        } else {
            self.ask(
                self.tr("仅对此设备开启"),
                self.tr("开启后，来自此设备的文件会自动保存到本机，无需逐次确认。"),
                apply,
            );
        }
    }

    fn remove_submitted_files(&mut self, paths: &[&str]) {
        let preserved = self
            .transfer_requests
            .iter()
            .flat_map(|key| {
                list(&self.datum(&format!("system-share:{key}"))["items"])
                    .iter()
                    .filter_map(|item| item["path"].as_str())
            })
            .map(str::to_owned)
            .collect::<Vec<_>>();
        self.transfer_files.retain(|file| {
            let path = str_at(file, "path");
            preserved.iter().any(|entry| entry == path) || !paths.contains(&path)
        });
    }

    fn transfer_notice(&mut self, message: String) {
        self.store("transfer-draft-notice", json!(message));
    }

    fn forget_transfer_request(&mut self, key: &str) {
        self.data.remove(&format!("system-share:{key}"));
        self.data.remove(&format!("transfer-auto-failed:{key}"));
        self.call(
            "quiet",
            "discard_system_share_request",
            json!({"requestId":key}),
        );
    }

    fn remove_transfer_file(&mut self, path: &str) {
        if self.transfer_sending {
            return;
        }
        self.transfer_files.retain(|file| file["path"] != path);
        let unrepresented: Vec<_> = self
            .transfer_requests
            .iter()
            .filter(|key| {
                !list(&self.datum(&format!("system-share:{key}"))["items"])
                    .iter()
                    .any(|item| {
                        self.transfer_files
                            .iter()
                            .any(|file| file["path"] == item["path"])
                    })
            })
            .cloned()
            .collect();
        for key in &unrepresented {
            self.forget_transfer_request(key);
        }
        self.transfer_requests
            .retain(|key| !unrepresented.contains(key));
        if self.transfer_requests.is_empty() {
            self.transfer_peer.clear();
        }
    }

    pub(super) fn discard_transfer_undo(&mut self) {
        let Some(undo) = self.transfer_undo.take() else {
            return;
        };
        for request in undo.requests {
            self.forget_transfer_request(&request);
        }
    }

    pub(super) fn transfer_undo_tick(&mut self) {
        if self
            .transfer_undo
            .as_ref()
            .is_some_and(|undo| Instant::now() >= undo.expires)
        {
            self.discard_transfer_undo();
        }
    }

    fn undo_transfer_clear(&mut self) {
        self.transfer_undo_tick();
        let Some(undo) = &self.transfer_undo else {
            return;
        };
        let Some(merged) = merge_transfer_files(&self.transfer_files, &undo.files) else {
            self.feedback(self.tr("最多可添加 256 个文件"), true);
            return;
        };
        let Some(undo) = self.transfer_undo.take() else {
            return;
        };
        self.transfer_files = merged;
        self.transfer_requests.extend(undo.requests);
        if self.transfer_peer.is_empty() {
            self.transfer_peer = undo.peer;
        }
        self.transfer_notice(self.tr("已恢复待发送文件"));
    }

    fn send_files(&mut self, key: String) {
        if self.transfer_sending || self.transfer_inspecting != 0 || self.transfer_files.is_empty()
        {
            return;
        }
        if !self.target_available(&key) {
            self.feedback(self.tr("原接收设备不在线，不会改发其他设备"), true);
            return;
        }
        if self
            .transfer_files
            .iter()
            .any(|file| file["error"].is_string())
        {
            self.feedback(self.tr("文件无法读取"), true);
            return;
        }
        let paths: Vec<_> = self
            .transfer_files
            .iter()
            .filter_map(|item| item["path"].as_str())
            .collect();
        let requests = self
            .transfer_requests
            .iter()
            .filter(|key| {
                list(&self.datum(&format!("system-share:{key}"))["items"])
                    .iter()
                    .any(|item| paths.contains(&str_at(item, "path")))
            })
            .collect::<Vec<_>>();
        let args = json!({"peerId":key,"paths":paths,"requestIds":requests});
        let share = !requests.is_empty();
        self.transfer_sending = true;
        self.store("manual-transfer-batch", args.clone());
        if share {
            self.call("transfer-sent", "send_system_share_transfer", args);
        } else {
            self.call(
                "transfer-sent",
                "send_transfer",
                json!({"peerId":args["peerId"],"paths":args["paths"]}),
            );
        }
    }

    fn clear_transfer_files(&mut self) {
        if self.transfer_sending || self.transfer_files.is_empty() {
            return;
        }
        self.discard_transfer_undo();
        self.transfer_inspection_generation = self.transfer_inspection_generation.wrapping_add(1);
        self.transfer_inspecting = 0;
        self.transfer_undo = Some(DraftUndo {
            files: std::mem::take(&mut self.transfer_files),
            requests: std::mem::take(&mut self.transfer_requests),
            peer: std::mem::take(&mut self.transfer_peer),
            expires: Instant::now() + Duration::from_secs(8),
        });
        self.data.remove("transfer-expanded");
        self.transfer_notice(self.tr("已清空待发送列表，本地文件未删除"));
    }
}

fn merge_transfer_files(existing: &[Value], incoming: &[Value]) -> Option<Vec<Value>> {
    let mut files = existing.to_vec();
    for entry in incoming {
        if !files.iter().any(|previous| {
            previous["path"] == entry["path"]
                || (entry["canonicalPath"].is_string()
                    && previous["canonicalPath"] == entry["canonicalPath"])
        }) {
            if files.len() >= MAX_DRAFT_FILES {
                return None;
            }
            files.push(entry.clone());
        }
    }
    Some(files)
}

fn active_transfer(task: &Value) -> bool {
    matches!(
        str_at(task, "status"),
        "preparing" | "awaitingApproval" | "connecting" | "transferring" | "paused"
    )
}

fn recoverable_transfer(task: &Value) -> bool {
    task["direction"] == "sending"
        && matches!(str_at(task, "status"), "failed" | "cancelled" | "rejected")
}

fn same_transfer_sources(saved: &[Value], checked: &[Value]) -> bool {
    !saved.is_empty()
        && saved.len() == checked.len()
        && saved.iter().all(|file| {
            checked.iter().any(|entry| {
                entry["error"].is_null()
                    && ["path", "canonicalPath", "size", "modifiedAtMs"]
                        .iter()
                        .all(|key| file[key] == entry[key])
            })
        })
}

fn status(s: &State, task: &Value) -> String {
    s.tr(match str_at(task, "status") {
        "preparing" => "正在准备",
        "awaitingApproval" => "等待确认",
        "connecting" => "正在连接",
        "transferring" => "传输中",
        "paused" => "已暂停",
        "completed" => "已完成",
        "rejected" => "已拒绝",
        "cancelled" => "已取消",
        "failed" => "传输失败",
        _ => "等待中",
    })
}

// Bend the two strokes through a flat bar as the upload arrow becomes a
// drop arrow. Keep the shaft and tray still to anchor the change of direction.
fn drop_arrow(t: Theme, dragging: bool) -> El {
    let head = [-1., 1.].map(|side| {
        let angle = side * std::f32::consts::FRAC_PI_4;
        el().absolute(9. + 2.8 * side, 5.)
            .size(9., 2.)
            .radius(1.)
            .fill(t.accent)
            .offset(0., if dragging { 8. } else { 0. })
            .rotate(if dragging { -angle } else { angle })
            .motion(rune::Spring::new(0.23, 0.08))
            .reflow_motion(rune::Anim::INSTANT)
    });
    el().size(27., 27.)
        .inert()
        .child(
            el().absolute(12.5, 2.)
                .size(2., 16.)
                .radius(1.)
                .fill(t.accent),
        )
        .children(head)
        .child(
            el().absolute(2.5, 16.)
                .size(22., 9.)
                .radius(3.)
                .border_sides([0., 2., 2., 2.], t.accent),
        )
}

// Fan the two back sheets without resizing the drop target or moving its label.
fn drop_stack(t: Theme, dragging: bool) -> El {
    let sheet = |side: f32| {
        el().absolute(18.0, 7.0)
            .size(34.0, 38.0)
            .radius(8.0)
            .fill(t.accent_soft)
            .border(1.0, t.accent.alpha(0.32))
            .offset(side * if dragging { 18.0 } else { 12.0 }, 0.0)
            .rotate(side * if dragging { 0.32 } else { 0.18 })
            .motion(rune::Spring::new(0.27, 0.15))
            .reflow_motion(rune::Anim::INSTANT)
    };
    row()
        .size(70.0, 52.0)
        .center()
        .group_scale(1.06)
        .group_press_scale(0.94)
        .child(sheet(-1.0))
        .child(sheet(1.0))
        .child(
            row()
                .size(40.0, 44.0)
                .center()
                .radius(10.0)
                .fill(t.raised)
                .border(1.0, t.accent.alpha(0.5))
                .shadow(2.0, 6.0, t.accent.alpha(0.14))
                .child(drop_arrow(t, dragging)),
        )
}

pub(super) fn view(s: &State, t: Theme) -> El {
    let snapshot = s.datum("transfers");
    let online_devices = list(&snapshot["peers"]);
    let known = s.datum("known-transfer-peers");
    let devices = if known.is_array() {
        list(known)
    } else {
        online_devices
    };
    let tasks = list(&snapshot["transfers"]);
    let incoming = tasks
        .iter()
        .filter(|task| task["direction"] == "receiving" && task["status"] == "awaitingApproval");
    let discoverable = flag(snapshot, "discoverable");
    let visible_label = s.tr(if discoverable {
        "本机可被发现"
    } else {
        "本机不可被发现"
    });
    let visibility = if discoverable { t.success } else { t.muted };
    let controls = row()
        .center_y()
        .gap(16.0)
        .child(
            row()
                .h(42.0)
                .px(13.0)
                .center_y()
                .gap(7.0)
                .radius(10.0)
                .fill(visibility.alpha(0.10))
                .border(1.0, visibility.alpha(0.36))
                .hover(visibility.alpha(0.18))
                .jelly()
                .tint_motion()
                .label(visible_label.clone())
                .role("switch")
                .checked(discoverable)
                .focus_ring(1.5, 2., t.accent)
                .on_press(move |s: &mut State| s.patch(json!({"nearbyDiscoverable":!discoverable})))
                .child(dot(visibility))
                .child(label_text(visible_label, 12.0, 480.0, visibility)),
        )
        .child(
            button_icon(t, s.tr("接收设置"), Button::Secondary, "Gear", |s| {
                s.modal = "transfer-settings"
            })
            .h(44.0)
            .px(15.0),
        );
    let mut body = col().w_full().gap(20.0);
    for task in incoming {
        let transfer_id = id(task);
        let cancel_id = transfer_id.clone();
        body = body.child(
            card(t).fill(t.accent_soft).child(item_row(
                t,
                str_at(task, "peerName"),
                s.tr("请求接收 {count} 个文件")
                    .replace("{count}", &list(&task["files"]).len().to_string()),
                row()
                    .gap(7.0)
                    .center_y()
                    .child(button(t, s.tr("查看请求"), Button::Outline, move |s| {
                        s.open_transfer_task(&transfer_id)
                    }))
                    .child(icon_button(t, s.tr("取消传输"), "X", move |s| {
                        s.call(
                            "transfer-resolved",
                            "cancel_transfer",
                            json!({"transferId":cancel_id}),
                        )
                    })),
            )),
        );
    }
    let size = s.transfer_files.iter().map(|item| num(item, "size")).sum();
    let preparing = s.transfer_inspecting != 0;
    let caption = if preparing {
        s.tr("计算中…")
    } else if s.transfer_files.is_empty() {
        s.tr("尚未添加文件")
    } else {
        format!(
            "{} · {}",
            s.tr("{count} 个文件")
                .replace("{count}", &s.transfer_files.len().to_string()),
            bytes(size)
        )
    };
    let dragging = s.datum("transfer-dragging").as_bool().unwrap_or(false);
    let mut draft = card(t)
        .key("transfer-draft")
        .radius(12.0)
        .border(1.0, t.strong_border)
        .clip_rounded(12.0)
        .child(if dragging {
            motion::rim(2.0, 12.0, t.accent.alpha(0.35), t.accent, t.accent_soft)
                .key("transfer-drop-rim")
        } else {
            el().absolute(0.0, 0.0)
        })
        .child(
            row()
                .w_full()
                .h(59.0)
                .center_y()
                .gap(14.0)
                .px(20.0)
                .child(heading(t, s.tr("待发送"), 16.0))
                .child(
                    label_text(caption, 12.0, 400.0, t.muted)
                        .grow(1.0)
                        .min_w(0.0),
                )
                .child(if s.transfer_files.is_empty() {
                    el()
                } else {
                    button(t, s.tr("清空"), Button::Quiet, State::clear_transfer_files)
                        .disabled(s.transfer_sending)
                })
                .child(
                    button_icon(t, s.tr("添加文件"), Button::Outline, "Plus", |s| {
                        s.call("transfer-picked", "pick_transfer_files", Value::Null)
                    })
                    .h(38.0)
                    .px(15.0)
                    .disabled(s.transfer_sending),
                ),
        );
    if s.transfer_files.is_empty() {
        let drop = col()
            .w_full()
            .items_center()
            .justify_center()
            .gap(12.0)
            .min_h(208.0)
            .radius(9.0)
            .border(1.0, t.strong_border)
            .hover(t.accent_soft)
            .hover_border(t.accent.alpha(0.48))
            .hover_group()
            .press_group()
            .label(s.tr("添加文件"))
            .role("button")
            .on_press(|s: &mut State| s.call("transfer-picked", "pick_transfer_files", Value::Null))
            .child(drop_stack(t, dragging))
            .child(label_text(
                s.tr(if dragging {
                    "松开以添加文件"
                } else {
                    "拖放文件到这里"
                }),
                17.0,
                650.0,
                if dragging { t.accent_text } else { t.text },
            ))
            .child(label_text(
                s.tr(if dragging {
                    "将追加到待发送列表，不会立即发送。"
                } else {
                    "或点击“添加文件”选择文件"
                }),
                12.0,
                400.0,
                t.muted,
            ));
        draft = draft.child(col().w_full().px(12.0).pb(12.0).child(drop));
    } else {
        let expanded = s.datum("transfer-expanded").as_bool().unwrap_or(false);
        let shown = if expanded { s.transfer_files.len() } else { 4 };
        for file in s.transfer_files.iter().take(shown) {
            let path = str_at(file, "path").to_owned();
            let label = s.tr("移除");
            let remove = icon_button(t, label, "X", move |s| s.remove_transfer_file(&path))
                .disabled(s.transfer_sending);
            let thumbnail =
                if let Some(preview) = data_image(str_at(file, "thumbnailDataUrl"), [45.0, 42.0]) {
                    let file = file.clone();
                    preview
                        .jelly()
                        .role("button")
                        .label(str_at(&file, "name").to_owned())
                        .on_press(move |s: &mut State| {
                            s.dialog_value = file.clone();
                            s.modal = "transfer-preview";
                        })
                } else {
                    icon("FileText", 23.0, t.accent, false)
                };
            let size = bytes(num(file, "size"));
            draft = draft.child(line(t)).child(
                row()
                    .center_y()
                    .gap(12.0)
                    .px(13.0)
                    .child(thumbnail)
                    .child(item_row(
                        t,
                        str_at(file, "name"),
                        str_at(file, "error"),
                        row()
                            .gap(11.0)
                            .center_y()
                            .child(copy(t, size))
                            .child(remove),
                    )),
            );
        }
        if s.transfer_files.len() > 4 {
            let label = if expanded {
                s.tr("收起文件清单")
            } else {
                s.tr("展开其余 {count} 个文件")
                    .replace("{count}", &(s.transfer_files.len() - 4).to_string())
            };
            draft = draft.child(row().w_full().justify_center().child(button_icon(
                t,
                label,
                Button::Quiet,
                if expanded { "CaretUp" } else { "CaretDown" },
                move |s| s.store("transfer-expanded", Value::Bool(!expanded)),
            )));
        }
        draft = draft.child(
            col().px(12.0).py(8.0).child(
                row()
                    .w_full()
                    .min_h(46.0)
                    .px(10.0)
                    .gap(11.0)
                    .center_y()
                    .radius(7.0)
                    .border(1.0, t.strong_border)
                    .hover(t.hover)
                    .hover_border(t.accent.alpha(0.48))
                    .role("button")
                    .label(s.tr("继续拖入文件"))
                    .on_press(|s: &mut State| {
                        s.call("transfer-picked", "pick_transfer_files", Value::Null)
                    })
                    .disabled(s.transfer_sending)
                    .child(icon("Plus", 17.0, t.accent, false))
                    .child(label_text(
                        s.tr(if dragging {
                            "松开以添加文件"
                        } else {
                            "继续拖入文件"
                        }),
                        12.0,
                        550.0,
                        t.accent_text,
                    ))
                    .child(copy(t, s.tr("文件仅添加到此处，点击设备后才会发送。"))),
            ),
        );
    }
    draft = draft
        .on_drop_files(|s: &mut State, paths, _| {
            s.data.remove("transfer-dragging");
            let paths: Vec<_> = paths.iter().filter_map(|path| path.to_str()).collect();
            s.inspect_transfer_files(json!(paths));
        })
        .on_drop_hover(|s: &mut State, over, _| s.store("transfer-dragging", Value::Bool(over)));
    body = body.child(draft);
    if !s.transfer_files.is_empty()
        && list(&snapshot["peers"])
            .iter()
            .any(|peer| peer["id"] == s.transfer_peer)
    {
        let name = devices
            .iter()
            .find(|device| device["id"] == s.transfer_peer)
            .map_or(s.transfer_peer.as_str(), |device| str_at(device, "name"));
        let tray = s.transfer_requests.iter().any(|id| {
            let request = s.datum(&format!("system-share:{id}"));
            request["source"] == "tray" && request["targetPeerId"] == s.transfer_peer
        });
        if tray {
            body = body.child(copy(
                t,
                s.tr("托盘指定接收设备：{name}。点击设备确认发送；离线时不会自动改发。")
                    .replace("{name}", name),
            ));
        }
    }
    let notice = s.datum("transfer-draft-notice").as_str().unwrap_or("");
    if !notice.is_empty() || s.transfer_undo.is_some() {
        body = body.child(
            row()
                .w_full()
                .min_h(38.0)
                .px(12.0)
                .gap(12.0)
                .center_y()
                .radius(8.0)
                .fill(t.accent_soft)
                .key("transfer-draft-notice")
                .sheet_in()
                .role("status")
                .child(copy(t, notice).grow(1.0))
                .child(if s.transfer_undo.is_some() {
                    button(
                        t,
                        s.tr("撤销清空"),
                        Button::Quiet,
                        State::undo_transfer_clear,
                    )
                } else {
                    el()
                }),
        );
    }
    let mut peers = col().w_full().gap(8.0).child(
        row()
            .w_full()
            .center_y()
            .gap(12.0)
            .child(heading(t, s.tr("发送到"), 16.0))
            .child(
                copy(
                    t,
                    s.tr("{count} 台设备可用")
                        .replace("{count}", &online_devices.len().to_string()),
                )
                .grow(1.0),
            )
            .child(button_icon(
                t,
                s.tr("刷新"),
                Button::Quiet,
                "ArrowClockwise",
                |s| s.call("refreshed-devices", "refresh_transfer_devices", Value::Null),
            )),
    );
    if devices.is_empty() {
        peers = peers.child(
            card(t).radius(12.0).border(1.0, t.strong_border).child(
                empty(
                    t,
                    "DesktopTower",
                    s.tr("暂未发现附近设备"),
                    s.tr("确保设备连接在同一局域网内并已打开 ArcRelay。"),
                )
                .h(138.0),
            ),
        );
    } else {
        let mut recipients = card(t).radius(12.0).border(1.0, t.strong_border);
        for (index, device) in devices.iter().enumerate() {
            if index > 0 {
                recipients = recipients.child(line(t));
            }
            let key = id(device);
            let show_key = key.clone();
            let selected = s.transfer_peer == key;
            let online = online_devices.iter().any(|peer| peer["id"] == key);
            let name = str_at(device, "name");
            let available = s.target_available(&key);
            let send_label = if !online {
                s.tr("设备已离线")
            } else if !available {
                s.tr("传输进行中")
            } else if preparing {
                s.tr("读取中…")
            } else if s.transfer_files.is_empty() {
                s.tr("请先添加文件")
            } else if s
                .transfer_files
                .iter()
                .any(|file| file["error"].is_string())
            {
                s.tr("请检查文件")
            } else if s.transfer_sending {
                s.tr("提交中…")
            } else {
                s.tr("发送 {count} 个文件")
                    .replace("{count}", &s.transfer_files.len().to_string())
            };
            let subtitle = if online {
                format!(
                    "{} · {}",
                    str_at(device, "platform"),
                    str_at(device, "address")
                )
            } else {
                s.tr("离线")
            };
            recipients = recipients.child(
                row()
                    .key(format!("recipient-{key}"))
                    .w_full()
                    .h(78.0)
                    .px(20.0)
                    .gap(18.0)
                    .center_y()
                    .fill(if selected { t.accent_soft } else { t.raised })
                    .tint_motion()
                    .child(icon("DesktopTower", 27.0, t.secondary, false))
                    .child(
                        col()
                            .min_w(0.0)
                            .grow(1.0)
                            .gap(4.0)
                            .child(strong(t, name).max_lines(1))
                            .child(copy(t, subtitle).max_lines(1)),
                    )
                    .child(chip(
                        t,
                        s.tr(if flag(device, "paired") {
                            "已配对"
                        } else {
                            "未配对"
                        }),
                    ))
                    .child(
                        button_icon(t, send_label, Button::Outline, "PaperPlaneTilt", move |s| {
                            s.send_files(key.clone())
                        })
                        .min_w(124.0)
                        .disabled(
                            s.transfer_files.is_empty()
                                || preparing
                                || s.transfer_sending
                                || !available
                                || s.transfer_files
                                    .iter()
                                    .any(|file| file["error"].is_string()),
                        ),
                    )
                    .child(
                        icon_button(t, s.tr("设备详情"), "Info", move |s| {
                            s.store("transfer-inspected-peer", json!(show_key));
                            s.modal = "transfer-peer";
                        })
                        .border(1.0, t.strong_border),
                    ),
            );
        }
        peers = peers.child(recipients);
    }
    peers = peers.child(
        row()
            .center_y()
            .gap(7.0)
            .child(icon("Info", 15.0, t.muted, false))
            .child(label_text(
                s.tr(if s.transfer_files.is_empty() {
                    "先添加文件，再选择接收设备。"
                } else {
                    "请确认接收设备名称，点击后开始发送。"
                }),
                11.0,
                400.0,
                t.muted,
            ))
            .child(el().w(9.0))
            .child(icon("Shield", 15.0, t.muted, false))
            .child(label_text(s.tr("端到端加密传输"), 11.0, 400.0, t.muted)),
    );
    body = body.child(peers);
    let mut history = card(t).clip_rounded(0.0);
    if tasks.is_empty() {
        history = history.child(
            col()
                .min_h(62.0)
                .justify_center()
                .items_center()
                .child(copy(t, s.tr("暂无传输记录"))),
        );
    }
    for task in tasks {
        history = history.child(transfer_task_row(s, t, task)).child(line(t));
    }
    let active = tasks.iter().any(active_transfer);
    body = body.child(section(
        t,
        s.tr(if active {
            "传输任务"
        } else {
            "传输记录"
        }),
        history,
    ));
    col()
        .min_w(0.0)
        .min_h(0.0)
        .child(
            header(
                t,
                s.tr("附近传输"),
                s.tr("添加文件后，选择一台设备发送。"),
                controls,
            )
            .px(t.page_padding)
            .h(if t.short { 92.0 } else { 106.0 }),
        )
        .child(
            scroller(
                col()
                    .w_full()
                    .px(t.page_padding)
                    .pt(10.0)
                    .pb(30.0)
                    .child(body),
            )
            .grow(1.0),
        )
}

fn transfer_task_row(s: &State, t: Theme, task: &Value) -> El {
    let key = id(task);
    let files = list(&task["files"]);
    let name = if files.len() == 1 {
        str_at(&files[0], "name").to_owned()
    } else {
        s.tr("{count} 个文件")
            .replace("{count}", &files.len().to_string())
    };
    let peer = s
        .tr(if task["direction"] == "sending" {
            "发送至 {name}"
        } else {
            "接收自 {name}"
        })
        .replace("{name}", str_at(task, "peerName"));
    let size = bytes(num(task, "totalBytes"));
    let extra = if task["status"] == "awaitingApproval" && task["direction"] == "sending" {
        s.tr("对方确认后才会开始传输")
    } else {
        str_at(task, "errorMessage").to_owned()
    };
    let caption = if extra.is_empty() {
        size.clone()
    } else {
        format!("{size} · {extra}")
    };
    let progress = num(task, "completedBytes") as f32 / num(task, "totalBytes").max(1) as f32;
    let progress = progress.clamp(0.0, 1.0);
    let mut details = col()
        .grow(1.0)
        .min_w(0.0)
        .gap(4.0)
        .child(strong(t, format!("{name} · {peer}")).max_lines(1))
        .child(copy(t, caption).max_lines(1));
    if matches!(str_at(task, "status"), "transferring" | "paused") {
        let speed = num(task, "speedBytesPerSecond");
        let caption = format!(
            "{:.0}% · {} / {size}{}",
            progress * 100.0,
            bytes(num(task, "completedBytes")),
            if speed == 0 || task["status"] == "paused" {
                String::new()
            } else {
                format!(" · {}/s", bytes(speed))
            }
        );
        details = details
            .child(
                row()
                    .w_full()
                    .h(5.0)
                    .clip_rounded(3.0)
                    .fill(t.border)
                    .child(
                        el().w_frac(progress)
                            .h_full()
                            .fill(if task["status"] == "paused" {
                                t.muted
                            } else {
                                t.accent
                            })
                            .progress_motion(),
                    ),
            )
            .child(label_text(caption, 11.0, 450.0, t.muted));
    }
    let mut actions = row().gap(4.0).center_y();
    let commands: &[(&str, &str, &str)] = match str_at(task, "status") {
        "paused" => &[
            ("继续", "Play", "resume_transfer"),
            ("取消传输", "X", "cancel_transfer"),
        ],
        "transferring" => &[
            ("暂停", "", "pause_transfer"),
            ("取消传输", "X", "cancel_transfer"),
        ],
        "preparing" | "awaitingApproval" | "connecting" => &[("取消传输", "X", "cancel_transfer")],
        _ => &[],
    };
    for &(label, symbol, command) in commands {
        let id = key.clone();
        let run = move |s: &mut State| {
            s.call("transfer-resolved", command, json!({"transferId":id}));
        };
        actions = actions.child(if symbol.is_empty() {
            button(t, s.tr(label), Button::Quiet, run)
        } else {
            icon_button(t, s.tr(label), symbol, run)
        });
    }
    if recoverable_transfer(task) && !s.datum(&format!("transfer-batch:{key}")).is_null() {
        let id = key.clone();
        actions = actions.child(
            button(t, s.tr("重试"), Button::Outline, move |s| {
                s.retry_transfer(&id)
            })
            .disabled(s.transfer_sending || !s.target_available(str_at(task, "peerId"))),
        );
    }
    let row_key = format!("transfer-task-{key}");
    actions = actions.child(button(t, s.tr("查看"), Button::Quiet, move |s| {
        s.open_transfer_task(&key)
    }));
    let (tone, symbol) = match str_at(task, "status") {
        "completed" => (t.success, "CheckCircle"),
        "failed" | "rejected" => (t.danger, "WarningCircle"),
        _ => (t.secondary, ""),
    };
    let visual = files
        .first()
        .and_then(|file| data_image(str_at(file, "thumbnailDataUrl"), [42.0, 42.0]))
        .unwrap_or_else(|| {
            row()
                .size(42.0, 42.0)
                .center_y()
                .justify_center()
                .radius(8.0)
                .fill(t.accent_soft)
                .child(icon("FileText", 23.0, t.accent, false))
        });
    row()
        .key(row_key)
        .w_full()
        .min_h(72.0)
        .px(16.0)
        .py(10.0)
        .gap(12.0)
        .center_y()
        .child(visual)
        .child(details)
        .child(
            row()
                .gap(5.0)
                .center_y()
                .child(if symbol.is_empty() {
                    el()
                } else {
                    icon(symbol, 18.0, tone, true)
                })
                .child(label_text(status(s, task), 12.0, 560.0, tone)),
        )
        .child(actions)
}

pub(super) fn dialog(s: &State, t: Theme) -> El {
    let snapshot = s.datum("transfers");
    let mut body = col().gap(12.0);
    let title = match s.modal {
        "transfer-preview" => {
            let item = &s.dialog_value;
            body = body
                .items_center()
                .child(
                    data_image(str_at(item, "thumbnailDataUrl"), [500.0, 340.0]).unwrap_or_else(el),
                )
                .child(copy(t, bytes(num(item, "size"))));
            str_at(item, "name").to_owned()
        }
        "transfer-settings" => {
            body = body
                .child(copy(
                    t,
                    s.tr("管理文件保存到本机的位置，以及接收确认方式。"),
                ))
                .child(section(
                    t,
                    s.tr("接收目录"),
                    card(t).child(item_row(
                        t,
                        str_at(snapshot, "receiveDirectory"),
                        "",
                        row()
                            .gap(8.0)
                            .child(button(t, s.tr("打开"), Button::Secondary, |s| {
                                s.retrieve("open_transfer_receive_directory")
                            }))
                            .child(button(t, s.tr("更改"), Button::Secondary, |s| {
                                s.call(
                                    "refresh-transfers",
                                    "choose_transfer_receive_directory",
                                    Value::Null,
                                )
                            })),
                    )),
                ))
                .child(copy(t, s.tr("只影响本机收到的文件，不是对方的保存位置。")))
                .child(section(
                    t,
                    s.tr("接收确认"),
                    col()
                        .gap(5.0)
                        .child(strong(t, s.tr("默认每次确认")))
                        .child(copy(
                            t,
                            s.tr("已配对不代表自动接收，可在设备详情中单独设置。"),
                        )),
                ));
            s.tr("本机接收设置")
        }
        "transfer-peer" => {
            if let Some(peer) = list(s.datum("known-transfer-peers"))
                .iter()
                .find(|peer| peer["id"] == *s.datum("transfer-inspected-peer"))
            {
                let peer_id = id(peer);
                let automatic = flag(peer, "automaticReceive");
                body = body
                    .child(strong(t, str_at(peer, "name")))
                    .child(copy(t, str_at(peer, "address")))
                    .child(
                        toggle_row(
                            t,
                            s.tr("自动接收"),
                            s.tr("已配对不代表自动接收，可在设备详情中单独设置。"),
                            automatic,
                            move |s| {
                                s.toggle_transfer_peer_policy(peer_id.clone(), automatic);
                            },
                        )
                        .disabled(!flag(peer, "paired")),
                    );
            }
            s.tr("设备详情")
        }
        _ => {
            if let Some(task) = list(&snapshot["transfers"])
                .iter()
                .find(|task| task["id"] == s.transfer_detail)
            {
                body = body
                    .child(strong(t, str_at(task, "peerName")))
                    .child(copy(t, status(s, task)));
                for file in list(&task["files"]) {
                    body = body.child(card(t).child(item_row(
                        t,
                        str_at(file, "name"),
                        "",
                        copy(t, bytes(num(file, "size"))),
                    )));
                }
                if let Some(error) = task["errorMessage"].as_str() {
                    body = body.child(copy(t, error));
                }
                let key = id(task);
                let mut controls = row().gap(8.0).justify_end();
                if task["status"] == "awaitingApproval" && task["direction"] == "receiving" {
                    let paired = list(&snapshot["peers"])
                        .iter()
                        .any(|peer| peer["id"] == task["peerId"] && flag(peer, "paired"));
                    body = body.child(section(
                        t,
                        s.tr("保存到本机"),
                        copy(t, str_at(snapshot, "receiveDirectory")),
                    ));
                    if paired {
                        let checked = s
                            .datum("transfer-incoming-automatic")
                            .as_bool()
                            .unwrap_or(false);
                        body = body.child(toggle_row(
                            t,
                            s.tr("以后自动接收来自此设备的文件"),
                            String::new(),
                            checked,
                            move |s| s.store("transfer-incoming-automatic", Value::Bool(!checked)),
                        ));
                    }
                    for (label, accepted, style) in [
                        ("拒绝", false, Button::Secondary),
                        ("接受", true, Button::Primary),
                    ] {
                        let transfer_id = key.clone();
                        controls=controls.child(button(t,s.tr(label),style,move |s|s.call("transfer-resolved","respond_transfer",json!({
                            "transferId":transfer_id,"accepted":accepted,"automaticReceive":accepted && paired && s.datum("transfer-incoming-automatic").as_bool().unwrap_or(false)
                        }))));
                    }
                } else {
                    let commands: &[(&str, &str)] = match str_at(task, "status") {
                        "paused" => &[("继续", "resume_transfer"), ("取消传输", "cancel_transfer")],
                        "transferring" => {
                            &[("暂停", "pause_transfer"), ("取消传输", "cancel_transfer")]
                        }
                        "preparing" | "connecting" | "awaitingApproval" => {
                            &[("取消传输", "cancel_transfer")]
                        }
                        _ => &[],
                    };
                    for &(label, command) in commands {
                        let transfer_id = key.clone();
                        controls =
                            controls.child(button(t, s.tr(label), Button::Secondary, move |s| {
                                s.call(
                                    "transfer-resolved",
                                    command,
                                    json!({"transferId":transfer_id}),
                                )
                            }));
                    }
                }
                if task["direction"] == "sending" {
                    body = body.child(copy(
                        t,
                        s.tr("本批文件和接收设备已固定，新添加的文件不会加入本次传输。"),
                    ));
                    let saved = !s.datum(&format!("transfer-batch:{key}")).is_null();
                    if recoverable_transfer(task) && saved {
                        let id = key.clone();
                        controls = controls.child(
                            button(
                                t,
                                s.tr("重试发送到此设备"),
                                Button::Primary,
                                move |s| s.retry_transfer(&id),
                            )
                            .disabled(
                                s.transfer_sending || !s.target_available(str_at(task, "peerId")),
                            ),
                        );
                    }
                    if !active_transfer(task) {
                        if saved {
                            let id = key.clone();
                            controls = controls.child(button(
                                t,
                                s.tr(if task["status"] == "completed" {
                                    "再次发送这些文件"
                                } else {
                                    "加入待发送，重新选择设备"
                                }),
                                Button::Secondary,
                                move |s| s.restore_transfer(&id),
                            ));
                        } else {
                            body = body.child(copy(t, s.tr("源文件记录不可用，请重新添加文件")));
                        }
                    }
                }
                body = body.child(controls);
            }
            s.tr(
                if list(&snapshot["transfers"]).iter().any(|task| {
                    task["id"] == s.transfer_detail
                        && task["direction"] == "receiving"
                        && task["status"] == "awaitingApproval"
                }) {
                    "接收请求"
                } else {
                    "传输详情"
                },
            )
        }
    };
    if s.modal == "transfer-preview" {
        modal(t, title, body, |s| s.modal = "")
    } else {
        drawer(t, title, body, |s| s.modal = "")
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn automatic_share_waits_for_its_device_and_preserves_unrelated_files() {
        let (send, receive) = std::sync::mpsc::channel();
        let host = Host {
            label: "main".to_owned(),
            requests: Some(send),
            ..Default::default()
        };
        let mut state = State {
            host,
            open: true,
            page: Page::Transfer,
            ..Default::default()
        };
        state.stage_system_share(json!({"id":"request","source":"commandLine","targetPeerId":"expected","items":[{"path":"/tmp/first"}]}));
        state.transfer_inspection_reply(
            "transfer-inspected:0",
            Ok(json!([{"path":"/tmp/first","error":null},{"path":"/tmp/other","error":null}])),
        );
        state.apply_transfers(json!({"revision":1,"peers":[{"id":"different"}],"transfers":[]}));
        assert!(receive.try_iter().all(|request|!matches!(request,crate::protocol::Request::Call{command,..} if command=="send_system_share_transfer")));
        state.apply_transfers(
            json!({"revision":2,"peers":[{"id":"expected"},{"id":"different"}],"transfers":[]}),
        );
        match receive.try_recv().unwrap() {
            crate::protocol::Request::Call {
                args, command, tag, ..
            } => {
                assert_eq!(command, "send_system_share_transfer");
                assert_eq!(tag, "transfer-auto:request");
                assert_eq!(
                    args,
                    json!({"peerId":"expected","paths":["/tmp/first"],"requestIds":["request"]})
                );
            }
            _ => panic!("expected an automatic share submission"),
        }
        state.reply("transfer-auto:request".to_owned(), Ok(json!("transfer-id")));
        assert_eq!(
            state.transfer_files,
            vec![json!({"path":"/tmp/other","error":null})]
        );
    }

    #[test]
    fn retry_revalidates_source_then_sends_only_to_original_peer() {
        let (send, receive) = std::sync::mpsc::channel();
        let mut state = State {
            host: Host {
                label: "main".to_owned(),
                requests: Some(send),
                ..Default::default()
            },
            ..Default::default()
        };
        let file = json!({"path":"/tmp/document","canonicalPath":"/tmp/document","size":12,"modifiedAtMs":2});
        state.save_transfer_batch(
            "initial",
            json!({"peerId":"original","paths":["/tmp/document"],"files":[file]}),
        );
        state.apply_transfers(json!({"revision":1,"peers":[{"id":"other"}],"transfers":[]}));
        state.retry_transfer("initial");
        assert!(receive.try_recv().is_err());
        state.apply_transfers(
            json!({"revision":2,"peers":[{"id":"other"},{"id":"original"}],"transfers":[]}),
        );
        state.retry_transfer("initial");
        assert!(
            matches!(receive.try_recv().unwrap(),crate::protocol::Request::Call {command,..} if command == "inspect_transfer_files")
        );
        let mut changed = file.clone();
        changed["modifiedAtMs"] = json!(3);
        state.transfer_retry_reply("initial", Ok(json!([changed])));
        assert!(receive.try_recv().is_err());
        assert!(!state.transfer_sending);
        state.retry_transfer("initial");
        receive.try_recv().unwrap();
        state.transfer_retry_reply("initial", Ok(json!([file])));
        assert!(
            matches!(receive.try_recv().unwrap(),crate::protocol::Request::Call {command,args,..}
            if command == "send_transfer" && args == json!({"peerId":"original","paths":["/tmp/document"]}))
        );
    }

    #[test]
    fn populated_draft_clear_and_undo_preserve_a_pending_system_share() {
        let (send, receive) = std::sync::mpsc::channel();
        let mut state = State {
            open: true,
            page: Page::Transfer,
            host: Host {
                label: "main".into(),
                requests: Some(send),
                ..Default::default()
            },
            ..Default::default()
        };
        state.store("settings", json!({"language":"zhCn","theme":"light"}));
        state.apply_transfers(json!({"revision":1,"discoverable":true,
            "peers":[{"id":"desk","name":"Studio Mac","platform":"macOS","paired":true}],
            "transfers":[{"id":"inbound","peerId":"desk","peerName":"Studio Mac","direction":"receiving",
                "status":"awaitingApproval","files":[{"name":"Design.pdf","size":21,"kind":"pdf"}],"totalBytes":21},
                {"id":"active","peerId":"desk","peerName":"Studio Mac","direction":"receiving",
                "status":"transferring","files":[{"name":"Video.mov","size":500000,"kind":"file"}],
                "totalBytes":500000,"completedBytes":125000,"speedBytesPerSecond":42000}]}));
        state.stage_system_share(json!({"id":"pending","source":"tray","targetPeerId":"desk",
            "items":[{"path":"/tmp/shared.pdf"}]}));
        let tag = receive
            .try_iter()
            .find_map(|req| match req {
                crate::protocol::Request::Call { command, tag, .. }
                    if command == "inspect_transfer_files" =>
                {
                    Some(tag)
                }
                _ => None,
            })
            .unwrap();
        state.reply(
            tag.clone(),
            Ok(json!([{"path":"/tmp/shared.pdf","name":"shared.pdf","kind":"pdf","size":7}])),
        );
        assert_eq!(state.transfer_files.len(), 1);
        let mut rt = rune::Runtime::new(
            state,
            super::super::view,
            (1180.0, 950.0),
            rune::Env {
                scale: 1.0,
                system_dark: false,
            },
        );
        rt.frame(0.0);
        rt.click_by_role("button", "清空");
        assert!(rt.state.transfer_files.is_empty());
        assert!(rt.state.transfer_requests.is_empty());
        assert!(receive.try_recv().is_err());
        rt.state
            .reply(tag, Ok(json!([{"path":"/tmp/late.pdf","name":"late.pdf"}])));
        assert!(rt.state.transfer_files.is_empty());
        rt.click_by_role("button", "撤销清空");
        assert_eq!(rt.state.transfer_files[0]["path"], "/tmp/shared.pdf");
        assert_eq!(rt.state.transfer_requests, vec!["pending"]);
        assert!(receive.try_recv().is_err());
        rt.click_by_role("button", "清空");
        rt.update(|s, tx| {
            assert!(!s.poll(0., tx));
            s.transfer_undo.as_mut().unwrap().expires = Instant::now();
            assert!(s.poll(0., tx));
            assert!(!s.poll(0., tx));
        });
        assert!(rt.state.transfer_undo.is_none());
        assert!(
            matches!(receive.try_recv().unwrap(),crate::protocol::Request::Call {command,args,..}
            if command == "discard_system_share_request" && args["requestId"] == "pending")
        );
    }

    fn progress_state() -> (State, std::sync::mpsc::Receiver<crate::protocol::Request>) {
        let (tx, rx) = std::sync::mpsc::channel();
        let mut state = State {
            open: true,
            page: Page::Transfer,
            ..Default::default()
        };
        state.host.requests = Some(tx);
        state.apply_transfers(json!({"revision":2,"transfers":[
            {"id":"a","files":[{"id":1},{"id":2}]},
            {"id":"b","files":[{"id":1}]}
        ]}));
        (state, rx)
    }

    #[test]
    fn drop_highlight_settles_without_intercepting_the_drop_or_sending() {
        for reduced in [false, true] {
            let (state, requests) = progress_state();
            let mut rt = rune::Runtime::new(
                state,
                super::super::view,
                (1180.0, 850.0),
                rune::Env::new(false, 1.0),
            );
            rt.set_system_reduced_motion(reduced);
            rt.frame(0.0);
            rt.frame(1.2);
            let center = rt.find("transfer-draft").expect("mounted drop target");
            let paths = vec!["/tmp/dragged.pdf".into()];
            rt.drag_files(paths.clone(), Some(center));
            rt.frame(1.0 / 60.0);
            assert!(rt.find("transfer-drop-rim").is_some());
            assert_eq!(rt.drop_hovered().as_deref(), Some("transfer-draft"));
            rt.frame(1.2);
            assert_eq!(rt.find("transfer-draft"), Some(center));
            assert!(!rt.animating());
            assert!(requests.try_recv().is_err());
            rt.drop_files(paths, Some(center));
            rt.frame(1.0 / 60.0);
            assert!(rt.find("transfer-drop-rim").is_none());
            assert!(matches!(
                requests.try_recv().unwrap(),
                crate::protocol::Request::Call {command, args, ..}
                    if command == "inspect_transfer_files" && args["paths"] == json!(["/tmp/dragged.pdf"])
            ));
            assert!(requests.try_recv().is_err());
        }
    }

    #[test]
    fn deltas_share_one_base_across_transfers_and_dirty_files_without_refetch() {
        let (mut state, requests) = progress_state();
        for revision in 3..=12 {
            let (task, file) = match revision % 3 {
                0 => ("a", 1),
                1 => ("a", 2),
                _ => ("b", 1),
            };
            let progress = json!({"revision":revision,"baseRevision":2,"transferId":task,
                "completedBytes":revision,"files":[{"id":file,"completedBytes":revision}]});
            assert!(state.event("transfer-progress", progress.clone()));
            assert!(!state.event("transfer-progress", progress));
        }
        state.apply_transfers(json!({"revision":7,"transfers":[]}));
        let snapshot = state.datum("transfers");
        assert_eq!(snapshot["revision"], 12);
        assert_eq!(snapshot["transfers"][0]["files"][0]["completedBytes"], 12);
        assert_eq!(snapshot["transfers"][0]["files"][1]["completedBytes"], 10);
        assert_eq!(snapshot["transfers"][1]["files"][0]["completedBytes"], 11);
        assert!(requests.try_recv().is_err());
    }

    #[test]
    fn gaps_have_one_inflight_recovery_and_recheck_progress_during_snapshot() {
        let (mut state, requests) = progress_state();
        let progress =
            |r| json!({"revision":r,"baseRevision":2,"transferId":"a","completedBytes":r});
        for revision in 4..=8 {
            assert!(!state.transfer_progress(progress(revision)));
        }
        assert_eq!(state.datum("transfers")["revision"], 2);
        let fetch = || {
            assert!(
                matches!(requests.try_recv(),Ok(crate::protocol::Request::Call{command, tag,..})
                if command=="get_transfer_state" && tag=="transfers")
            );
            assert!(requests.try_recv().is_err());
        };
        fetch();
        state.reply(
            "transfers".into(),
            Ok(json!({"revision":5,"transfers":[{"id":"a"}]})),
        );
        fetch();
        state.reply(
            "transfers".into(),
            Ok(json!({"revision":8,"transfers":[{"id":"a"}]})),
        );
        assert!(state.transfer_progress(progress(9)));
        assert!(requests.try_recv().is_err());
        assert!(!state.transfer_progress(progress(11)));
        fetch();
        state.reply("transfers".into(), Err("offline".into()));
        assert!(!state.transfer_progress(progress(12)));
        fetch();
        state.apply_transfers(json!({"revision":13,"transfers":[{"id":"a","status":"completed"}]}));
        state.reply(
            "transfers".into(),
            Ok(json!({"revision":12,"transfers":[]})),
        );
        assert_eq!(
            state.datum("transfers")["transfers"][0]["status"],
            "completed"
        );
        assert!(!state.transfer_progress(progress(12)));
        assert!(requests.try_recv().is_err());
    }

    #[test]
    fn progress_outside_transfer_page_does_not_invalidate_or_fetch() {
        let (mut state, requests) = progress_state();
        state.page = Page::Notifications;
        assert!(!state.event("transfer-progress", json!({"revision":10,"transferId":"a"})));
        assert!(!state.event("gaze-preview", json!({"imageDataUrl":"unused"})));
        assert!(!state.event("remote-file-transfer", json!({"id":"unrelated"})));
        assert!(!state.reply_changed("quiet".into(), Ok(Value::Null)));
        assert!(state.event("notification-count", json!(1)));
        assert!(requests.try_recv().is_err());
    }

    #[test]
    fn progress_is_accepted_only_against_the_matching_snapshot_revision() {
        let mut state = State {
            open: true,
            page: Page::Transfer,
            ..Default::default()
        };
        state.apply_transfers(json!({"revision":2,"transfers":[{"id":"sending","completedBytes":12,"files":[{"id":1,"completedBytes":12}]}]}));
        state.transfer_progress(
            json!({"revision":4,"baseRevision":3,"transferId":"sending","completedBytes":72}),
        );
        assert_eq!(
            state.datum("transfers")["transfers"][0]["completedBytes"],
            12
        );
        state.transfer_progress(json!({"revision":3,"baseRevision":2,"transferId":"sending","completedBytes":40,"files":[{"id":1,"completedBytes":40}]}));
        assert_eq!(
            state.datum("transfers")["transfers"][0]["files"][0]["completedBytes"],
            40
        );
        state.apply_transfers(json!({"revision":2,"transfers":[]}));
        assert_eq!(state.datum("transfers")["revision"], 3);
    }
}
