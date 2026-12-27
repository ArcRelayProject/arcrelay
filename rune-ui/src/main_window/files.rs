use std::{
    borrow::Cow,
    ops::Range,
    time::{Duration, Instant},
};

use super::*;
use crate::motion::MotionExt;

impl State {
    pub(super) fn apply_file_state(&mut self, value: Value) {
        let connected = list(&value["devices"]);
        let current_online = connected.iter().any(|peer| peer["id"] == self.file_peer);
        let first = connected.first().map(id);
        self.store("file-state", value);
        if self.page == Page::Files && !current_online {
            if let Some(peer) = first {
                self.open_file_peer(peer);
            } else if !self.file_peer.is_empty() {
                self.clear_file_location();
                self.file_peer.clear();
            }
        }
    }

    fn clear_file_location(&mut self) {
        self.leave_file_browser();
        self.file_page_waiting = false;
        self.file_page_failed = false;
        self.file_view_revision = self.file_view_revision.wrapping_add(1);
        self.file_location_generation = self.file_location_generation.wrapping_add(1);
        self.file_generation = self.file_generation.wrapping_add(1);
        self.file_share.clear();
        self.file_path.clear();
        self.file_selection.clear();
        self.file_writable = false;
        self.file_history = vec![String::new()];
        self.file_history_index = 0;
        self.field("file-search", "");
        for key in [
            "file-shares",
            "file-directory",
            "file-tree",
            "file-tree-expanded",
            "file-selection-anchor",
        ] {
            self.data.remove(key);
        }
    }

    #[cfg(all(test, feature = "headless"))]
    pub(crate) fn capture_file_path(&mut self, path: &str) {
        self.open_folder(path.to_owned());
    }

    pub(super) fn open_file_peer(&mut self, peer: String) {
        self.clear_file_location();
        self.file_peer = peer;
        self.call(
            format!("file-shares:{}", self.file_location_generation),
            "list_remote_file_shares",
            json!({"peerId":self.file_peer}),
        );
    }

    fn open_share(&mut self, share: String, writable: bool) {
        if self.file_share != share {
            self.data.remove("file-tree");
            self.data.remove("file-tree-expanded");
            self.file_location_generation = self.file_location_generation.wrapping_add(1);
        }
        self.file_share = share;
        self.file_writable = writable;
        self.file_history = vec![String::new()];
        self.file_history_index = 0;
        self.file_path.clear();
        self.field("file-search", "");
        self.read_directory(None);
    }

    fn open_folder(&mut self, path: String) {
        self.file_history.truncate(self.file_history_index + 1);
        self.file_history.push(path.clone());
        self.file_history_index = self.file_history.len() - 1;
        self.file_path = path;
        self.field("file-search", "");
        self.read_directory(None);
    }

    fn history(&mut self, offset: isize) {
        if let Some(index) = self.file_history_index.checked_add_signed(offset)
            && let Some(path) = self.file_history.get(index)
        {
            self.file_path = path.clone();
            self.file_history_index = index;
            self.field("file-search", "");
            self.read_directory(None);
        }
    }

    pub(super) fn read_directory(&mut self, cursor: Option<String>) {
        let append = cursor.is_some();
        if self.file_peer.is_empty()
            || self.file_share.is_empty()
            || (append && self.file_page_waiting)
        {
            return;
        }
        self.cancel_file_search();
        self.file_page_waiting = true;
        self.file_page_failed = false;
        self.file_generation = self.file_generation.wrapping_add(1);
        if !append {
            self.file_view_revision = self.file_view_revision.wrapping_add(1);
            self.cancel_file_thumbnails();
            self.file_selection.clear();
            self.data.remove("file-selection-anchor");
            self.data.remove("file-directory");
        }
        self.call(format!("file-directory:{}:{}",self.file_generation,u8::from(append)),"list_remote_directory",json!({
            "peerId":self.file_peer,"shareId":self.file_share,"relativePath":self.file_path,
            "cursor":cursor,"search":self.field_text("file-search").trim(),
            "sortKey":if self.file_sort.is_empty() {"modified"}else{self.file_sort},
            "sortDirection":if self.file_sort_direction.is_empty() {"descending"}else{self.file_sort_direction},
        }));
    }

    pub(super) fn file_reply(&mut self, tag: &str, mut value: Value) {
        let mut parts = tag.split(':');
        let (kind, generation) = (
            parts.next(),
            parts.next().and_then(|id| id.parse::<u64>().ok()),
        );
        match kind {
            Some("file-shares") if generation == Some(self.file_location_generation) => {
                let first = list(&value)
                    .first()
                    .map(|share| (id(share), flag(share, "writable")));
                self.store("file-shares", value);
                if self.file_share.is_empty()
                    && let Some((share, writable)) = first
                {
                    self.open_share(share, writable);
                }
            }
            Some("file-directory") if generation == Some(self.file_generation) => {
                self.file_page_waiting = false;
                if parts.next() == Some("1") {
                    let old = self.data.remove("file-directory").unwrap_or(Value::Null);
                    let mut previous = match old {
                        Value::Object(mut dir) => match dir.remove("entries") {
                            Some(Value::Array(entries)) => entries,
                            _ => Vec::new(),
                        },
                        _ => Vec::new(),
                    };
                    if let Some(next) = value["entries"].as_array_mut() {
                        previous.append(next);
                    }
                    value["entries"] = Value::Array(previous);
                }
                if self.field_text("file-search").trim().is_empty() {
                    let folders = list(&value["entries"])
                        .iter()
                        .filter(|item| item["kind"] == "folder")
                        .cloned()
                        .collect::<Vec<_>>();
                    let current = self.file_path.clone();
                    self.data
                        .entry("file-tree".into())
                        .or_insert_with(|| json!({}))[current] = json!(folders);
                }
                self.store("file-directory", value);
            }
            _ => {}
        }
    }

    pub(super) fn file_directory_failed(&mut self, tag: &str, error: String) {
        let mut parts = tag.split(':').skip(1);
        if parts.next().and_then(|value| value.parse().ok()) != Some(self.file_generation) {
            return;
        }
        self.file_page_waiting = false;
        if parts.next() == Some("1") && error.to_ascii_lowercase().contains("snapshot expired") {
            self.read_directory(None);
            return;
        }
        self.file_page_failed = true;
        self.feedback(error, true);
    }

    fn schedule_file_search(&mut self) {
        self.file_search_due = Some(Instant::now() + Duration::from_millis(250));
    }

    pub(super) fn cancel_file_search(&mut self) {
        self.file_search_due = None;
    }

    pub(super) fn leave_file_browser(&mut self) {
        self.cancel_file_search();
        self.cancel_file_thumbnails();
        self.file_view_revision = self.file_view_revision.wrapping_add(1);
    }

    fn cancel_file_thumbnails(&mut self) {
        if self.file_layout == "grid" {
            self.file_thumbnail_generation = self.file_thumbnail_generation.wrapping_add(1);
            self.call(
                "quiet",
                "cancel_remote_thumbnails",
                json!({"owner":"main-native","generation":self.file_thumbnail_generation}),
            );
        }
        self.file_visible = 0..0;
        self.file_thumbnail_jobs.clear();
        self.data.retain(|key, _| !key.starts_with("file-thumb:"));
    }

    fn file_visible_rows(&mut self, visible: Range<usize>, revision: u64) -> bool {
        if !self.open || self.page != Page::Files || revision != self.file_view_revision {
            return false;
        }
        let total = list(&self.datum("file-directory")["entries"]).len();
        let below = total.saturating_sub(visible.end);
        if self.file_layout == "grid" {
            self.file_visible = visible.start.saturating_sub(8)..(visible.end + 8).min(total);
            self.request_file_thumbnails();
        }
        if below <= 6
            && !self.file_page_waiting
            && !self.file_page_failed
            && let Some(cursor) = self.datum("file-directory")["nextCursor"]
                .as_str()
                .map(str::to_owned)
        {
            self.read_directory(Some(cursor));
            return true;
        }
        false
    }

    fn request_file_thumbnails(&mut self) {
        let available = 4_usize.saturating_sub(self.file_thumbnail_jobs.len());
        let entries = list(&self.datum("file-directory")["entries"]);
        let jobs: Vec<_> = entries
            .get(self.file_visible.clone())
            .unwrap_or_default()
            .iter()
            .filter(|entry| thumbnail_candidate(entry))
            .filter_map(|entry| {
                let path = str_at(entry, "relativePath");
                let tag = format!("file-thumb:{}:{path}", self.file_thumbnail_generation);
                if self.data.contains_key(&tag) || self.file_thumbnail_jobs.contains(&tag) {
                    return None;
                }
                let mut args = self.file_args(path);
                args["modifiedAtMs"] = entry["modifiedAtMs"].clone();
                args["owner"] = json!("main-native");
                args["generation"] = json!(self.file_thumbnail_generation);
                Some((tag, args))
            })
            .take(available)
            .collect();
        for (tag, args) in jobs {
            self.file_thumbnail_jobs.insert(tag.clone());
            self.call(tag, "get_remote_file_thumbnail", args);
        }
    }

    pub(super) fn file_thumbnail_reply(&mut self, tag: String, reply: Result<Value, String>) {
        if self.file_thumbnail_jobs.remove(&tag) {
            self.store(tag, reply.unwrap_or(Value::Null));
            self.request_file_thumbnails();
        }
    }

    fn file_view_mode(&mut self, mode: &'static str) {
        if self.file_layout == mode {
            return;
        }
        self.cancel_file_thumbnails();
        self.file_layout = mode;
        self.file_view_revision = self.file_view_revision.wrapping_add(1);
    }

    fn toggle_tree_folder(&mut self, path: String, expanded: bool) {
        let mut paths = list(self.datum("file-tree-expanded")).to_vec();
        paths.retain(|item| item != &path);
        if !expanded {
            paths.push(json!(path));
            if self.datum("file-tree")[&path].is_null() {
                self.call(
                    format!("file-tree:{}:{path}", self.file_location_generation),
                    "list_remote_directory",
                    json!({"peerId":self.file_peer,"shareId":self.file_share,"relativePath":path,
                        "cursor":null,"search":"","sortKey":"name","sortDirection":"ascending"}),
                );
            }
        }
        self.store("file-tree-expanded", json!(paths));
    }

    pub(super) fn file_tree_reply(&mut self, tag: &str, result: Result<Value, String>) {
        let Some((generation, path)) = tag
            .strip_prefix("file-tree:")
            .and_then(|tag| tag.split_once(':'))
        else {
            return;
        };
        if generation.parse().ok() != Some(self.file_location_generation)
            || !self.datum("file-tree")[path].is_null()
        {
            return;
        }
        match result {
            Ok(value) => {
                let folders: Vec<_> = list(&value["entries"])
                    .iter()
                    .filter(|item| item["kind"] == "folder")
                    .cloned()
                    .collect();
                self.data
                    .entry("file-tree".into())
                    .or_insert_with(|| json!({}))[path] = json!(folders);
            }
            Err(error) => self.feedback(error, true),
        }
    }

    pub(super) fn file_edit_opened(&mut self, tag: &str, result: Value) {
        if result["editable"] == true {
            let Ok(args) = serde_json::from_str::<Value>(&tag["file-open:".len()..]) else {
                return;
            };
            let mut edits = list(self.datum("file-edits")).to_vec();
            if !edits.contains(&args) {
                edits.push(args);
            }
            self.store("file-edits", json!(edits));
            self.inform(self.tr("编辑后将自动同步回远程设备"));
        }
    }

    pub(super) fn file_edit_stopped(&mut self, tag: &str) {
        let Ok(args) = serde_json::from_str::<Value>(&tag["file-stop:".len()..]) else {
            return;
        };
        let mut edits = list(self.datum("file-edits")).to_vec();
        edits.retain(|edit| edit != &args);
        self.store("file-edits", json!(edits));
    }

    pub(super) fn remote_transfer_event(&mut self, payload: Value) {
        let previous = list(self.datum("file-transfers"));
        let mut entries = previous.to_vec();
        let prior_status = entries
            .iter()
            .find(|entry| entry["id"] == payload["id"])
            .map(|entry| str_at(entry, "status").to_owned());
        if let Some(old) = entries
            .iter_mut()
            .find(|entry| entry["id"] == payload["id"])
        {
            *old = payload.clone();
        } else {
            entries.insert(0, payload.clone());
        }
        self.store("file-transfers", json!(entries));
        let status = str_at(&payload, "status");
        if self.page == Page::Files && prior_status.as_deref() != Some(status) {
            if status == "completed"
                && payload["direction"] == "upload"
                && payload["peerId"] == self.file_peer
                && payload["shareId"] == self.file_share
                && payload["directoryPath"] == self.file_path
            {
                self.read_directory(None);
            } else if status == "failed" {
                self.feedback(str_at(&payload, "error"), true);
            }
        }
    }

    fn file_args(&self, path: &str) -> Value {
        json!({"peerId":self.file_peer,"shareId":self.file_share,"relativePath":path})
    }

    fn select_file(&mut self, path: String, append: bool) {
        self.store("file-selection-anchor", json!(path));
        if append {
            if self.file_selection.contains(&path) {
                self.file_selection.retain(|selected| selected != &path);
            } else {
                self.file_selection.push(path);
            }
        } else {
            self.file_selection = vec![path];
        }
    }

    fn select_file_range(&mut self, path: String, keep_existing: bool) {
        let entries = list(&self.datum("file-directory")["entries"]);
        let anchor = self.datum("file-selection-anchor").as_str().unwrap_or("");
        let Some(from) = entries
            .iter()
            .position(|item| item["relativePath"] == anchor)
        else {
            self.select_file(path, keep_existing);
            return;
        };
        let Some(to) = entries.iter().position(|item| item["relativePath"] == path) else {
            return;
        };
        let selection = entries[from.min(to)..=from.max(to)]
            .iter()
            .map(|item| str_at(item, "relativePath").to_owned())
            .collect::<Vec<_>>();
        if !keep_existing {
            self.file_selection.clear();
        }
        for path in selection {
            if !self.file_selection.contains(&path) {
                self.file_selection.push(path);
            }
        }
    }

    fn file_activate(&mut self, path: String, folder: bool) {
        if folder {
            self.open_folder(path);
        } else {
            let args = self.file_args(&path);
            self.call(format!("file-open:{args}"), "open_remote_entry", args);
        }
    }

    fn file_delete(&mut self) {
        let paths = self.file_selection.clone();
        let page = self.file_args("");
        self.ask(self.tr("删除所选项目？"),self.tr("此操作无法撤销。"),move |s|{
            if paths.len()==1{
                s.call("refresh-files","delete_remote_entry",json!({"peerId":page["peerId"],"shareId":page["shareId"],"relativePath":paths[0]}));
            }else{
                s.call("files-deleted","delete_remote_entries",json!({"peerId":page["peerId"],"shareId":page["shareId"],"paths":paths}));
            }
        });
    }

    fn file_rename(&mut self) {
        if let Some(path) = self.file_selection.first().cloned() {
            self.field("file-name", path.rsplit('/').next().unwrap_or(""));
            self.dialog_value = json!(path);
            self.modal = "file-rename";
        }
    }

    fn file_upload_paths(&self, directory: &str, paths: &[std::path::PathBuf]) {
        let paths: Vec<_> = paths.iter().filter_map(|path| path.to_str()).collect();
        if !self.file_writable || paths.is_empty() {
            return;
        }
        let mut args = self.file_args(directory);
        args["paths"] = json!(paths);
        self.call("refresh-file-transfers", "start_remote_upload_paths", args);
    }

    fn file_upload(&self, folder: bool) {
        let mut args = self.file_args(&self.file_path);
        args["folder"] = json!(folder);
        self.call("refresh-file-transfers", "start_remote_upload", args);
    }

    pub(super) fn file_download(&self) {
        self.call("refresh-file-transfers","start_remote_download_entries",json!({
            "peerId":self.file_peer,"shareId":self.file_share,"relativePaths":self.file_selection,
        }));
    }

    fn toggle_all_files(&mut self) {
        let paths: Vec<_> = list(&self.datum("file-directory")["entries"])
            .iter()
            .filter_map(|entry| entry["relativePath"].as_str().map(str::to_owned))
            .collect();
        self.file_selection = if self.file_selection.len() == paths.len() {
            Vec::new()
        } else {
            paths
        };
    }

    pub(super) fn file_keyboard(&mut self, event: &KeyEvent) -> bool {
        if self.page != Page::Files || !self.modal.is_empty() {
            return false;
        }
        if event.is_command('a') {
            self.toggle_all_files();
            return true;
        }
        if self.file_selection.is_empty() {
            return false;
        }
        match event.key {
            Key::Enter if self.file_selection.len() == 1 => {
                let path = self.file_selection[0].clone();
                let folder = list(&self.datum("file-directory")["entries"])
                    .iter()
                    .any(|item| item["relativePath"] == path && item["kind"] == "folder");
                self.file_activate(path, folder);
            }
            Key::Delete if self.file_writable => self.file_delete(),
            Key::Function(2) if self.file_writable => self.file_rename(),
            _ => return false,
        }
        true
    }
}

fn folder_tree(s: &State, t: Theme, visible: &mut Vec<El>, parent: &str, depth: u8) {
    if depth >= 12 {
        return;
    }
    for folder in list(&s.datum("file-tree")[parent]) {
        let path = str_at(folder, "relativePath");
        if path == parent || path.is_empty() {
            continue;
        }
        let selected = s.file_path == path;
        let expand = s.file_path.starts_with(&format!("{path}/"))
            || list(s.datum("file-tree-expanded"))
                .iter()
                .any(|item| item == path);
        let destination = path.to_owned();
        let expansion_path = destination.clone();
        let label = str_at(folder, "name").to_owned();
        let selected_color = if selected { t.accent_text } else { t.secondary };
        visible.push(
            row()
                .w_full()
                .h(34.0)
                .center_y()
                .gap(6.0)
                .pl(7.0 + f32::from(depth) * 8.0)
                .radius(7.0)
                .fill(if selected {
                    t.accent_soft
                } else {
                    rune::Color::TRANSPARENT
                })
                .hover(t.hover)
                .label(label.clone())
                .role("button")
                .on_press(move |s: &mut State| s.open_folder(destination.clone()))
                .child(
                    row()
                        .size(15.0, 24.0)
                        .center_y()
                        .justify_center()
                        .label(s.tr(if expand { "收起" } else { "展开" }))
                        .role("button")
                        .on_press(move |s: &mut State| {
                            s.toggle_tree_folder(expansion_path.clone(), expand)
                        })
                        .child(icon(
                            if expand { "CaretDown" } else { "CaretRight" },
                            12.0,
                            selected_color,
                            false,
                        )),
                )
                .child(icon(
                    if expand { "FolderOpen" } else { "Folder" },
                    15.0,
                    selected_color,
                    selected,
                ))
                .child(
                    label_text(
                        label,
                        12.0,
                        if selected { 650.0 } else { 400.0 },
                        selected_color,
                    )
                    .min_w(0.0)
                    .max_lines(1),
                ),
        );
        if expand {
            folder_tree(s, t, visible, path, depth + 1);
        }
    }
}

pub(super) fn view(s: &State, t: Theme) -> El {
    let state = s.datum("file-state");
    let devices = list(&state["devices"]);
    let shares = list(s.datum("file-shares"));
    let directory = s.datum("file-directory");
    let entries = list(&directory["entries"]);
    let connected = devices.iter().find(|value| value["id"] == s.file_peer);
    let device_name = connected.map_or("", |item| str_at(item, "name"));
    let show_details = s.file_layout != "compact" && s.file_layout != "grid";
    let in_share = !s.file_share.is_empty();
    let current_share = shares.iter().find(|item| item["id"] == s.file_share);
    let mut nav = col().gap(4.0);
    if devices.is_empty() {
        nav = nav.child(copy(t, s.tr("暂无已连接设备")));
    }
    if connected.is_some() {
        for share in shares {
            let key = id(share);
            let active = s.file_share == key;
            let writable = flag(share, "writable");
            let name = str_at(share, "name");
            nav = nav.child(
                row()
                    .key(format!("file-share-{key}"))
                    .w_full()
                    .h(31.0)
                    .px(6.0)
                    .center_y()
                    .gap(5.0)
                    .radius(6.0)
                    .hover(t.hover)
                    .label(name.to_owned())
                    .role("button")
                    .on_press(move |s: &mut State| s.open_share(key.clone(), writable))
                    .child(
                        icon("CaretRight", 12.0, t.muted, false)
                            .rotate(if active {
                                std::f32::consts::FRAC_PI_2
                            } else {
                                0.0
                            })
                            .rotate_motion(rune::Spring::new(0.21, 0.08)),
                    )
                    .child(icon(
                        if active { "FolderOpen" } else { "Folder" },
                        15.0,
                        if active { t.accent_text } else { t.muted },
                        false,
                    ))
                    .child(label_text(name, 12.0, 450.0, t.secondary).max_lines(1)),
            );
            if active {
                let mut visible = Vec::new();
                folder_tree(s, t, &mut visible, "", 1);
                nav = nav.children(visible);
            }
        }
    }
    if !list(s.datum("system-folders")).is_empty() {
        nav = nav
            .child(line(t))
            .child(heading(t, s.tr("系统文件夹"), 14.0));
        for folder in list(s.datum("system-folders")) {
            let key = id(folder);
            let remove_id = key.clone();
            nav = nav.child(
                row()
                    .gap(4.0)
                    .center_y()
                    .child(
                        segment(t, str_at(folder, "name"), false, move |s| {
                            s.call("system-folders", "open_system_folder", json!({"id":key}))
                        })
                        .grow(1.0),
                    )
                    .child(icon_button(t, s.tr("移除"), "X", move |s| {
                        let folder_id = remove_id.clone();
                        s.ask(s.tr("移除系统文件夹？"), "", move |s| {
                            s.call(
                                "refresh-system-folders",
                                "remove_system_folder",
                                json!({"id":folder_id}),
                            )
                        });
                    })),
            );
        }
        nav = nav.child(button(t, s.tr("恢复文件"), Button::Quiet, |s| {
            s.retrieve("open_system_folder_recovery")
        }));
    }
    let search_hint = current_share.map_or_else(
        || s.tr("搜索当前目录"),
        |share| {
            format!(
                "{} {}",
                s.tr("搜索"),
                s.file_path
                    .rsplit('/')
                    .next()
                    .filter(|name| !name.is_empty())
                    .unwrap_or_else(|| str_at(share, "name"))
            )
        },
    );
    let titlebar = row()
        .w_full()
        .h(76.0)
        .px(28.0)
        .center_y()
        .gap(12.0)
        .child(heading(
            t,
            s.tr("远程文件"),
            if t.short { 25.0 } else { 28.0 },
        ))
        .child(
            row()
                .h(38.0)
                .px(12.0)
                .gap(7.0)
                .center_y()
                .radius(9.0)
                .fill(t.raised)
                .border(1.0, t.strong_border)
                .hover(t.hover)
                .jelly()
                .label(s.tr("选择设备"))
                .role("button")
                .on_press(|s: &mut State| s.modal = "file-devices")
                .disabled(devices.is_empty())
                .child(icon("Monitor", 16.0, t.secondary, false))
                .child(label_text(
                    if connected.is_some() {
                        device_name.to_owned()
                    } else {
                        s.tr("没有已连接桌面")
                    },
                    14.0,
                    475.0,
                    t.text,
                ))
                .child(if connected.is_some() {
                    dot(t.success)
                } else {
                    el()
                })
                .child(if connected.is_some() {
                    label_text(s.tr("在线"), 11.0, 500.0, t.success)
                } else {
                    el()
                })
                .child(icon("CaretDown", 12.0, t.secondary, false)),
        )
        .child(el().grow(1.0))
        .child(
            row()
                .gap(6.0)
                .center_y()
                .h(38.0)
                .px(8.0)
                .radius(9.0)
                .border(1.0, t.strong_border)
                .child(icon("MagnifyingGlass", 16.0, t.muted, false))
                .child(
                    field(s, t, "file-search", search_hint, false)
                        .w(if t.narrow { 145.0 } else { 265.0 })
                        .px(2.0)
                        .border(0.0, t.border)
                        .on_submit(|s: &mut State, _| s.read_directory(None))
                        .on_input_change(|s: &mut State, _| s.schedule_file_search()),
                )
                .disabled(!in_share),
        )
        .child(
            icon_button(t, s.tr("刷新"), "ArrowClockwise", |s| {
                if s.file_share.is_empty() {
                    s.refresh();
                } else {
                    s.read_directory(None);
                }
            })
            .border(1.0, t.strong_border)
            .px(8.0),
        );
    let mut controls = row().w_full().h(55.0).gap(2.0).px(10.0).center_y();
    controls = controls
        .child(
            icon_button(t, s.tr("后退"), "ArrowLeft", |s| s.history(-1))
                .disabled(s.file_history_index == 0),
        )
        .child(
            icon_button(t, s.tr("前进"), "ArrowRight", |s| s.history(1))
                .disabled(s.file_history_index + 1 >= s.file_history.len()),
        )
        .child(
            icon_button(t, s.tr("上一级"), "ArrowUp", |s| {
                let parent = s
                    .file_path
                    .rsplit_once('/')
                    .map_or("", |(parent, _)| parent)
                    .to_owned();
                s.open_folder(parent);
            })
            .disabled(s.file_path.is_empty()),
        );
    let mut crumbs = row().gap(4.0).center_y().min_w(0.0).grow(1.0);
    if in_share {
        let name = current_share.map_or("", |share| str_at(share, "name"));
        crumbs = crumbs.child(segment(t, name, s.file_path.is_empty(), |s| {
            s.open_folder(String::new())
        }));
        let mut full_path = String::new();
        for segment_name in s.file_path.split('/').filter(|item| !item.is_empty()) {
            if !full_path.is_empty() {
                full_path.push('/');
            }
            full_path.push_str(segment_name);
            let current = full_path.clone();
            crumbs = crumbs
                .child(icon("CaretRight", 12.0, t.muted, false))
                .child(segment(t, segment_name, s.file_path == current, move |s| {
                    s.open_folder(current.clone())
                }));
        }
    } else {
        crumbs = crumbs.child(copy(t, device_name).max_lines(1));
    }
    controls = controls.child(crumbs);
    let mut commands = row().gap(2.0).pl(4.0).center_y();
    if in_share {
        commands = commands
            .child(icon_button(t, s.tr("系统文件夹"), "Folder", |s| {
                s.modal = "file-system"
            }))
            .child(
                icon_button(t, s.tr("上传文件"), "UploadSimple", |s| {
                    s.file_upload(false)
                })
                .disabled(!s.file_writable),
            )
            .child(
                icon_button(t, s.tr("上传文件夹"), "CaretDown", |s| {
                    s.modal = "file-upload"
                })
                .disabled(!s.file_writable)
                .w(23.0),
            )
            .child(
                icon_button(t, s.tr("新建文件夹"), "FolderPlus", |s| {
                    s.field("file-name", "");
                    s.modal = "file-create";
                })
                .disabled(!s.file_writable),
            );
        if !s.file_selection.is_empty() {
            commands = commands
                .child(icon_button(t, s.tr("下载"), "DownloadSimple", |s| {
                    s.file_download()
                }))
                .child(
                    icon_button(t, s.tr("重命名"), "PencilSimple", State::file_rename)
                        .disabled(!s.file_writable || s.file_selection.len() != 1),
                );
        }
        commands = commands
            .child(icon_button(t, s.tr("更多操作"), "DotsThree", |s| {
                s.modal = "file-more"
            }))
            .child(el().w(1.0).h(25.0).mx(5.0).fill(t.border))
            .child(icon_button(
                t,
                s.tr("排序"),
                if s.file_sort_direction == "ascending" {
                    "ArrowUp"
                } else {
                    "ArrowDown"
                },
                |s| s.modal = "file-sort",
            ))
            .child(label_text(s.tr("查看"), 11.0, 450.0, t.muted))
            .child(
                row()
                    .gap(0.0)
                    .h(35.0)
                    .px(2.0)
                    .center_y()
                    .radius(6.0)
                    .border(1.0, t.border)
                    .children(
                        [
                            ("details", "详细信息", "ListBullets"),
                            ("compact", "紧凑列表", "List"),
                            ("grid", "大图标", "SquaresFour"),
                        ]
                        .into_iter()
                        .map(|(mode, label, symbol)| {
                            let active = s.file_layout == mode
                                || (s.file_layout.is_empty() && mode == "details");
                            icon_button(t, s.tr(label), symbol, move |s| s.file_view_mode(mode))
                                .size(29.0, 28.0)
                                .px(0.0)
                                .radius(5.0)
                                .fill(if active {
                                    t.accent_soft
                                } else {
                                    rune::Color::TRANSPARENT
                                })
                        }),
                    ),
            );
    } else {
        commands = commands
            .child(icon_button(t, s.tr("传输任务"), "List", open_file_jobs))
            .child(icon_button(t, s.tr("共享设置"), "Gear", open_file_settings));
    }
    let mut browser = col().w_full();
    for edit in list(s.datum("file-edits"))
        .iter()
        .filter(|edit| edit["peerId"] == s.file_peer && edit["shareId"] == s.file_share)
    {
        let args = edit.clone();
        browser = browser.child(card(t).child(item_row(
            t,
            s.tr("远程编辑"),
            str_at(edit, "relativePath"),
            button(t, s.tr("停止编辑"), Button::Secondary, move |s| {
                s.call(
                    format!("file-stop:{args}"),
                    "stop_remote_edit",
                    args.clone(),
                )
            }),
        )));
    }
    if !in_share {
        browser = browser.child(empty(
            t,
            "FolderOpen",
            s.tr(if connected.is_some() {
                "选择一个共享文件夹"
            } else {
                "选择一台设备"
            }),
            s.tr(if devices.is_empty() {
                "请先在设置中连接设备"
            } else {
                "浏览同一局域网中其他设备共享的文件夹"
            }),
        ));
    } else if entries.is_empty() && !s.file_page_waiting {
        browser = browser.child(if s.file_page_failed {
            col()
                .items_center()
                .py(20.0)
                .gap(10.0)
                .child(copy(t, s.tr("读取目录失败")))
                .child(button(t, s.tr("刷新"), Button::Secondary, |s| {
                    s.read_directory(None)
                }))
        } else {
            empty(t, "FolderOpen", s.tr("此文件夹为空"), "")
        });
    }
    if in_share && show_details {
        let all_selected = !entries.is_empty() && s.file_selection.len() == entries.len();
        let mut table_header = row()
            .h(34.0)
            .w_full()
            .px(10.0)
            .gap(5.0)
            .center_y()
            .fill(t.sidebar)
            .child(row().w(27.0).center_y().pl(2.0).child(file_checkbox(
                t,
                s.tr("选择全部"),
                all_selected,
                State::toggle_all_files,
            )));
        for (key, label, width) in [
            ("name", "名称", 0.0),
            ("modified", "修改日期", 175.0),
            ("type", "类型", 138.0),
            ("size", "大小", 69.0),
        ] {
            let active = s.file_sort == key || (s.file_sort.is_empty() && key == "modified");
            let ascending = s.file_sort_direction == "ascending";
            let cell = row()
                .h(32.0)
                .px(5.0)
                .gap(5.0)
                .center_y()
                .hover(t.hover)
                .label(s.tr(label))
                .role("button")
                .on_press(move |s: &mut State| sort_remote(s, key))
                .child(label_text(
                    s.tr(label),
                    11.0,
                    if active { 550.0 } else { 450.0 },
                    t.secondary,
                ))
                .child(if active {
                    icon("ArrowDown", 13.0, t.accent_text, false)
                        .rotate(if ascending { std::f32::consts::PI } else { 0.0 })
                        .rotate_motion(rune::Curve::tween(0.17, rune::Easing::EASE_OUT))
                } else {
                    el()
                });
            table_header = table_header.child(if width == 0.0 {
                cell.grow(1.0)
            } else {
                cell.w(width)
            });
        }
        browser = browser.child(table_header);
    }
    if !entries.is_empty() {
        browser = browser.child(virtual_file_rows(s, t, entries.len(), show_details));
    }
    if s.file_page_waiting {
        browser = browser.child(
            row()
                .justify_center()
                .py(8.0)
                .child(copy(t, s.tr("正在加载…"))),
        );
    } else if let Some(cursor) = directory["nextCursor"].as_str().map(str::to_owned) {
        browser = browser.child(row().justify_center().py(8.0).child(button(
            t,
            s.tr("加载更多"),
            Button::Secondary,
            move |s| s.read_directory(Some(cursor.clone())),
        )));
    }
    if in_share && s.file_writable {
        browser = browser.on_drop_files(|s: &mut State, paths, _| {
            s.file_upload_paths(&s.file_path, paths);
        });
    }
    col()
        .w_full()
        .min_h(0.0)
        .min_w(0.0)
        .child(titlebar)
        .child(line(t))
        .child(controls.child(commands))
        .child(line(t))
        .child(
            row()
                .w_full()
                .min_h(0.0)
                .grow(1.0)
                .child(file_subnav(s, t, device_name, nav))
                .child(el().w(1.0).h_full().fill(t.border))
                .child(
                    col()
                        .grow(1.0)
                        .min_w(0.0)
                        .h_full()
                        .min_h(0.0)
                        .child(
                            scroller(browser)
                                .key(format!("file-scroll-{}", s.file_view_revision))
                                .grow(1.0),
                        )
                        .child(file_activity(s, t)),
                ),
        )
        .child(line(t))
        .child(
            row()
                .h(29.0)
                .px(12.0)
                .center_y()
                .justify_between()
                .child(copy(
                    t,
                    s.tr("{count} 项")
                        .replace("{count}", &entries.len().to_string()),
                ))
                .child(copy(
                    t,
                    if in_share {
                        s.tr(if s.file_writable {
                            "可读写"
                        } else {
                            "只读"
                        })
                    } else {
                        String::new()
                    },
                )),
        )
}

fn file_activity(s: &State, t: Theme) -> El {
    let tasks = list(s.datum("file-transfers"));
    if tasks.is_empty() {
        return el();
    }
    let collapsed = s
        .datum("file-activity-collapsed")
        .as_bool()
        .unwrap_or(false);
    let active = tasks
        .iter()
        .filter(|task| task["status"] == "transferring")
        .count();
    let heading = if active == 0 {
        s.tr("传输任务")
    } else {
        format!("{} · {active}", s.tr("传输任务"))
    };
    let panel = card(t)
        .key("file-activity")
        .sheet_in()
        .w(350.0)
        .clip_rounded(12.0)
        .box_shadow(panel_shadow(t));
    let mut panel = panel.child(
        row()
            .w_full()
            .h(44.0)
            .px(11.0)
            .gap(7.0)
            .center_y()
            .hover(t.hover)
            .role("button")
            .label(s.tr(if collapsed { "展开" } else { "收起" }))
            .on_press(move |s: &mut State| {
                s.store("file-activity-collapsed", Value::Bool(!collapsed))
            })
            .child(icon("ListBullets", 16.0, t.secondary, false))
            .child(strong(t, heading).grow(1.0))
            .child(copy(t, s.tr(if collapsed { "展开" } else { "收起" })))
            .child(
                icon("CaretDown", 13.0, t.muted, false)
                    .rotate(if collapsed { std::f32::consts::PI } else { 0.0 })
                    .rotate_motion(rune::Curve::tween(0.17, rune::Easing::EASE_OUT)),
            ),
    );
    if !collapsed {
        let sorted = tasks
            .iter()
            .filter(|task| task["status"] == "transferring")
            .chain(tasks.iter().filter(|task| task["status"] != "transferring"));
        for task in sorted.take(5) {
            let id = id(task);
            let active = task["status"] == "transferring";
            let total = num(task, "totalBytes");
            let current = num(task, "bytesTransferred");
            let progress = (current as f32 / total.max(1) as f32).clamp(0.0, 1.0);
            let tone = match str_at(task, "status") {
                "failed" => t.danger,
                "completed" => t.success,
                "cancelled" => t.muted,
                _ => t.accent,
            };
            let caption = match str_at(task, "status") {
                "failed" => str_at(task, "error").to_owned(),
                "completed" => s.tr("已完成"),
                "cancelled" => s.tr("已取消"),
                _ => format!(
                    "{} / {}",
                    file_size(current),
                    if total == 0 {
                        s.tr("正在准备…")
                    } else {
                        file_size(total)
                    }
                ),
            };
            panel = panel.child(line(t)).child(
                row()
                    .key(format!("file-transfer-{id}"))
                    .h(57.0)
                    .px(11.0)
                    .gap(8.0)
                    .center_y()
                    .child(icon(
                        if task["direction"] == "upload" {
                            "UploadSimple"
                        } else {
                            "DownloadSimple"
                        },
                        16.0,
                        tone,
                        false,
                    ))
                    .child(
                        col()
                            .grow(1.0)
                            .min_w(0.0)
                            .gap(3.0)
                            .child(
                                label_text(str_at(task, "name"), 12.0, 550.0, t.text).max_lines(1),
                            )
                            .child(label_text(caption, 11.0, 400.0, t.muted).max_lines(1))
                            .child(
                                row()
                                    .w_full()
                                    .h(3.0)
                                    .clip_rounded(2.0)
                                    .fill(t.border)
                                    .child(
                                        el().w_frac(progress).h_full().fill(tone).progress_motion(),
                                    ),
                            ),
                    )
                    .child(if active {
                        button(t, s.tr("取消"), Button::Quiet, move |s| {
                            s.call(
                                "refresh-file-transfers",
                                "cancel_remote_file_transfer",
                                json!({"id":id}),
                            )
                        })
                    } else {
                        el()
                    }),
            );
        }
    }
    col()
        .absolute(0.0, 0.0)
        .w_full()
        .h_full()
        .items_end()
        .justify_end()
        .px(14.0)
        .pb(14.0)
        .child(panel)
}

fn thumbnail_candidate(entry: &Value) -> bool {
    entry["kind"] == "file"
        && str_at(entry, "name")
            .rsplit_once('.')
            .is_some_and(|(_, extension)| {
                matches!(
                    extension.to_ascii_lowercase().as_str(),
                    "jpg"
                        | "jpeg"
                        | "png"
                        | "webp"
                        | "gif"
                        | "heic"
                        | "heif"
                        | "tiff"
                        | "bmp"
                        | "pdf"
                )
            })
}

fn directory_entry(s: &State, index: usize) -> &Value {
    list(&s.datum("file-directory")["entries"])
        .get(index)
        .unwrap_or(&Value::Null)
}

fn directory_entry_key(s: &State, index: usize) -> Cow<'_, str> {
    if let Some(path) = directory_entry(s, index)["relativePath"].as_str() {
        Cow::Borrowed(path)
    } else {
        Cow::Owned(index.to_string())
    }
}

fn virtual_file_rows(s: &State, t: Theme, count: usize, details: bool) -> El {
    let revision = s.file_view_revision;
    let row_height = if details { 43.0 } else { 34.0 };
    let layout = col().w_full();
    let layout = if s.file_layout == "grid" {
        layout.px(8.0).gap(8.0).virtual_grid(
            count,
            (106.0, 84.0),
            directory_entry_key,
            move |s, index| file_entry(s, t, directory_entry(s, index), true, false),
        )
    } else {
        layout
            .growth(rune::GrowthSpec::default())
            .virtual_rows(count, row_height, directory_entry_key, move |s, index| {
                file_entry(s, t, directory_entry(s, index), false, details)
            })
            .virtual_row_heights(move |_: &State, _| row_height)
    };
    layout
        .virtual_rows_version(revision)
        .virtual_rows_append_only()
        .on_visible_rows(move |s: &mut State, range| s.file_visible_rows(range, revision))
}

fn open_file_jobs(s: &mut State) {
    s.modal = "file-jobs";
    s.call("file-transfers", "list_remote_file_transfers", Value::Null);
}

fn open_file_settings(s: &mut State) {
    s.settings_tab = "files";
    s.navigate(Page::Settings);
}

fn file_type(s: &State, entry: &Value) -> String {
    if entry["kind"] == "folder" {
        s.tr("文件夹")
    } else if let Some((_, extension)) = str_at(entry, "name").rsplit_once('.') {
        format!("{} {}", extension.to_uppercase(), s.tr("文件"))
    } else {
        s.tr("文件")
    }
}

fn file_size(size: u64) -> String {
    for (unit, scale) in [
        ("TB", 1_u64 << 40),
        ("GB", 1 << 30),
        ("MB", 1 << 20),
        ("KB", 1 << 10),
    ] {
        if size >= scale {
            let value = size as f64 / scale as f64;
            return if value >= 10.0 {
                format!("{value:.0} {unit}")
            } else {
                format!("{value:.1} {unit}")
            };
        }
    }
    format!("{size} B")
}

fn sort_remote(s: &mut State, key: &'static str) {
    let current = if s.file_sort.is_empty() {
        "modified"
    } else {
        s.file_sort
    };
    s.file_sort_direction = if current == key {
        if s.file_sort_direction == "ascending" {
            "descending"
        } else {
            "ascending"
        }
    } else if matches!(key, "name" | "type") {
        "ascending"
    } else {
        "descending"
    };
    s.file_sort = key;
    s.modal = "";
    s.read_directory(None);
}

fn file_checkbox(
    t: Theme,
    label: String,
    selected: bool,
    on_press: impl Fn(&mut State) + 'static,
) -> El {
    row()
        .size(15.0, 15.0)
        .center_y()
        .justify_center()
        .radius(4.0)
        .border(1.0, if selected { t.accent } else { t.strong_border })
        .fill(if selected { t.accent } else { t.raised })
        .label(label)
        .role("checkbox")
        .on_press(on_press)
        .child(if selected {
            icon("Check", 11.0, rune::Color::WHITE, false)
        } else {
            el()
        })
}

fn file_subnav(s: &State, t: Theme, name: &str, body: El) -> El {
    col()
        .w(194.0)
        .h_full()
        .min_h(0.0)
        .fill(t.sidebar)
        .child(
            row()
                .w_full()
                .h(49.0)
                .px(13.0)
                .gap(7.0)
                .center_y()
                .child(icon("Monitor", 15.0, t.secondary, false))
                .child(
                    label_text(
                        if name.is_empty() {
                            s.tr("设备")
                        } else {
                            name.to_owned()
                        },
                        12.0,
                        630.0,
                        t.text,
                    )
                    .grow(1.0)
                    .min_w(0.0)
                    .max_lines(1),
                )
                .child(if name.is_empty() {
                    el()
                } else {
                    dot(t.success)
                }),
        )
        .child(line(t))
        .child(scroller(col().px(7.0).pt(6.0).child(body)).grow(1.0))
        .child(line(t))
        .child(
            row()
                .w_full()
                .h(36.0)
                .px(13.0)
                .center_y()
                .justify_between()
                .child(label_text(s.tr("远程共享"), 11.0, 450.0, t.muted))
                .child(label_text(
                    s.tr("{count} 个位置")
                        .replace("{count}", &list(s.datum("file-shares")).len().to_string()),
                    11.0,
                    450.0,
                    t.muted,
                )),
        )
}

fn remote_thumbnail(file: &str) -> Option<El> {
    use std::{cell::RefCell, collections::VecDeque};
    thread_local! {
        static THUMBNAILS: RefCell<VecDeque<(String,rune::Pixels)>> = const { RefCell::new(VecDeque::new()) };
    }
    THUMBNAILS.with(|cache| {
        let mut cache = cache.borrow_mut();
        let pixels = if let Some(index) = cache.iter().position(|(key, _)| key == file) {
            let pair = cache.remove(index)?;
            let pixels = pair.1.clone();
            cache.push_back(pair);
            pixels
        } else {
            let file_handle = std::fs::File::open(file).ok()?;
            if file_handle.metadata().ok()?.len() > 4 * 1024 * 1024 {
                return None;
            }
            let mut reader = image::ImageReader::with_format(
                std::io::BufReader::new(file_handle),
                image::ImageFormat::Png,
            );
            let mut limits = image::Limits::default();
            limits.max_image_width = Some(1024);
            limits.max_image_height = Some(1024);
            limits.max_alloc = Some(8 * 1024 * 1024);
            reader.limits(limits);
            let image = reader.decode().ok()?.into_rgba8();
            let pixels = rune::Pixels::from_rgba(image.width(), image.height(), image.into_raw());
            if cache.len() >= 48 {
                cache.pop_front();
            }
            cache.push_back((file.to_owned(), pixels.clone()));
            pixels
        };
        Some(
            el().size(67.0, 42.0)
                .pixels_fit(&pixels, rune::SurfaceFit::Fit),
        )
    })
}

fn file_entry(s: &State, t: Theme, entry: &Value, grid: bool, details: bool) -> El {
    let path = str_at(entry, "relativePath").to_owned();
    let open_path = path.clone();
    let drag_path = path.clone();
    let menu_path = path.clone();
    let drop_path = path.clone();
    let selected = s.file_selection.contains(&path);
    let folder = entry["kind"] == "folder";
    let icon_name = if folder {
        "Folder"
    } else {
        match str_at(entry, "name")
            .rsplit_once('.')
            .map(|(_, extension)| extension.to_ascii_lowercase())
            .as_deref()
        {
            Some("png" | "jpeg" | "jpg" | "webp" | "gif" | "bmp" | "heic" | "tiff") => "FileImage",
            _ => "FileText",
        }
    };
    let file_color = rune::hex("#f7a700").unwrap_or(t.accent);
    let name = str_at(entry, "name").to_owned();
    let select = move |s: &mut State, tx: &mut Tx| {
        if tx.mods().shift {
            s.select_file_range(path.clone(), tx.mods().cmd);
        } else {
            s.select_file(path.clone(), tx.mods().cmd);
        }
    };
    let open = move |s: &mut State| s.file_activate(open_path.clone(), folder);
    let drag_over = s.datum("file-drop-target").as_str() == Some(drop_path.as_str());
    let background = if selected || drag_over {
        t.accent_soft
    } else {
        t.surface
    };
    let hover = if selected || drag_over {
        t.selected_row
    } else {
        t.hover
    };
    let drop_hover = drop_path.clone();
    let drop = move |node: El| {
        if !folder || !s.file_writable {
            return node;
        }
        node.on_drop_files(move |s: &mut State, paths, _| {
            s.data.remove("file-drop-target");
            s.file_upload_paths(&drop_path, paths);
        })
        .on_drop_hover(move |s: &mut State, over, _| {
            if over {
                s.store("file-drop-target", json!(drop_hover));
            } else if s.datum("file-drop-target").as_str() == Some(drop_hover.as_str()) {
                s.data.remove("file-drop-target");
            }
        })
    };
    let drag_name = name.clone();
    let drag = move |s: &State| {
        Some(
            s.host
                .remote_drag(&drag_name, &s.file_peer, &s.file_share, &drag_path),
        )
    };
    let menu = move |s: &mut State, press: rune::PointerPress, tx: &mut Tx| {
        if !rune::popup_menu_supported() {
            return;
        }
        if !s.file_selection.contains(&menu_path) {
            s.select_file(menu_path.clone(), false);
        }
        let path = menu_path.clone();
        let single = s.file_selection.len() == 1;
        let menu = rune::PopupMenu::new()
            .item(rune::PopupItem::new("open", s.tr("打开")).enabled(single))
            .item(rune::PopupItem::new("download", s.tr("下载")))
            .item(rune::PopupItem::new("copy", s.tr("复制名称")))
            .separator()
            .item(rune::PopupItem::new("rename", s.tr("重命名")).enabled(single && s.file_writable))
            .item(rune::PopupItem::new("delete", s.tr("删除")).enabled(s.file_writable));
        tx.popup_menu(
            menu,
            press,
            move |s: &mut State, pick, tx: &mut Tx| match pick {
                Some("open") => s.file_activate(path.clone(), folder),
                Some("copy") => tx.copy(path.rsplit('/').next().unwrap_or("").to_owned()),
                Some("download") => s.file_download(),
                Some("rename") => s.file_rename(),
                Some("delete") => s.file_delete(),
                _ => {}
            },
        );
    };
    let file_preview = if grid {
        s.datum(&format!(
            "file-thumb:{}:{}",
            s.file_thumbnail_generation,
            str_at(entry, "relativePath")
        ))
        .as_str()
        .and_then(remote_thumbnail)
    } else {
        None
    };
    if grid {
        return drop(
            col()
                .w(106.0)
                .h(84.0)
                .items_center()
                .justify_center()
                .px(5.0)
                .gap(7.0)
                .radius(7.0)
                .fill(background)
                .hover(hover)
                .label(name.clone())
                .role("button")
                .on_press(select)
                .on_double_press(open)
                .on_secondary_press(menu)
                .drag_out(drag)
                .child(file_preview.unwrap_or_else(|| icon(icon_name, 32.0, t.accent, folder)))
                .child(copy(t, name).max_lines(1)),
        );
    }
    let checkbox_path = str_at(entry, "relativePath").to_owned();
    let mut item = row()
        .w_full()
        .h(if details { 42.0 } else { 33.0 })
        .center_y()
        .gap(8.0)
        .px(12.0)
        .fill(background)
        .hover(hover)
        .child(file_checkbox(t, s.tr("选择"), selected, move |s| {
            s.select_file(checkbox_path.clone(), true)
        }))
        .label(name.clone())
        .role("button")
        .on_press(select)
        .on_double_press(open)
        .on_secondary_press(menu)
        .drag_out(drag)
        .child(
            row()
                .grow(1.0)
                .min_w(0.0)
                .gap(8.0)
                .center_y()
                .child(icon(icon_name, 17.0, file_color, folder))
                .child(label_text(name, 13.0, 520.0, t.text).max_lines(1)),
        );
    if details {
        item = item
            .child(copy(t, time(entry, "modifiedAtMs").replace('-', "/")).w(170.0))
            .child(copy(t, file_type(s, entry)).w(135.0).max_lines(1))
            .child(
                copy(
                    t,
                    if folder {
                        "—".to_owned()
                    } else {
                        file_size(num(entry, "size"))
                    },
                )
                .w(67.0),
            );
    }
    col().w_full().child(drop(item)).child(line(t))
}

impl State {
    pub(super) fn apply_print_jobs(&mut self, value: Value) {
        if num(&value, "revision") >= num(self.datum("print-jobs"), "revision") {
            self.store("print-jobs", value);
        }
    }

    fn printer_request(&mut self, action: &str, command: &str, identifier: &str, args: Value) {
        if matches!(action, "jobs" | "open-jobs") {
            self.store("print-jobs-loading", Value::Bool(true));
        } else {
            self.store("printer-busy", json!(identifier));
        }
        self.call(format!("printer:{action}"), command, args);
    }

    pub(super) fn printer_reply(&mut self, tag: &str, result: Result<Value, String>) {
        let jobs = matches!(tag, "printer:jobs" | "printer:open-jobs");
        if jobs {
            self.data.remove("print-jobs-loading");
        } else if tag != "printer:initial" {
            self.data.remove("printer-busy");
        }
        match result {
            Err(error) => self.feedback(error, true),
            Ok(value) if jobs => {
                self.apply_print_jobs(value);
                if tag == "printer:open-jobs" {
                    let activity = self.datum("print-jobs");
                    self.print_tab = if list(&activity["received"]).is_empty()
                        && !list(&activity["sent"]).is_empty()
                    {
                        "sent"
                    } else {
                        "received"
                    };
                }
            }
            Ok(value) => {
                let has_error = tag == "printer:install"
                    && list(&value["queueBindings"])
                        .iter()
                        .any(|binding| binding["state"] == "failed");
                self.store("printers", value);
                let success = match tag {
                    "printer:publish" => "打印机已在局域网公开共享",
                    "printer:suspend" => "已停止共享打印机",
                    "printer:install" if has_error => "安装失败",
                    "printer:install" => "打印机已安装到系统",
                    "printer:remove" => "已从系统移除打印机",
                    _ => "",
                };
                if !success.is_empty() {
                    self.feedback(self.tr(success), has_error);
                }
                if tag == "printer:initial"
                    && self.page == Page::Printers
                    && self.open
                    && self.datum("printer-busy").is_null()
                {
                    self.printer_request(
                        "refresh",
                        "refresh_printer_sharing_state",
                        "refresh",
                        Value::Null,
                    );
                }
            }
        }
    }
}

fn printer_status(s: &State, status: &str, local: bool) -> String {
    s.tr(match status {
        "ready" => "就绪",
        "busy" => "正在打印",
        "offline" if local => "离线",
        _ if local => "状态未知",
        _ => "暂不可用",
    })
}

fn print_badge(t: Theme, title: impl Into<String>, symbol: &str, tone: rune::Color) -> El {
    row()
        .h(25.0)
        .px(9.0)
        .gap(5.0)
        .center_y()
        .radius(13.0)
        .fill(tone.alpha(0.13))
        .child(icon(symbol, 15.0, tone, false))
        .child(label_text(
            title,
            12.0,
            600.0,
            if tone == t.accent {
                t.accent_text
            } else {
                tone
            },
        ))
}

fn printer_icon(t: Theme, size: f32) -> El {
    row()
        .size(size, size)
        .center_y()
        .justify_center()
        .radius(11.0)
        .fill(t.accent_soft)
        .border(1.0, t.accent.alpha(0.16))
        .child(icon(
            "Printer",
            if size < 40.0 { 20.0 } else { 24.0 },
            t.accent_text,
            false,
        ))
}

fn print_section(s: &State, t: Theme, title: &str, count: usize, aside: &str, body: El) -> El {
    col()
        .w_full()
        .gap(12.0)
        .child(
            row()
                .w_full()
                .center_y()
                .gap(9.0)
                .justify_between()
                .child(
                    row()
                        .gap(9.0)
                        .center_y()
                        .child(heading(t, s.tr(title), 18.0))
                        .child(
                            row()
                                .px(8.0)
                                .py(2.0)
                                .radius(10.0)
                                .fill(t.accent_soft)
                                .border(1.0, t.accent.alpha(0.20))
                                .child(label_text(
                                    format!("{count} {}", s.tr("台")),
                                    12.0,
                                    400.0,
                                    t.accent_text,
                                )),
                        ),
                )
                .child(label_text(s.tr(aside), 12.0, 400.0, t.secondary)),
        )
        .child(body)
}

fn printer_row(t: Theme, title: &str, caption: String, control: El, shared: bool) -> El {
    row()
        .w_full()
        .min_h(78.0)
        .px(18.0)
        .gap(14.0)
        .center_y()
        .fill(if shared { t.selected_row } else { t.raised })
        .hover(if shared { t.selected_row } else { t.hover })
        .tint_motion()
        .child(printer_icon(t, 42.0))
        .child(
            col()
                .grow(1.0)
                .min_w(0.0)
                .gap(4.0)
                .child(label_text(title, 16.0, 650.0, t.text).max_lines(1))
                .child(label_text(caption, 12.0, 400.0, t.secondary).max_lines(1)),
        )
        .child(control)
}

pub(super) fn printers(s: &State, t: Theme) -> El {
    let snapshot = s.datum("printers");
    let local = list(&snapshot["localPrinters"]);
    let remote = list(&snapshot["remotePrinters"]);
    let hosting = flag(snapshot, "hostingSupported");
    let busy = s.datum("printer-busy").is_string();
    let jobs = s.datum("print-jobs");
    let active = list(&jobs["received"])
        .iter()
        .chain(list(&jobs["sent"]))
        .filter(|job| !matches!(str_at(job, "state"), "completed" | "failed" | "cancelled"))
        .count();
    let print_jobs = s.tr("打印任务");
    let mut jobs_button = row()
        .h(38.0)
        .center_y()
        .px(14.0)
        .gap(7.0)
        .radius(10.0)
        .fill(t.accent_soft)
        .border(1.0, t.accent.alpha(0.42))
        .hover(t.selected_row)
        .jelly()
        .role("button")
        .label(print_jobs.clone())
        .on_press(|s: &mut State| {
            s.modal = "file-jobs";
            s.printer_request("open-jobs", "get_print_job_activity", "", Value::Null);
        })
        .child(icon("List", 17.0, t.accent_text, false))
        .child(label_text(print_jobs, 15.0, 650.0, t.accent_text));
    if active > 0 {
        jobs_button = jobs_button.child(
            row()
                .h(18.0)
                .px(5.0)
                .center_y()
                .radius(9.0)
                .fill(t.accent)
                .child(label_text(
                    active.to_string(),
                    10.0,
                    650.0,
                    rune::Color::WHITE,
                )),
        );
    }
    let actions = row().center_y().gap(9.0).child(jobs_button).child(
        button_icon(
            t,
            s.tr("刷新"),
            Button::Secondary,
            "ArrowClockwise",
            |s| {
                s.printer_request(
                    "refresh",
                    "refresh_printer_sharing_state",
                    "refresh",
                    Value::Null,
                );
            },
        )
        .h(39.0)
        .px(14.0)
        .disabled(busy),
    );
    let mut body = col().w_full().gap(28.0);
    if snapshot.is_object() && !hosting {
        let warning = rune::Color::srgb(0xa96800);
        body=body.child(card(t).px(16.0).py(13.0).radius(12.0).border(1.0,warning.alpha(0.30)).fill(warning.alpha(0.10))
            .child(label_text(s.tr("当前平台暂不支持共享本机打印机；你仍可发现并安装其他设备共享的打印机。"),13.0,400.0,warning).wrap()));
    }
    let mut local_list = card(t).clip_rounded(14.0).box_shadow(panel_shadow(t));
    for (index, printer) in local.iter().enumerate() {
        let local_id = id(printer);
        let share = list(&snapshot["shares"]).iter().find(|share| {
            share["localPrinterId"] == printer["id"] && share["state"] == "published"
        });
        let shared = share.is_some();
        let row_busy = s.datum("printer-busy").as_str() == Some(local_id.as_str());
        let controls = if let Some(share) = share {
            let share_id = id(share);
            row()
                .gap(14.0)
                .center_y()
                .child(print_badge(
                    t,
                    s.tr("局域网共享中"),
                    "CheckCircle",
                    t.success,
                ))
                .child(
                    button_icon(
                        t,
                        s.tr(if row_busy {
                            "处理中…"
                        } else {
                            "停止共享"
                        }),
                        Button::Danger,
                        "Link",
                        move |s| {
                            s.printer_request(
                                "suspend",
                                "suspend_printer_share",
                                &local_id,
                                json!({"shareId":share_id}),
                            );
                        },
                    )
                    .min_w(106.0)
                    .disabled(busy || !hosting),
                )
        } else {
            button_icon(
                t,
                s.tr(if row_busy { "处理中…" } else { "共享" }),
                Button::Outline,
                "Link",
                move |s| {
                    s.printer_request(
                        "publish",
                        "publish_printer",
                        &local_id,
                        json!({"localPrinterId":local_id}),
                    );
                },
            )
            .min_w(106.0)
            .disabled(busy || !hosting)
        };
        let status = printer_status(s, str_at(printer, "status"), true);
        let subtitle = if flag(printer, "isDefault") {
            format!("{} · {status}", s.tr("默认打印机"))
        } else {
            status
        };
        if index > 0 {
            local_list = local_list.child(line(t));
        }
        local_list = local_list.child(printer_row(
            t,
            str_at(printer, "displayName"),
            subtitle,
            controls,
            shared,
        ));
    }
    if local.is_empty() {
        local_list =
            card(t)
                .fill(t.sidebar)
                .border(1.0, t.strong_border)
                .child(if snapshot.is_null() {
                    empty(t, "Printer", s.tr("正在读取系统打印机…"), "").min_h(180.0)
                } else {
                    empty(
                        t,
                        "Printer",
                        s.tr("没有找到系统打印机"),
                        s.tr("请先在系统设置中添加打印机，然后刷新此页面。"),
                    )
                    .min_h(180.0)
                });
    }
    let mut remote_list = card(t).clip_rounded(14.0).box_shadow(panel_shadow(t));
    for (index, peer) in remote.iter().enumerate() {
        let printer = &peer["printer"];
        let key = format!(
            "{}:{}",
            str_at(printer, "sourceDeviceId"),
            str_at(printer, "shareId")
        );
        let row_busy = s.datum("printer-busy").as_str() == Some(key.as_str());
        let binding = list(&snapshot["queueBindings"]).iter().find(|binding| {
            binding["remoteDeviceId"] == printer["sourceDeviceId"]
                && binding["printerShareId"] == printer["shareId"]
        });
        let (label, tone, symbol) = match binding.map(|b| str_at(b, "state")) {
            Some("ready") => ("已安装", t.success, "CheckCircle"),
            Some("failed") => ("安装失败", t.danger, "WarningCircle"),
            _ => ("已发现", t.success, "WifiHigh"),
        };
        let button = if let Some(binding) = binding {
            let id = id(binding);
            button(
                t,
                s.tr(if row_busy { "处理中…" } else { "移除" }),
                Button::Danger,
                move |s| {
                    s.printer_request(
                        "remove",
                        "remove_remote_printer",
                        &key,
                        json!({"bindingId":id}),
                    );
                },
            )
            .help(str_at(binding, "failureMessage").to_owned())
        } else {
            let args =
                json!({"sourceDeviceId":printer["sourceDeviceId"],"shareId":printer["shareId"]});
            button(
                t,
                s.tr(if row_busy {
                    "处理中…"
                } else {
                    "安装到系统"
                }),
                Button::Outline,
                move |s| {
                    s.printer_request("install", "install_remote_printer", &key, args.clone());
                },
            )
        }
        .min_w(106.0)
        .disabled(busy);
        if index > 0 {
            remote_list = remote_list.child(line(t));
        }
        remote_list = remote_list.child(printer_row(
            t,
            str_at(printer, "displayName"),
            format!(
                "{} · {}",
                str_at(printer, "sourceDeviceName"),
                printer_status(s, str_at(printer, "status"), false)
            ),
            row()
                .gap(14.0)
                .center_y()
                .child(print_badge(t, s.tr(label), symbol, tone))
                .child(button),
            false,
        ));
    }
    if remote.is_empty() {
        remote_list = card(t).fill(t.sidebar).border(1.0, t.strong_border).child(
            empty(
                t,
                "Link",
                s.tr("正在等待其他 ArcRelay 设备共享打印机"),
                s.tr("请确认设备处于同一局域网，并已在 ArcRelay 中开启打印机共享。"),
            )
            .min_h(140.0),
        );
    }
    let padding = if t.narrow {
        40.0
    } else if t.compact {
        47.0
    } else {
        54.0
    };
    scroller(col().w_full().px(padding).pt(46.0).pb(64.0).gap(35.0)
        .child(row().w_full().center_y().gap(24.0)
            .child(col().grow(1.0).min_w(0.0).gap(7.0)
                .child(heading(t,s.tr("打印机共享"),31.0))
                .child(label_text(s.tr("将本机打印机公开给同一局域网中的 ArcRelay 设备，无需逐台授权。"),14.0,400.0,t.secondary).wrap()))
            .child(actions))
        .child(body
            .child(print_section(s,t,"这台电脑的打印机",local.len(),"ArcRelay 使用系统已安装的打印驱动",local_list))
            .child(print_section(s,t,"局域网打印机",remote.len(),"发现后可一键注册到系统打印机",remote_list))))
}

fn job_state(s: &State, t: Theme, job: &Value) -> (String, f32, rune::Color) {
    let (label, progress, tone) = match str_at(job, "state") {
        "receiving" => ("正在接收", 0.24, t.accent),
        "validating" => ("正在校验", 0.38, t.accent),
        "ready" => ("准备打印", 0.50, t.accent),
        "submitting" => ("正在提交到系统打印队列", 0.58, t.accent),
        "queued" => ("已进入队列", 0.64, t.accent),
        "printing" => ("正在打印", 0.84, t.accent),
        "completed" => ("打印完成", 1.0, t.success),
        "held" => ("已暂停", 0.64, rune::Color::srgb(0xa96800)),
        "cancelled" => ("已取消", 1.0, t.danger),
        "failed" => ("打印失败", 1.0, t.danger),
        "ambiguous" => ("提交结果待确认", 0.58, rune::Color::srgb(0xa96800)),
        "offered" => ("等待接收", 0.08, t.accent),
        _ if job["sourceAvailable"] == false => ("共享设备离线", 0.08, t.muted),
        _ => ("等待状态", 0.08, t.accent),
    };
    (s.tr(label), progress, tone)
}

fn print_jobs_dialog(s: &State, t: Theme) -> El {
    let activity = s.datum("print-jobs");
    let received = s.print_tab != "sent";
    let jobs = list(&activity[if received { "received" } else { "sent" }]);
    let loading = s.datum("print-jobs-loading").as_bool().unwrap_or(false);
    let mut rows = col()
        .key(if received {
            "print-received"
        } else {
            "print-sent"
        })
        .fold_in()
        .w_full()
        .gap(11.0);
    if jobs.is_empty() {
        let (title, description) = if loading {
            ("正在读取打印任务…", "")
        } else if received {
            (
                "还没有收到打印任务",
                "其他设备使用本机共享打印机后，任务会显示在这里。",
            )
        } else {
            (
                "还没有发出打印任务",
                "通过已安装的局域网打印机打印后，任务会显示在这里。",
            )
        };
        rows = rows.child(
            card(t).child(
                empty(
                    t,
                    if received { "ArrowDown" } else { "ArrowUp" },
                    s.tr(title),
                    s.tr(description),
                )
                .min_h(310.0),
            ),
        );
    }
    for job in jobs {
        let (label, progress, color) = job_state(s, t, job);
        let subtitle = if received {
            format!(
                "{} {} {}",
                str_at(job, "printerName"),
                s.tr("· 来自"),
                str_at(job, "sourceDeviceId")
            )
        } else {
            format!(
                "{} · {}",
                str_at(job, "printerName"),
                str_at(job, "remoteDeviceName")
            )
        };
        let timestamp = time(job, "createdAtMs");
        let small = if received {
            format!("{} · {timestamp}", bytes(num(job, "documentSizeBytes")))
        } else if job["sourceAvailable"] == false {
            format!("{timestamp}{}", s.tr(" · 共享设备当前离线"))
        } else {
            timestamp
        };
        let job_key = if received {
            format!("received-{}", str_at(job, "id"))
        } else {
            format!("sent-{}", num(job, "localJobId"))
        };
        let mut entry = card(t)
            .key(job_key)
            .padding(16.0)
            .gap(13.0)
            .child(
                row()
                    .gap(12.0)
                    .center_y()
                    .child(printer_icon(t, 38.0))
                    .child(
                        col()
                            .grow(1.0)
                            .min_w(0.0)
                            .gap(4.0)
                            .child(strong(t, str_at(job, "documentName")).max_lines(1))
                            .child(label_text(subtitle, 12.0, 400.0, t.secondary).max_lines(1))
                            .child(label_text(small, 12.0, 400.0, t.secondary).max_lines(1)),
                    )
                    .child(print_badge(t, label, "Printer", color)),
            )
            .child(
                col().pl(50.0).child(
                    row().w_full().h(5.0).radius(4.0).fill(t.sunken).child(
                        el().w_frac(progress)
                            .h_full()
                            .radius(4.0)
                            .fill(color)
                            .progress_motion(),
                    ),
                ),
            );
        let error = str_at(job, "failureMessage");
        if !error.is_empty() {
            entry = entry.child(
                col()
                    .pl(50.0)
                    .child(label_text(error, 12.0, 400.0, t.danger).wrap()),
            );
        }
        rows = rows.child(entry);
    }
    let title = s.tr("打印任务");
    let tabs = row()
        .h(54.0)
        .padding(5.0)
        .gap(6.0)
        .radius(12.0)
        .border(1.0, t.border)
        .fill(t.sunken)
        .children(
            [
                ("received", "收到的任务", "ArrowDown"),
                ("sent", "发出的任务", "ArrowUp"),
            ]
            .into_iter()
            .map(|(key, label, symbol)| {
                let active = received == (key == "received");
                let text = s.tr(label);
                row()
                    .grow(1.0)
                    .h_full()
                    .center_y()
                    .justify_center()
                    .gap(8.0)
                    .radius(9.0)
                    .fill(if active { t.raised } else { t.sunken })
                    .border(1.0, if active { t.border } else { t.sunken })
                    .tint_motion()
                    .jelly()
                    .role("tab")
                    .label(text.clone())
                    .on_press(move |s: &mut State| s.print_tab = key)
                    .child(icon(
                        symbol,
                        17.0,
                        if active { t.accent_text } else { t.secondary },
                        false,
                    ))
                    .child(label_text(
                        text,
                        14.0,
                        600.0,
                        if active { t.accent_text } else { t.secondary },
                    ))
                    .child(chip(t, list(&activity[key]).len().to_string()))
            }),
        );
    col().key("print-activity-dialog").transition(rune::Transition::none()).absolute(0.0,0.0).w_full().h_full()
        .fill(rune::Color::srgb(0x1c1e25).alpha(0.34)).center()
        .child(col().w(720.0).h(500.0).max_h(700.0).radius(20.0).border(1.0,t.strong_border).clip_rounded(20.0)
            .fill(t.raised).sheet_in().modal(true,|s:&mut State|s.modal="").role("dialog").label(title.clone())
            .child(col().px(26.0).pt(24.0).pb(18.0).gap(18.0)
                .child(row().gap(9.0).center_y()
                    .child(col().gap(6.0).grow(1.0).min_w(0.0).child(heading(t,title,24.0))
                        .child(copy(t,s.tr("查看共享打印机收到的任务，以及发送到其他设备的打印进度。"))))
                    .child(icon_button(t,s.tr("刷新打印任务"),"ArrowClockwise",|s|{
                        s.printer_request("jobs","get_print_job_activity","",Value::Null);
                    }).border(1.0,t.border).disabled(loading))
                    .child(icon_button(t,s.tr("关闭打印任务"),"X",|s|s.modal="").border(1.0,t.border)))
                .child(tabs))
            .child(line(t))
            .child(scroller(col().w_full().px(26.0).pt(22.0).pb(26.0).child(rows)).grow(1.0).fill(t.sidebar)))
}

pub(super) fn dialog(s: &State, t: Theme) -> El {
    if s.page == Page::Printers {
        return print_jobs_dialog(s, t);
    }
    let (title, body) = match s.modal {
        "file-upload" => (
            s.tr("上传选项"),
            col()
                .gap(8.0)
                .child(button(t, s.tr("上传文件"), Button::Secondary, |s| {
                    s.modal = "";
                    s.file_upload(false);
                }))
                .child(button(t, s.tr("上传文件夹"), Button::Secondary, |s| {
                    s.modal = "";
                    s.file_upload(true);
                })),
        ),
        "file-system" => (
            s.tr("系统文件夹"),
            col()
                .gap(8.0)
                .child(button(
                    t,
                    s.tr("添加到系统文件夹"),
                    Button::Secondary,
                    |s| {
                        s.modal = "";
                        s.call(
                            "refresh-system-folders",
                            "add_system_folder",
                            json!({"peerId":s.file_peer,"shareId":s.file_share}),
                        );
                    },
                ))
                .child(button(t, s.tr("恢复文件"), Button::Secondary, |s| {
                    s.retrieve("open_system_folder_recovery")
                }))
                .child(button(
                    t,
                    s.tr("共享设置"),
                    Button::Secondary,
                    open_file_settings,
                )),
        ),
        "file-sort" => (
            s.tr("排序"),
            col().gap(8.0).children(
                [
                    ("name", "名称"),
                    ("modified", "修改日期"),
                    ("type", "类型"),
                    ("size", "大小"),
                ]
                .into_iter()
                .map(|(key, label)| {
                    button(t, s.tr(label), Button::Secondary, move |s| {
                        sort_remote(s, key)
                    })
                }),
            ),
        ),
        "file-more" => (
            s.tr("更多操作"),
            col()
                .gap(8.0)
                .child(
                    button(t, s.tr("下载"), Button::Secondary, |s| {
                        s.modal = "";
                        s.file_download();
                    })
                    .disabled(s.file_selection.is_empty()),
                )
                .child(
                    button(t, s.tr("重命名"), Button::Secondary, State::file_rename)
                        .disabled(!s.file_writable || s.file_selection.len() != 1),
                )
                .child(
                    button(t, s.tr("删除"), Button::Danger, |s| {
                        s.modal = "";
                        s.file_delete();
                    })
                    .disabled(!s.file_writable || s.file_selection.is_empty()),
                )
                .child(button(
                    t,
                    s.tr("传输任务"),
                    Button::Secondary,
                    open_file_jobs,
                ))
                .child(button(t, s.tr("刷新"), Button::Secondary, |s| {
                    s.modal = "";
                    s.read_directory(None);
                })),
        ),
        "file-devices" => {
            let mut content = col().gap(7.0);
            for peer in list(&s.datum("file-state")["devices"]) {
                let id = id(peer);
                content = content.child(segment(
                    t,
                    str_at(peer, "name"),
                    s.file_peer == id,
                    move |s| {
                        s.modal = "";
                        s.open_file_peer(id.clone());
                    },
                ));
            }
            (s.tr("设备"), content)
        }
        "file-create" | "file-rename" => {
            let create = s.modal == "file-create";
            let form = col()
                .gap(12.0)
                .child(field(s, t, "file-name", s.tr("名称"), false))
                .child(
                    row()
                        .justify_end()
                        .gap(7.0)
                        .child(button(t, s.tr("取消"), Button::Secondary, |s| {
                            s.modal = ""
                        }))
                        .child(button(
                            t,
                            s.tr(if create { "新建" } else { "重命名" }),
                            Button::Primary,
                            move |s| {
                                let name = s.field_text("file-name").trim();
                                if name.is_empty() {
                                    return;
                                }
                                let mut args = s.file_args(if create {
                                    &s.file_path
                                } else {
                                    s.dialog_value.as_str().unwrap_or("")
                                });
                                args[if create { "name" } else { "newName" }] = json!(name);
                                s.call(
                                    "file-mutation",
                                    if create {
                                        "create_remote_directory"
                                    } else {
                                        "rename_remote_entry"
                                    },
                                    args,
                                );
                            },
                        )),
                );
            (
                s.tr(if create {
                    "新建文件夹"
                } else {
                    "重命名"
                }),
                form,
            )
        }
        _ => {
            let jobs = list(s.datum("file-transfers"));
            let mut body = col().gap(8.0);
            for job in jobs {
                let key = id(job);
                let status = str_at(job, "status");
                let active = !matches!(status, "completed" | "failed" | "cancelled");
                let progress = format!(
                    "{} · {} / {} · {}",
                    status,
                    bytes(num(job, "bytesTransferred")),
                    bytes(num(job, "totalBytes")),
                    str_at(job, "error")
                );
                body = body.child(
                    card(t).child(item_row(
                        t,
                        str_at(job, "name"),
                        progress,
                        button(t, s.tr("取消传输"), Button::Danger, move |s| {
                            s.call(
                                "refresh-file-transfers",
                                "cancel_remote_file_transfer",
                                json!({"id":key}),
                            )
                        })
                        .disabled(!active),
                    )),
                );
            }
            if jobs.is_empty() {
                body = body.child(empty(t, "List", s.tr("暂无传输记录"), ""));
            }
            (s.tr("传输任务"), body)
        }
    };
    if s.modal == "file-jobs" {
        drawer(t, title, body, |s| s.modal = "")
    } else {
        modal(t, title, body, |s| s.modal = "")
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn search_deadline_queries_only_once_and_cancels_on_leave() {
        let (tx, rx) = std::sync::mpsc::channel();
        let mut state = State {
            open: true,
            page: Page::Files,
            file_peer: "peer".into(),
            file_share: "share".into(),
            ..State::default()
        };
        state.host.requests = Some(tx);
        let mut rt = rune::Runtime::new(
            state,
            super::super::view,
            (1180., 950.),
            rune::Env {
                scale: 1.,
                system_dark: false,
            },
        );
        rt.update(|s, tx| {
            s.schedule_file_search();
            assert!(!s.poll(0., tx));
            s.leave_file_browser();
            assert!(s.file_search_due.is_none());
            s.field("file-search", "latest");
            s.schedule_file_search();
            assert!(!s.poll(0., tx));
            assert!(rx.try_recv().is_err());
            s.file_search_due = Some(Instant::now());
            assert!(s.poll(0., tx));
            assert!(!s.poll(0., tx));
        });
        assert!(
            matches!(rx.try_recv(), Ok(crate::protocol::Request::Call{command,args,..})
            if command == "list_remote_directory" && args["search"] == "latest")
        );
        assert!(rx.try_recv().is_err());
    }

    #[test]
    fn remote_browser_automatically_loads_connected_peer_and_first_share() {
        let (send, receive) = std::sync::mpsc::channel();
        let mut state = State {
            page: Page::Files,
            host: Host {
                label: "main".to_owned(),
                requests: Some(send),
                ..Default::default()
            },
            ..Default::default()
        };
        state.apply_file_state(json!({"devices":[{"id":"first"},{"id":"second"}]}));
        assert_eq!(state.file_peer, "first");
        let crate::protocol::Request::Call { tag, command, .. } = receive.try_recv().unwrap()
        else {
            panic!("expected a share listing");
        };
        assert_eq!(command, "list_remote_file_shares");
        state.file_reply(&tag, json!([{"id":"documents","writable":true}]));
        assert_eq!(state.file_share, "documents");
        assert!(state.file_writable);
        let crate::protocol::Request::Call { command, args, .. } = receive.try_recv().unwrap()
        else {
            panic!("expected a directory listing");
        };
        assert_eq!(command, "list_remote_directory");
        assert_eq!(args["relativePath"], "");
    }

    #[test]
    fn print_job_snapshot_refresh_does_not_overwrite_newer_event() {
        let mut state = State::default();
        state.apply_print_jobs(json!({"revision":3,"received":[{"id":"new"}]}));
        state.printer_reply("printer:jobs", Ok(json!({"revision":2,"received":[]})));
        assert_eq!(state.datum("print-jobs")["received"][0]["id"], "new");
    }

    #[test]
    fn long_directory_mounts_only_viewport_rows_and_pages_at_the_tail() {
        let (send, receive) = std::sync::mpsc::channel();
        let mut state = State {
            page: Page::Files,
            open: true,
            file_peer: "peer".to_owned(),
            file_share: "share".to_owned(),
            host: Host {
                label: "main".to_owned(),
                requests: Some(send),
                ..Default::default()
            },
            ..Default::default()
        };
        let entry = |i: usize| {
            json!({"name":format!("File {i:04}"),"relativePath":format!("file-{i:04}"),
            "kind":"file","size":2048,"modifiedAtMs":0})
        };
        let entries: Vec<_> = (0..240).map(entry).collect();
        state.store(
            "file-directory",
            json!({"entries":entries,"nextCursor":"page-2"}),
        );
        let mut rt = rune::Runtime::new(
            state,
            super::super::view,
            (1180.0, 760.0),
            rune::Env {
                scale: 1.0,
                system_dark: false,
            },
        );
        rt.frame(0.0);
        assert!(rt.find_by_role("button", "File 0000").is_ok());
        assert!(rt.find_by_role("button", "File 0239").is_err());
        rt.click_by_role("button", "File 0000");
        assert_eq!(rt.state.file_selection, vec!["file-0000"]);
        assert!(receive.try_recv().is_err());
        rt.wheel(690.0, 410.0, -12_000.0);
        for step in 1..=36 {
            rt.frame(f64::from(step) / 60.0);
        }
        assert!(rt.find_by_role("button", "File 0000").is_err());
        assert!(rt.find_by_role("button", "File 0239").is_ok());
        let crate::protocol::Request::Call {
            tag, command, args, ..
        } = receive.try_recv().unwrap()
        else {
            panic!("expected another directory page");
        };
        assert_eq!(command, "list_remote_directory");
        assert_eq!(args["cursor"], "page-2");
        assert!(receive.try_recv().is_err());
        rt.state
            .reply(tag, Ok(json!({"entries":[entry(240)],"nextCursor":null})));
        rt.frame(0.65);
        assert_eq!(
            list(&rt.state.datum("file-directory")["entries"]).len(),
            241
        );
        assert_eq!(rt.state.file_selection, vec!["file-0000"]);
    }

    #[test]
    fn thumbnail_reply_uses_local_png_from_the_host() {
        let path =
            std::env::temp_dir().join(format!("arc-native-thumb-{}.png", uuid::Uuid::new_v4()));
        image::RgbaImage::from_pixel(3, 3, image::Rgba([25, 30, 35, 255]))
            .save(&path)
            .unwrap();
        let thumbnail = remote_thumbnail(path.to_str().unwrap());
        std::fs::remove_file(path).unwrap();
        assert!(thumbnail.is_some());
    }

    #[test]
    fn grid_thumbnails_follow_visible_rows_and_bound_concurrency() {
        let (send, receive) = std::sync::mpsc::channel();
        let mut state = State {
            open: true,
            page: Page::Files,
            file_layout: "grid",
            file_peer: "peer".into(),
            file_share: "share".into(),
            host: Host {
                label: "main".into(),
                requests: Some(send),
                ..Default::default()
            },
            ..Default::default()
        };
        let entries: Vec<_> = (0..120)
            .map(|i| {
                json!({"name":format!("{i}.png"),"relativePath":format!("{i}.png"),
            "kind":"file","modifiedAtMs":1})
            })
            .collect();
        state.store("file-directory", json!({"entries":entries}));
        state.file_visible_rows(60..71, 0);
        let request: Vec<_> = receive.try_iter().collect();
        assert_eq!(request.len(), 4);
        let crate::protocol::Request::Call { tag, args, .. } = &request[0] else {
            panic!("expected thumbnail request")
        };
        assert_eq!(args["relativePath"], "52.png");
        state.file_thumbnail_reply(tag.clone(), Ok(Value::Null));
        assert_eq!(state.file_thumbnail_jobs.len(), 4);
        assert_eq!(receive.try_iter().count(), 1);
    }

    #[test]
    fn directory_reply_cannot_replace_a_new_location_and_pages_append() {
        let mut state = State::default();
        state.open_file_peer("offline-peer".to_owned());
        let obsolete = state.file_location_generation;
        state.open_file_peer("online-peer".to_owned());
        state.file_reply(
            &format!("file-shares:{obsolete}"),
            json!([{"id":"obsolete"}]),
        );
        assert!(state.datum("file-shares").is_null());
        state.open_share("documents".to_owned(), true);
        let first = state.file_generation;
        state.file_reply(
            &format!("file-directory:{first}:0"),
            json!({
                "entries":[{"id":"one","relativePath":"first"}],
                "nextCursor":"more"
            }),
        );
        state.read_directory(Some("more".to_owned()));
        let second = state.file_generation;
        state.file_reply(
            &format!("file-directory:{second}:1"),
            json!({
                "entries":[{"id":"two","relativePath":"second"}],
                "nextCursor":null
            }),
        );
        assert_eq!(
            state.datum("file-directory")["entries"]
                .as_array()
                .unwrap()
                .len(),
            2
        );
        state.file_reply(&format!("file-directory:{first}:0"), json!({"entries":[]}));
        assert_eq!(state.datum("file-directory")["entries"][1]["id"], "two");
    }
}
