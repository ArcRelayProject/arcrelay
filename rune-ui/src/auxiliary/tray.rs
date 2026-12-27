use std::collections::{HashMap, HashSet};

use base64::{Engine, engine::general_purpose::STANDARD};
use rune::{Align, Beat, El, Pixels, ScrollSpec, Sequence, SurfaceFit, col, el, row};
use serde::Deserialize;
use serde_json::{Value, json};

use super::{
    ButtonStyle, Palette, State, app_icon, button, c, from_rgba, gaze::check_mark, icon, label,
    toolbar_button,
};
use crate::Host;
use crate::motion::{MotionExt, sparkle};

#[derive(Clone, Default, Deserialize)]
#[serde(rename_all = "camelCase", default)]
struct File {
    path: String,
    canonical_path: Option<String>,
    name: String,
    size: Option<u64>,
    modified_at_ms: Option<u64>,
    kind: String,
    thumbnail_data_url: Option<String>,
    error: Option<String>,
    #[serde(skip)]
    entry: u64,
    #[serde(skip)]
    preparing: bool,
    #[serde(skip)]
    preview: Option<Pixels>,
}

impl File {
    fn key(&self) -> &str {
        self.canonical_path.as_deref().unwrap_or(&self.path)
    }

    fn load_preview(&mut self) {
        let Some(url) = self.thumbnail_data_url.take() else {
            return;
        };
        let bytes = url
            .split_once(",")
            .and_then(|(_, value)| STANDARD.decode(value).ok());
        self.preview = bytes
            .and_then(|data| image::load_from_memory(&data).ok())
            .map(|img| from_rgba(img.into_rgba8()));
    }
}

#[derive(Clone, Default, Deserialize)]
#[serde(rename_all = "camelCase", default)]
struct Task {
    id: String,
    peer_id: String,
    peer_name: String,
    direction: String,
    status: String,
    files: Vec<File>,
    total_bytes: u64,
    completed_bytes: u64,
    speed_bytes_per_second: f64,
    remaining_seconds: Option<u64>,
    error_message: Option<String>,
}

impl Task {
    fn active(&self) -> bool {
        matches!(
            self.status.as_str(),
            "preparing" | "awaitingApproval" | "connecting" | "transferring" | "paused"
        )
    }

    fn progress(&self) -> u64 {
        if self.status == "completed" {
            return 100;
        }
        self.completed_bytes
            .saturating_mul(100)
            .checked_div(self.total_bytes)
            .unwrap_or(0)
            .min(100)
    }
}

#[derive(Default, Deserialize)]
#[serde(default)]
struct Peer {
    id: String,
    name: String,
    platform: String,
    paired: bool,
}

#[derive(Default, Deserialize)]
struct Snapshot {
    revision: i64,
    peers: Vec<Peer>,
    transfers: Vec<Task>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Progress {
    revision: i64,
    base_revision: i64,
    transfer_id: String,
    completed_bytes: u64,
    speed_bytes_per_second: f64,
    remaining_seconds: Option<u64>,
}

#[derive(Default)]
struct Batch {
    peer_id: String,
    peer_name: String,
    files: Vec<File>,
}

#[derive(Default)]
pub(super) struct Tray {
    snapshot: Option<Snapshot>,
    progress: HashMap<String, Progress>,
    draft: Vec<File>,
    pending: Option<Batch>,
    batch: Option<Batch>,
    sequence: u64,
    transfer_id: String,
    selected_peer: String,
    files_expanded: bool,
    hovering: bool,
    drop_revision: Option<u64>,
    taking_drop: bool,
    drop_invalidated: bool,
    loading_network: bool,
    refreshing: bool,
    command_busy: bool,
    picking: bool,
    error: String,
    panel_request: Option<(u16, bool)>,
}

fn metadata(value: Value) -> HashMap<String, File> {
    serde_json::from_value::<Vec<File>>(value)
        .unwrap_or_default()
        .into_iter()
        .map(|mut file| {
            file.load_preview();
            (file.path.clone(), file)
        })
        .collect()
}

impl Tray {
    pub(super) fn shown(&mut self, host: &Host) {
        self.take_drop(host);
        self.load_network(host);
        self.panel_request = None;
        self.resize(host);
    }

    fn load_network(&mut self, host: &Host) {
        if !self.loading_network {
            self.loading_network = true;
            host.call("tray-network", "get_transfer_state", Value::Null);
        }
    }

    fn take_drop(&mut self, host: &Host) {
        if self.taking_drop {
            self.drop_invalidated = true;
        } else {
            self.taking_drop = true;
            host.call("tray-drop", "take_tray_transfer_drop", Value::Null);
        }
    }

    pub(super) fn hide(&self, host: &Host) {
        host.call("tray-hide", "hide_tray_transfer_panel", Value::Null);
    }

    fn task(&self) -> Option<&Task> {
        self.snapshot
            .as_ref()?
            .transfers
            .iter()
            .find(|task| task.id == self.transfer_id)
    }

    fn busy_target(&self, id: &str) -> bool {
        self.pending
            .as_ref()
            .is_some_and(|batch| batch.peer_id == id)
            || self.aside_busy_target(id)
    }

    fn aside_busy_target(&self, id: &str) -> bool {
        self.snapshot.as_ref().is_some_and(|snapshot| {
            snapshot
                .transfers
                .iter()
                .any(|t| t.peer_id == id && t.direction == "sending" && t.active())
        }) || (!self.transfer_id.is_empty()
            && self.task().is_none()
            && self.batch.as_ref().is_some_and(|batch| batch.peer_id == id))
    }

    fn peer(&self) -> Option<&Peer> {
        self.snapshot
            .as_ref()?
            .peers
            .iter()
            .find(|p| p.id == self.selected_peer)
    }

    fn files(&self) -> &[File] {
        if self.transfer_id.is_empty() {
            return &self.draft;
        }
        self.task()
            .map(|task| task.files.as_slice())
            .or_else(|| self.batch.as_ref().map(|batch| batch.files.as_slice()))
            .unwrap_or_default()
    }

    fn can_send(&self) -> bool {
        self.pending.is_none()
            && self.peer().is_some()
            && !self.busy_target(&self.selected_peer)
            && !self.draft.is_empty()
            && !self.draft.iter().any(|f| f.preparing || f.error.is_some())
    }

    fn resize(&mut self, host: &Host) {
        let has_task = !self.transfer_id.is_empty();
        let has_content = has_task || !self.draft.is_empty() || self.pending.is_some();
        let files = self.files().len();
        let list_rows = if self.files_expanded || files == 1 {
            files.min(8)
        } else {
            0
        } as u16;
        let peers = self
            .snapshot
            .as_ref()
            .map_or(0, |state| state.peers.len().min(8)) as u16;
        let mut height = if !has_content {
            196
        } else if has_task {
            395
        } else {
            324 + (peers.max(1) * 72)
        };
        height += list_rows * 53;
        if files > 1 {
            height += 26;
        }
        if !self.error.is_empty() {
            height += 44;
        }
        let request = (height.min(640), has_content);
        if self.panel_request != Some(request) {
            self.panel_request = Some(request);
            host.call(
                "tray-size",
                "update_tray_transfer_panel",
                json!({ "height": request.0, "hasContent": request.1 }),
            );
        }
    }

    fn add(&mut self, paths: Vec<String>, host: &Host) {
        if paths.is_empty() {
            return;
        }
        let unique = {
            let mut existing: HashSet<&str> = self
                .draft
                .iter()
                .flat_map(|file| [file.path.as_str(), file.key()])
                .collect();
            paths
                .iter()
                .filter(|path| !path.is_empty() && existing.insert(path.as_str()))
                .cloned()
                .collect::<Vec<_>>()
        };
        if unique.is_empty() {
            return;
        }
        self.hovering = false;
        self.error.clear();
        if self.draft.len() + unique.len() > 256 {
            self.error = "最多添加 256 个文件".into();
            self.resize(host);
            return;
        }
        if self.task().is_some_and(|task| !task.active()) {
            self.transfer_id.clear();
            self.selected_peer.clear();
            self.batch = None;
        }
        let start = self.sequence.saturating_add(1);
        for path in &unique {
            self.sequence = self.sequence.saturating_add(1);
            self.draft.push(File {
                path: path.clone(),
                name: path.rsplit(['/', '\\']).next().unwrap_or(path).into(),
                entry: self.sequence,
                preparing: true,
                ..File::default()
            });
        }
        host.call(
            format!("tray-inspect:{start}:{}", self.sequence),
            "inspect_transfer_files",
            json!({ "paths": unique }),
        );
        self.resize(host);
    }

    fn apply_snapshot(&mut self, value: Value) {
        let Ok(mut state) = serde_json::from_value::<Snapshot>(value) else {
            return;
        };
        if self
            .snapshot
            .as_ref()
            .is_some_and(|prev| prev.revision >= state.revision)
        {
            return;
        }
        self.progress
            .retain(|_, update| update.revision > state.revision);
        for task in &mut state.transfers {
            for file in &mut task.files {
                file.load_preview();
            }
            if let Some(update) = self
                .progress
                .get(&task.id)
                .filter(|delta| delta.base_revision <= state.revision)
            {
                Self::update_task(task, update);
            }
        }
        self.snapshot = Some(state);
    }

    fn update_task(task: &mut Task, update: &Progress) {
        task.completed_bytes = update.completed_bytes;
        task.speed_bytes_per_second = update.speed_bytes_per_second;
        task.remaining_seconds = update.remaining_seconds;
    }

    pub(super) fn event(&mut self, name: &str, payload: Value, host: &Host) -> bool {
        match name {
            "tray-transfer-drop-changed" => self.take_drop(host),
            "transfer-state" => self.apply_snapshot(payload),
            "transfer-progress" => {
                if let Ok(update) = serde_json::from_value::<Progress>(payload) {
                    let baseline = self.snapshot.as_ref().map_or(-1, |s| s.revision);
                    if update.revision > baseline
                        && self
                            .progress
                            .get(&update.transfer_id)
                            .is_none_or(|old| old.revision < update.revision)
                    {
                        let visible = self.transfer_id == update.transfer_id;
                        let task = self
                            .snapshot
                            .as_mut()
                            .filter(|s| s.revision >= update.base_revision)
                            .and_then(|s| {
                                s.transfers
                                    .iter_mut()
                                    .find(|task| task.id == update.transfer_id)
                            });
                        if let Some(task) = task {
                            Self::update_task(task, &update);
                        } else {
                            self.load_network(host);
                        }
                        if self.progress.len() >= 64
                            && let Some(oldest) = self
                                .progress
                                .iter()
                                .min_by_key(|(_, delta)| delta.revision)
                                .map(|(id, _)| id.clone())
                        {
                            self.progress.remove(&oldest);
                        }
                        self.progress.insert(update.transfer_id.clone(), update);
                        return visible;
                    }
                }
                return false;
            }
            _ => return false,
        }
        self.resize(host);
        true
    }

    pub(super) fn reply(&mut self, tag: &str, result: Result<Value, String>, host: &Host) {
        if let Some(range) = tag.strip_prefix("tray-inspect:") {
            if let Some((lo, hi)) = range
                .split_once(':')
                .and_then(|(lo, hi)| Some((lo.parse::<u64>().ok()?, hi.parse::<u64>().ok()?)))
            {
                let (mut files, error) = match result {
                    Ok(value) => (metadata(value), "File metadata unavailable".into()),
                    Err(error) => (HashMap::new(), error),
                };
                for file in self
                    .draft
                    .iter_mut()
                    .filter(|file| (lo..=hi).contains(&file.entry))
                {
                    if let Some(mut replacement) = files.remove(&file.path) {
                        replacement.entry = file.entry;
                        *file = replacement;
                    } else {
                        file.error = Some(error.clone());
                        file.preparing = false;
                    }
                }
                let mut existing = HashSet::new();
                self.draft
                    .retain(|file| existing.insert(file.key().to_owned()));
            }
            self.resize(host);
            return;
        }
        if tag == "tray-validate" {
            self.validate(result, host);
            self.resize(host);
            return;
        }
        match tag {
            "tray-drop" => {
                self.taking_drop = false;
                if std::mem::take(&mut self.drop_invalidated) {
                    self.take_drop(host);
                }
            }
            "tray-network" => self.loading_network = false,
            "tray-refresh" => self.refreshing = false,
            "tray-pick" => self.picking = false,
            "tray-action" => self.command_busy = false,
            _ => {}
        }
        match (tag, result) {
            ("tray-drop", Ok(value)) => {
                let revision = value["revision"].as_u64();
                if self
                    .drop_revision
                    .is_none_or(|last| revision.is_some_and(|rev| rev > last))
                {
                    self.drop_revision = revision;
                    self.hovering = value["hovering"].as_bool().unwrap_or_default();
                    if let Ok(paths) = serde_json::from_value(value["paths"].clone()) {
                        self.add(paths, host);
                    }
                }
            }
            ("tray-network" | "tray-refresh", Ok(value)) => self.apply_snapshot(value),
            ("tray-pick", Ok(value)) => {
                if let Ok(paths) = serde_json::from_value(value) {
                    self.add(paths, host);
                }
            }
            ("tray-send", result) => {
                if let Some(batch) = self.pending.take() {
                    match result {
                        Ok(value) if value.as_str().is_some_and(|id| !id.is_empty()) => {
                            let ids: HashSet<_> = batch.files.iter().map(|f| f.entry).collect();
                            self.draft.retain(|f| !ids.contains(&f.entry));
                            self.transfer_id = value.as_str().unwrap_or_default().into();
                            self.batch = Some(batch);
                        }
                        Ok(_) => self.error = "操作未完成".into(),
                        Err(error) => self.error = error,
                    }
                }
            }
            ("tray-hide" | "tray-history", Ok(_)) => host.hide(),
            ("tray-size", _) | (_, Ok(_)) => {}
            (_, Err(error)) => self.error = error,
        }
        self.resize(host);
    }

    fn send(&mut self, host: &Host) {
        if !self.can_send() {
            return;
        }
        let Some(peer) = self.peer() else {
            return;
        };
        self.pending = Some(Batch {
            peer_id: peer.id.clone(),
            peer_name: peer.name.clone(),
            files: self.draft.clone(),
        });
        self.error.clear();
        host.call(
            "tray-validate",
            "inspect_transfer_files",
            json!({"paths": self.draft.iter().map(|file| &file.path).collect::<Vec<_>>() }),
        );
    }

    fn validate(&mut self, result: Result<Value, String>, host: &Host) {
        let Some(batch) = self.pending.take() else {
            return;
        };
        let mut files = match result {
            Ok(value) => metadata(value),
            Err(error) => {
                self.error = error;
                return;
            }
        };
        let invalid = batch
            .files
            .iter()
            .any(|old| files.get(&old.path).is_none_or(|new| new.error.is_some()));
        let changed = batch.files.iter().any(|old| {
            files.get(&old.path).is_some_and(|new| {
                new.key() != old.key()
                    || new.size != old.size
                    || new.modified_at_ms != old.modified_at_ms
            })
        });
        if invalid || changed {
            let ids: HashSet<_> = batch.files.iter().map(|f| f.entry).collect();
            for old in self.draft.iter_mut().filter(|f| ids.contains(&f.entry)) {
                if let Some(mut new) = files.remove(&old.path) {
                    new.entry = old.entry;
                    *old = new;
                } else {
                    old.error = Some("File metadata unavailable".into());
                }
            }
            self.error = if invalid {
                "请移除无法读取的文件后重试"
            } else {
                "文件已更改，请确认后再次发送"
            }
            .into();
            return;
        }
        if !self
            .snapshot
            .as_ref()
            .is_some_and(|snapshot| snapshot.peers.iter().any(|peer| peer.id == batch.peer_id))
        {
            self.error = "设备已离线，请重新选择".into();
            return;
        }
        if self.aside_busy_target(&batch.peer_id) {
            self.error = "该设备正在接收文件，请稍后再试".into();
            return;
        }
        host.call("tray-send", "send_transfer", json!({ "peerId": batch.peer_id, "paths": batch.files.iter().map(|f| &f.path).collect::<Vec<_>>() }));
        self.pending = Some(batch);
    }

    fn done(&mut self, host: &Host) {
        self.transfer_id.clear();
        self.selected_peer.clear();
        self.error.clear();
        self.batch = None;
        self.files_expanded = false;
        self.resize(host);
        if self.draft.is_empty() {
            self.hide(host);
        }
    }

    fn retry(&mut self, host: &Host) {
        if let Some(batch) = self.batch.take() {
            self.transfer_id.clear();
            self.selected_peer.clear();
            self.add(batch.files.into_iter().map(|f| f.path).collect(), host);
        }
    }

    fn action(&mut self, host: &Host, command: &str) {
        if !self.command_busy {
            self.command_busy = true;
            self.error.clear();
            host.call(
                "tray-action",
                command,
                json!({ "transferId": self.transfer_id }),
            );
        }
    }

    fn pick(&mut self, host: &Host) {
        if !self.picking {
            self.picking = true;
            host.call("tray-pick", "pick_transfer_files", Value::Null);
        }
    }
}

fn bytes(bytes: u64) -> String {
    if bytes < 1024 {
        return format!("{bytes} B");
    }
    if bytes < 1024 * 1024 {
        return format!("{:.1} KB", bytes as f64 / 1024.0);
    }
    if bytes < 1024 * 1024 * 1024 {
        return format!("{:.1} MB", bytes as f64 / 1024.0 / 1024.0);
    }
    format!("{:.1} GB", bytes as f64 / 1024.0 / 1024.0 / 1024.0)
}

fn status(status: &str) -> &'static str {
    match status {
        "awaitingApproval" => "等待对方接收",
        "connecting" => "正在连接",
        "transferring" => "正在传输",
        "paused" => "传输已暂停",
        "completed" => "文件已送达",
        "rejected" => "对方已拒绝",
        "cancelled" => "发送已取消",
        "failed" => "发送未完成",
        _ => "正在准备",
    }
}

fn icon_for_file(file: &File, p: Palette) -> El {
    let base = el().size(52.0, 40.0).shrink_by(0.0).center();
    if let Some(preview) = &file.preview {
        return base.radius(5.0).pixels_fit(preview, SurfaceFit::Fit);
    }
    let kind = match file.kind.as_str() {
        "image" => "FileImage",
        "video" => "FileVideo",
        "audio" => "FileAudio",
        "archive" => "Archive",
        "directory" => "Folder",
        _ => "File",
    };
    base.child(icon(kind, 32.0, p.secondary))
}

fn file_stack(files: &[File], p: Palette) -> El {
    const FAN: &[Beat] = &[
        Beat::new(0.0).scale(0.9).translate(-7.0, 3.0).rotate(-0.09),
        Beat::new(0.16).scale(1.02),
        Beat::new(0.25),
    ];
    let files = &files[..files.len().min(3)];
    let mut stack = el()
        .key("tray-file-stack")
        .size(32.0 + 16.0 * files.len() as f32, 44.0)
        .shrink_by(0.0)
        .transition(rune::Transition::none())
        .a11y_hidden();
    // Keep the first file on top and leave the count and total size visible.
    for (index, file) in files.iter().enumerate().rev() {
        let depth = index as f32;
        stack = stack.child(
            el().absolute(depth * 16.0, 6.0 - depth * 2.0)
                .size(48.0, 38.0)
                .center()
                .radius(8.0)
                .fill(p.surface)
                .border(1.0, p.strong_border)
                .shadow(2.0, 5.0, rune::Color::BLACK.alpha(0.1))
                .rotate((depth - 0.5) * 0.08)
                .sequence(Sequence::new(FAN).delay(index as f64 * 0.025))
                .child(icon_for_file(file, p).size(44.0, 34.0)),
        );
    }
    stack
}

pub(super) fn view(s: &State, p: Palette) -> El {
    let t = &s.tray;
    let tr = |key: &str| s.settings.tr(key);
    let task = t.task();
    let choosing = t.transfer_id.is_empty() && !t.draft.is_empty();
    let empty = t.transfer_id.is_empty() && t.draft.is_empty();
    let complete = task.is_some_and(|x| x.status == "completed");
    let terminal = task.is_some_and(|x| !x.active());
    let title = if empty {
        "附近传输"
    } else if choosing {
        "发送文件"
    } else if complete {
        "发送完成"
    } else if terminal {
        "发送结果"
    } else {
        "正在发送"
    };
    let header = row()
        .w_full()
        .gap(10.0)
        .center_y()
        .shrink_by(0.0)
        .child(row().w(38.0).child(app_icon(26.0)))
        .child(label("ArcRelay", 17.0, 650.0, p.text))
        .child(
            row()
                .px(2.0)
                .child(el().size(1.0, 18.0).fill(p.strong_border)),
        )
        .child(label(tr(title), 17.0, 650.0, p.text).grow(1.0))
        .child(
            toolbar_button("", "X", 20.0, true, p, |s| s.tray.hide(&s.host)).label(tr("关闭面板")),
        );
    let mut root = col()
        .w_full()
        .h_full()
        .padding(20.0)
        .gap(if empty { 12.0 } else { 14.0 })
        .radius(14.0)
        .fill(p.surface.alpha(0.96))
        .border(
            1.0,
            if t.hovering {
                p.accent
            } else {
                p.strong_border
            },
        )
        .on_drop_files(|s: &mut State, paths, _| {
            s.host.call(
                "tray-native-drop",
                "native_tray_drop",
                json!({"paths": paths}),
            )
        })
        .on_drop_hover(|s: &mut State, hovering, _| {
            s.tray.hovering = hovering;
            s.host.call(
                "tray-native-hover",
                "native_tray_hover",
                json!({"hovering":hovering}),
            );
        })
        .child(header.pb(if empty { 4.0 } else { 10.0 }));
    let footnote = |key| {
        label(tr(key), 11.0, 400.0, p.secondary)
            .w_full()
            .align(Align::Center)
    };
    if empty {
        root = root
            .child(
                row()
                    .w_full()
                    .min_h(86.0)
                    .px(16.0)
                    .gap(16.0)
                    .center_y()
                    .radius(10.0)
                    .fill(if t.hovering {
                        p.selected
                    } else {
                        c(if p.dark { "#24263b" } else { "#f6f6ff" })
                    })
                    .border(1.5, p.accent)
                    .border_dash(3.0, 2.0)
                    .hover(p.selected)
                    .jelly()
                    .on_press(|s: &mut State| s.tray.pick(&s.host))
                    .focusable(true)
                    .child(icon("PaperPlaneTilt", 36.0, p.accent))
                    .child(
                        col()
                            .grow(1.0)
                            .min_w(0.0)
                            .gap(4.0)
                            .child(
                                label(
                                    tr(if t.hovering {
                                        "松开以添加文件"
                                    } else {
                                        "拖入文件或点击添加"
                                    }),
                                    16.0,
                                    650.0,
                                    p.text,
                                )
                                .wrap(),
                            )
                            .child(
                                label(tr("支持多文件，文件夹请先压缩"), 12.0, 400.0, p.secondary)
                                    .wrap(),
                            ),
                    ),
            )
            .child(footnote("通过本地网络传输"));
    } else {
        let files = t.files();
        let total = task.map_or_else(
            || {
                files
                    .iter()
                    .filter_map(|x| x.size)
                    .fold(0_u64, u64::saturating_add)
            },
            |x| x.total_bytes,
        );
        let mut content = col().w_full().gap(20.0);
        if terminal {
            let title = task.map_or_else(|| tr("发送结果"), |x| tr(status(&x.status)));
            let message = if complete {
                tr("{device} 已接收").replace("{device}", task.map_or("", |x| &x.peer_name))
            } else {
                task.and_then(|x| x.error_message.clone())
                    .unwrap_or_else(|| tr("文件保留在本机，可重新选择设备发送"))
            };
            content = content.child(
                col()
                    .w_full()
                    .items_center()
                    .padding(10.0)
                    .gap(8.0)
                    .child(if complete {
                        sparkle(check_mark(66.0, p.success), 66.0, p.success)
                    } else {
                        icon("WarningCircle", 44.0, p.warning)
                    })
                    .child(label(title, 18.0, 700.0, p.text).align(Align::Center))
                    .child(
                        label(message, 12.0, 400.0, p.secondary)
                            .w_full()
                            .wrap()
                            .align(Align::Center),
                    ),
            );
        }
        let mut file_heading = row().w_full().center_y().gap(8.0);
        if files.len() > 1 && !t.files_expanded {
            file_heading = file_heading.child(file_stack(files, p));
        }
        file_heading = file_heading.child(
            col()
                .grow(1.0)
                .min_w(0.0)
                .gap(2.0)
                .child(label(tr("待发送文件"), 12.0, 600.0, p.secondary).wrap())
                .child(
                    label(
                        tr("{count} 个文件 · {size}")
                            .replace("{count}", &files.len().to_string())
                            .replace("{size}", &bytes(total)),
                        13.0,
                        600.0,
                        p.text,
                    )
                    .wrap(),
                ),
        );
        if choosing {
            let clear = tr("清空");
            file_heading = file_heading.child(
                row()
                    .h(30.0)
                    .center()
                    .radius(7.0)
                    .label(&clear)
                    .child(label(clear.clone(), 13.0, 400.0, p.accent))
                    .disabled(t.pending.is_some())
                    .focusable(t.pending.is_none())
                    .hover(p.hover)
                    .jelly()
                    .on_press(|s: &mut State| {
                        s.tray.draft.clear();
                        s.tray.selected_peer.clear();
                        s.tray.error.clear();
                        s.tray.files_expanded = false;
                        s.tray.resize(&s.host);
                    }),
            );
        }
        let mut file_box = col()
            .w_full()
            .padding(12.0)
            .gap(8.0)
            .radius(10.0)
            .fill(p.soft)
            .border(1.0, p.border)
            .child(file_heading);
        if files.len() > 1 {
            let caption = if t.files_expanded {
                tr("收起文件清单")
            } else {
                tr("查看全部 {count} 个文件").replace("{count}", &files.len().to_string())
            };
            file_box = file_box.child(
                button(
                    format!("{} {caption}", if t.files_expanded { "⌃" } else { "⌄" }),
                    ButtonStyle::Quiet,
                    true,
                    p,
                    |s| {
                        s.tray.files_expanded = !s.tray.files_expanded;
                        s.tray.resize(&s.host);
                    },
                )
                .key("tray-toggle-files"),
            );
        }
        if files.len() == 1 || t.files_expanded {
            for (idx, file) in files.iter().enumerate() {
                let size = if file.preparing {
                    tr("正在读取文件信息")
                } else {
                    file.size.map(bytes).unwrap_or_else(|| "—".into())
                };
                let mut copy = col()
                    .grow(1.0)
                    .min_w(0.0)
                    .gap(5.0)
                    .child(label(&file.name, 14.0, 600.0, p.text).w_full().wrap())
                    .child(label(size, 12.0, 400.0, p.secondary));
                if let Some(error) = &file.error {
                    copy = copy.child(label(tr(error), 11.0, 500.0, p.danger).w_full().wrap());
                }
                let mut item = row()
                    .key(format!("tray-file-{idx}"))
                    .w_full()
                    .gap(12.0)
                    .center_y()
                    .py(5.0)
                    .child(icon_for_file(file, p))
                    .child(copy);
                if choosing {
                    let entry = file.entry;
                    item = item.child(
                        toolbar_button("", "X", 18.0, t.pending.is_none(), p, move |s| {
                            s.tray.draft.retain(|file| file.entry != entry);
                            if s.tray.draft.is_empty() {
                                s.tray.files_expanded = false;
                            }
                            s.tray.resize(&s.host);
                        })
                        .label(tr("移除 {name}").replace("{name}", &file.name)),
                    );
                } else if complete {
                    item = item.child(check_mark(22.0, p.success));
                }
                file_box = file_box.child(item);
            }
        } else if files.iter().any(|file| file.error.is_some()) {
            file_box = file_box.child(
                label(tr("请移除无法读取的文件后重试"), 11.0, 500.0, p.danger)
                    .w_full()
                    .wrap(),
            );
        }
        content = content.child(file_box);
        let mut actions = col()
            .w_full()
            .gap(12.0)
            .shrink_by(0.0)
            .border_sides([1.0, 0.0, 0.0, 0.0], p.border)
            .pt(14.0);
        if choosing {
            content = content.child(device_section(s, p));
            let caption = if t.pending.is_some() {
                tr("正在准备")
            } else if let Some(peer) = t.peer() {
                tr("发送到 {device}").replace("{device}", &peer.name)
            } else {
                tr("选择接收设备")
            };
            actions = actions
                .child(
                    row()
                        .w_full()
                        .gap(10.0)
                        .child(
                            toolbar_button(
                                &tr("添加文件"),
                                "Plus",
                                18.0,
                                t.pending.is_none() && !t.picking,
                                p,
                                |s| s.tray.pick(&s.host),
                            )
                            .h(44.0)
                            .px(12.0)
                            .radius(10.0)
                            .fill(p.surface)
                            .border(1.0, p.strong_border),
                        )
                        .child(
                            button(caption, ButtonStyle::Primary, t.can_send(), p, |s| {
                                s.tray.send(&s.host)
                            })
                            .h(44.0)
                            .radius(10.0)
                            .grow(1.0),
                        ),
                )
                .child(footnote("通过本地网络传输"));
        } else if terminal {
            if !complete && t.batch.is_some() {
                actions = actions.child(
                    button(
                        tr("重新选择设备"),
                        ButtonStyle::Primary,
                        !t.command_busy,
                        p,
                        |s| s.tray.retry(&s.host),
                    )
                    .w_full(),
                );
            }
            let style = if complete || t.batch.is_none() {
                ButtonStyle::Primary
            } else {
                ButtonStyle::Secondary
            };
            actions = actions
                .child(
                    button(
                        tr(if t.draft.is_empty() {
                            "完成"
                        } else {
                            "发送下一批文件"
                        }),
                        style,
                        true,
                        p,
                        |s| s.tray.done(&s.host),
                    )
                    .w_full(),
                )
                .child(
                    button(tr("查看传输记录"), ButtonStyle::Quiet, true, p, |s| {
                        s.host
                            .call("tray-history", "open_tray_transfer_history", Value::Null)
                    })
                    .w_full(),
                );
        } else {
            content = content.child(progress(s, p));
            if task.is_some_and(|t| t.status == "paused") {
                actions = actions.child(
                    button(
                        tr("继续发送"),
                        ButtonStyle::Primary,
                        !t.command_busy,
                        p,
                        |s| s.tray.action(&s.host, "resume_transfer"),
                    )
                    .w_full(),
                );
            }
            actions = actions
                .child(
                    button(
                        tr("收起到菜单栏"),
                        ButtonStyle::Secondary,
                        true,
                        p,
                        |s| s.tray.hide(&s.host),
                    )
                    .w_full(),
                )
                .child(
                    button(
                        tr("取消发送"),
                        ButtonStyle::Quiet,
                        !t.command_busy && task.is_some(),
                        p,
                        |s| s.tray.action(&s.host, "cancel_transfer"),
                    )
                    .w_full(),
                )
                .child(footnote("关闭面板后，传输仍会继续"));
        }
        root = root
            .child(
                col()
                    .w_full()
                    .grow(1.0)
                    .min_h(0.0)
                    .scroll(ScrollSpec::default())
                    .child(content),
            )
            .child(actions);
        if !t.transfer_id.is_empty() && !t.draft.is_empty() {
            root = root.child(
                label(
                    tr("另有 {count} 个文件待发送").replace("{count}", &t.draft.len().to_string()),
                    11.0,
                    400.0,
                    p.secondary,
                )
                .w_full()
                .align(Align::Center),
            );
        }
    }
    if !t.error.is_empty() {
        root = root.child(
            row()
                .w_full()
                .center_y()
                .gap(6.0)
                .padding(8.0)
                .radius(9.0)
                .fill(p.danger_soft)
                .child(
                    label(tr(&t.error), 12.0, 500.0, p.danger)
                        .grow(1.0)
                        .min_w(0.0)
                        .wrap(),
                )
                .child(
                    button("×", ButtonStyle::Quiet, true, p, |s| {
                        s.tray.error.clear();
                        s.tray.resize(&s.host);
                    })
                    .label(tr("关闭提示")),
                ),
        );
    }
    root
}

fn device_section(s: &State, p: Palette) -> El {
    let t = &s.tray;
    let tr = |key: &str| s.settings.tr(key);
    let mut devices = col().w_full().gap(4.0).child(
        row()
            .w_full()
            .pb(10.0)
            .gap(8.0)
            .center_y()
            .justify_between()
            .child(
                col()
                    .gap(4.0)
                    .child(label(tr("发送到"), 17.0, 650.0, p.text))
                    .child(label(tr("选择一台附近设备"), 12.0, 400.0, p.secondary)),
            )
            .child(
                toolbar_button("", "ArrowClockwise", 20.0, !t.refreshing, p, |s| {
                    s.tray.refreshing = true;
                    s.host
                        .call("tray-refresh", "refresh_transfer_devices", Value::Null);
                })
                .label(tr("刷新设备")),
            ),
    );
    let peers = t
        .snapshot
        .as_ref()
        .map(|snapshot| snapshot.peers.as_slice())
        .unwrap_or_default();
    if peers.is_empty() {
        devices = devices.child(
            col()
                .w_full()
                .items_center()
                .padding(15.0)
                .gap(6.0)
                .radius(10.0)
                .fill(p.soft)
                .border(1.0, p.border)
                .child(icon("Laptop", 30.0, p.muted))
                .child(label(
                    tr(if t.snapshot.is_some() {
                        "暂无附近设备"
                    } else {
                        "正在查找附近设备"
                    }),
                    14.0,
                    650.0,
                    p.text,
                ))
                .child(
                    label(
                        tr("请在接收设备上打开 ArcRelay，并连接同一网络"),
                        12.0,
                        400.0,
                        p.secondary,
                    )
                    .w_full()
                    .align(Align::Center)
                    .wrap(),
                ),
        );
    }
    for peer in peers {
        let id = peer.id.clone();
        let busy = t.busy_target(&id);
        let selected = t.selected_peer == id;
        let mobile = peer.platform.eq_ignore_ascii_case("ios")
            || peer.platform.eq_ignore_ascii_case("android");
        let mut device = row()
            .key(format!("tray-peer-{id}"))
            .w_full()
            .min_h(68.0)
            .px(12.0)
            .py(12.0)
            .center_y()
            .gap(14.0)
            .radius(10.0)
            .fill(if selected {
                p.selected
            } else {
                rune::Color::TRANSPARENT
            })
            .border(
                1.0,
                if selected {
                    p.accent.alpha(0.35)
                } else {
                    rune::Color::TRANSPARENT
                },
            )
            .role("radio")
            .tint_motion()
            .checked(selected)
            .label(&peer.name)
            .child(icon(
                if mobile { "DeviceMobile" } else { "Laptop" },
                30.0,
                if selected { p.accent } else { p.text },
            ))
            .child(
                col()
                    .grow(1.0)
                    .min_w(0.0)
                    .gap(4.0)
                    .child(label(&peer.name, 14.0, 650.0, p.text).w_full().wrap())
                    .child(
                        row()
                            .center_y()
                            .gap(5.0)
                            .child(el().size(6.0, 6.0).radius(3.0).fill(if busy {
                                p.warning
                            } else {
                                p.success
                            }))
                            .child(
                                label(
                                    tr(if busy {
                                        "正在接收文件"
                                    } else if peer.paired {
                                        "在线 · 已配对"
                                    } else {
                                        "在线 · 需对方确认"
                                    }),
                                    11.0,
                                    400.0,
                                    p.secondary,
                                )
                                .wrap(),
                            ),
                    ),
            )
            .child(if selected {
                check_mark(20.0, p.accent).key("tray-checked").sheet_in()
            } else {
                el().size(20.0, 20.0)
                    .radius(10.0)
                    .border(1.0, p.strong_border)
            });
        if !busy && t.pending.is_none() {
            device = device
                .hover(if selected { p.selected } else { p.hover })
                .on_press(move |s: &mut State| {
                    s.tray.selected_peer = id.clone();
                    s.tray.resize(&s.host);
                })
                .focusable(true);
        } else {
            device = device.disabled(true).opacity(0.6);
        }
        devices = devices.child(device);
    }
    if !t.selected_peer.is_empty() && t.peer().is_none() {
        devices = devices.child(
            label(tr("设备已离线，请重新选择"), 12.0, 500.0, p.danger)
                .w_full()
                .wrap(),
        );
    }
    devices
}

fn progress(s: &State, p: Palette) -> El {
    let t = &s.tray;
    let tr = |key: &str| s.settings.tr(key);
    let task = t.task();
    let peer = task
        .map(|t| t.peer_name.as_str())
        .or_else(|| t.batch.as_ref().map(|b| b.peer_name.as_str()));
    let phase = tr(task.map_or("正在准备", |t| status(&t.status)));
    let mut progress = col().w_full().gap(10.0).child(
        row()
            .w_full()
            .padding(10.0)
            .gap(10.0)
            .center_y()
            .radius(9.0)
            .fill(p.soft)
            .child(icon("Laptop", 30.0, p.accent))
            .child(
                col()
                    .grow(1.0)
                    .min_w(0.0)
                    .gap(4.0)
                    .child(
                        label(
                            peer.map(str::to_owned).unwrap_or_else(|| tr("接收设备")),
                            14.0,
                            650.0,
                            p.text,
                        )
                        .wrap(),
                    )
                    .child(label(&phase, 12.0, 400.0, p.secondary).wrap()),
            ),
    );
    if let Some(task) =
        task.filter(|task| matches!(task.status.as_str(), "transferring" | "paused"))
    {
        let value = task.progress();
        progress = progress
            .child(
                row()
                    .w_full()
                    .center_y()
                    .justify_between()
                    .child(label(&phase, 14.0, 650.0, p.text))
                    .child(label(format!("{value}%"), 12.0, 650.0, p.accent)),
            )
            .child(
                el().w_full().h(7.0).radius(3.5).fill(p.sunken).child(
                    el().w_frac(value as f32 / 100.0)
                        .h(7.0)
                        .radius(3.5)
                        .progress_motion()
                        .fill(p.accent),
                ),
            )
            .child(
                row()
                    .w_full()
                    .center_y()
                    .justify_between()
                    .child(label(
                        format!(
                            "{} / {}",
                            bytes(task.completed_bytes),
                            bytes(task.total_bytes)
                        ),
                        11.0,
                        400.0,
                        p.secondary,
                    ))
                    .child(label(
                        task.remaining_seconds
                            .map(|n| tr("约剩 {seconds} 秒").replace("{seconds}", &n.to_string()))
                            .unwrap_or_else(|| tr("正在估算剩余时间")),
                        11.0,
                        400.0,
                        p.secondary,
                    )),
            )
            .child(label(
                format!("{}/s", bytes(task.speed_bytes_per_second.max(0.0) as u64)),
                11.0,
                400.0,
                p.secondary,
            ));
    } else {
        progress = progress.child(label(&phase, 14.0, 650.0, p.text)).child(
            label(
                tr(if task.is_some_and(|t| t.status == "awaitingApproval") {
                    "请在接收设备上确认本次传输"
                } else {
                    "准备完成后将开始传输"
                }),
                12.0,
                400.0,
                p.secondary,
            )
            .w_full()
            .wrap(),
        );
    }
    progress
}

#[cfg(test)]
mod tests {
    use super::*;

    #[cfg(feature = "headless")]
    #[test]
    fn expanding_a_moving_file_stack_exposes_every_file_in_order() {
        use super::super::tests::window;
        use rune::{Env, Runtime};
        let (mut state, _requests) = window("tray-transfer");
        state.tray.draft = (0..5)
            .map(|entry| File {
                entry,
                name: format!("file-{entry}.txt"),
                ..Default::default()
            })
            .collect();
        let mut rt = Runtime::new(state, super::super::view, (410., 640.), Env::new(false, 1.));
        rt.frame(0.);
        assert!(rt.find("tray-file-stack").is_some());
        assert!(rt.find("tray-file-0").is_none());
        let (x, y) = rt.find("tray-toggle-files").unwrap();
        rt.pointer_down(x, y);
        rt.pointer_up(x, y);
        rt.frame(0.02);
        assert!(rt.find("tray-file-stack").is_none());
        assert!(rt.state.tray.files_expanded);
        let rows: Vec<_> = (0..5)
            .map(|idx| rt.find(&format!("tray-file-{idx}")).unwrap().1)
            .collect();
        assert!(rows.windows(2).all(|pair| pair[0] < pair[1]));
    }

    #[test]
    fn duplicate_and_stale_native_drop_snapshots_are_ignored() {
        use super::super::tests::{call, window};
        let (mut state, received) = window("tray-transfer");
        state.shown(Value::Null);
        call(&received, "take_tray_transfer_drop");
        state.reply(
            "tray-drop".into(),
            Ok(json!({"revision":4,"hovering":false,"paths":["/tmp/a.txt","/tmp/a.txt"]})),
        );
        assert_eq!(
            call(&received, "inspect_transfer_files"),
            json!({"paths":["/tmp/a.txt"]})
        );
        state.reply(
            "tray-drop".into(),
            Ok(json!({"revision":3,"hovering":true,"paths":["/tmp/stale.txt"]})),
        );
        state.reply(
            "tray-drop".into(),
            Ok(json!({"revision":4,"hovering":false,"paths":["/tmp/a.txt"]})),
        );
        assert_eq!(state.tray.draft.len(), 1);
        assert!(!state.tray.hovering);
        state.tray.draft.clear();
        state.reply(
            "tray-inspect:1:1".into(),
            Ok(json!([{"path":"/tmp/a.txt","size":5}])),
        );
        assert!(state.tray.draft.is_empty());
    }

    #[test]
    fn completed_bytes_do_not_mark_transfer_complete() {
        let task = Task {
            status: "transferring".into(),
            total_bytes: 8,
            completed_bytes: 8,
            ..Task::default()
        };
        assert_eq!(task.progress(), 100);
        assert!(task.active());
    }

    #[test]
    fn stale_snapshot_cannot_hide_newer_progress_or_reset_transfer() {
        let mut tray = Tray::default();
        let snapshot = |revision| json!({ "revision": revision, "peers": [], "transfers": [{ "id": "active", "completedBytes": 3 }] });
        tray.apply_snapshot(snapshot(1));
        tray.progress.insert(
            "active".into(),
            Progress {
                revision: 3,
                base_revision: 2,
                transfer_id: "active".into(),
                completed_bytes: 6,
                speed_bytes_per_second: 2.0,
                remaining_seconds: Some(1),
            },
        );
        tray.apply_snapshot(snapshot(2));
        tray.apply_snapshot(snapshot(1));
        assert_eq!(tray.snapshot.unwrap().transfers[0].completed_bytes, 6);
    }
}
