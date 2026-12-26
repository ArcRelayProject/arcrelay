use super::*;

impl State {
    pub(super) fn open_file_peer(&mut self, peer: String) {
        self.cancel_file_thumbnails();
        self.file_location_generation = self.file_location_generation.wrapping_add(1);
        self.file_generation = self.file_generation.wrapping_add(1);
        self.file_peer = peer;
        self.file_share.clear();
        self.file_path.clear();
        self.file_selection.clear();
        self.data.remove("file-shares");
        self.data.remove("file-directory");
        self.data.remove("file-tree");
        self.call(
            format!("file-shares:{}", self.file_location_generation),
            "list_remote_file_shares",
            json!({"peerId":self.file_peer}),
        );
    }

    fn open_share(&mut self, share: String, writable: bool) {
        if self.file_share != share {
            self.data.remove("file-tree");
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
        if self.file_peer.is_empty() || self.file_share.is_empty() {
            return;
        }
        self.cancel_file_thumbnails();
        self.file_generation = self.file_generation.wrapping_add(1);
        let append = cursor.is_some();
        if !append {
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
                self.store("file-shares", value);
            }
            Some("file-directory") if generation == Some(self.file_generation) => {
                if parts.next() == Some("1") {
                    let mut previous = list(&self.datum("file-directory")["entries"]).to_vec();
                    if let Some(next) = value["entries"].as_array_mut() {
                        previous.append(next);
                        value["entries"] = json!(previous);
                    }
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
                if self.file_layout == "grid" {
                    self.request_file_thumbnails();
                }
            }
            _ => {}
        }
    }

    pub(super) fn cancel_file_thumbnails(&mut self) {
        if self.file_generation > 0 {
            self.call(
                "quiet",
                "cancel_remote_thumbnails",
                json!({"owner":"main-native","generation":self.file_generation}),
            );
        }
        self.data.retain(|key, _| !key.starts_with("file-thumb:"));
    }

    fn request_file_thumbnails(&self) {
        let entries = list(&self.datum("file-directory")["entries"]);
        for item in entries
            .iter()
            .filter(|entry| entry["kind"] == "file")
            .take(24)
        {
            let path = str_at(item, "relativePath");
            if !matches!(
                path.rsplit('.')
                    .next()
                    .unwrap_or("")
                    .to_ascii_lowercase()
                    .as_str(),
                "jpg" | "jpeg" | "png" | "webp" | "gif" | "heic" | "heif" | "tiff" | "bmp" | "pdf"
            ) {
                continue;
            }
            let mut args = self.file_args(path);
            args["modifiedAtMs"] = item["modifiedAtMs"].clone();
            args["owner"] = json!("main-native");
            args["generation"] = json!(self.file_generation);
            self.call(
                format!("file-thumb:{}:{path}", self.file_generation),
                "get_remote_file_thumbnail",
                args,
            );
        }
    }

    fn file_view_mode(&mut self, mode: &'static str) {
        if self.file_layout == mode {
            return;
        }
        self.file_layout = mode;
        self.cancel_file_thumbnails();
        self.file_generation = self.file_generation.wrapping_add(1);
        if mode == "grid" {
            self.request_file_thumbnails();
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
            self.feedback(self.tr("编辑后将自动同步回远程设备"), false);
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

    pub(super) fn file_keyboard(&mut self, event: &KeyEvent) -> bool {
        if self.page != Page::Files || !self.modal.is_empty() || self.file_selection.is_empty() {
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

fn subnav(t: Theme, heading_text: String, body: El) -> El {
    col()
        .w(194.0)
        .min_h(0.0)
        .h_full()
        .fill(t.sidebar)
        .gap(6.0)
        .child(
            col()
                .px(12.0)
                .pt(13.0)
                .child(heading(t, heading_text, 14.0)),
        )
        .child(scroller(col().w_full().px(8.0).pb(10.0).child(body)).grow(1.0))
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
        let expand = selected || s.file_path.starts_with(&format!("{path}/"));
        let destination = path.to_owned();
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
                .child(icon(
                    if expand { "CaretDown" } else { "CaretRight" },
                    12.0,
                    selected_color,
                    false,
                ))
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
    for peer in devices {
        let key = id(peer);
        let active = s.file_peer == key;
        nav = nav.child(segment(t, str_at(peer, "name"), active, move |s| {
            s.open_file_peer(key.clone())
        }));
        if active {
            for share in shares {
                let key = id(share);
                let active = s.file_share == key;
                let writable = flag(share, "writable");
                nav = nav.child(col().px(9.0).child(segment(
                    t,
                    str_at(share, "name"),
                    active,
                    move |s| s.open_share(key.clone(), writable),
                )));
                if active {
                    let mut visible = Vec::new();
                    folder_tree(s, t, &mut visible, "", 1);
                    nav = nav.children(visible);
                }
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
            button_icon(
                t,
                if connected.is_some() {
                    device_name.to_owned()
                } else {
                    s.tr("选择设备")
                },
                Button::Secondary,
                "Monitor",
                |s| s.modal = "file-devices",
            )
            .disabled(devices.is_empty()),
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
                    field(s, t, "file-search", s.tr("搜索当前文件夹"), false)
                        .w(if t.narrow { 145.0 } else { 265.0 })
                        .px(2.0)
                        .border(0.0, t.border)
                        .on_submit(|s: &mut State, _| s.read_directory(None))
                        .on_input_change(|s: &mut State, _| s.read_directory(None)),
                )
                .child(
                    icon_button(t, s.tr("搜索"), "CaretRight", |s| s.read_directory(None))
                        .size(25.0, 32.0)
                        .px(0.0),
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
    let mut controls = row().w_full().gap(4.0).px(10.0).py(7.0).center_y();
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
    let mut commands = row()
        .gap(5.0)
        .px(10.0)
        .py(4.0)
        .center_y()
        .child(icon_button(t, s.tr("传输任务"), "List", |s| {
            s.modal = "file-jobs";
            s.call("file-transfers", "list_remote_file_transfers", Value::Null);
        }))
        .child(icon_button(t, s.tr("共享设置"), "Gear", |s| {
            s.settings_tab = "files";
            s.navigate(Page::Settings);
        }));
    if in_share {
        commands = commands
            .child(
                icon_button(t, s.tr("新建文件夹"), "Plus", |s| {
                    s.field("file-name", "");
                    s.modal = "file-create";
                })
                .disabled(!s.file_writable),
            )
            .child(
                icon_button(t, s.tr("上传文件"), "UploadSimple", |s| {
                    s.file_upload(false)
                })
                .disabled(!s.file_writable),
            )
            .child(
                icon_button(t, s.tr("上传文件夹"), "FolderOpen", |s| {
                    s.file_upload(true)
                })
                .disabled(!s.file_writable),
            )
            .child(
                icon_button(t, s.tr("下载"), "DownloadSimple", |s| s.file_download())
                    .disabled(s.file_selection.is_empty()),
            )
            .child(
                icon_button(t, s.tr("重命名"), "PencilSimple", State::file_rename)
                    .disabled(!s.file_writable || s.file_selection.len() != 1),
            )
            .child(
                icon_button(t, s.tr("删除"), "Trash", State::file_delete)
                    .disabled(!s.file_writable || s.file_selection.is_empty()),
            )
            .child(el().grow(1.0))
            .child(icon_button(
                t,
                s.tr("添加到系统文件夹"),
                "FolderOpen",
                |s| {
                    s.call(
                        "refresh-system-folders",
                        "add_system_folder",
                        json!({"peerId":s.file_peer,"shareId":s.file_share}),
                    )
                },
            ))
            .child(icon_button(t, s.tr("紧凑列表"), "List", |s| {
                s.file_view_mode("compact")
            }))
            .child(icon_button(t, s.tr("大图标"), "SquaresFour", |s| {
                s.file_view_mode("grid")
            }))
            .child(icon_button(t, s.tr("详细信息"), "ListBullets", |s| {
                s.file_view_mode("details")
            }));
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
    } else if entries.is_empty() {
        browser = browser.child(empty(t, "FolderOpen", s.tr("此文件夹为空"), ""));
    }
    if in_share && show_details {
        let mut table_header = row()
            .h(34.0)
            .w_full()
            .px(10.0)
            .gap(5.0)
            .center_y()
            .fill(t.sidebar);
        for (key, label, width) in [
            ("name", "名称", 0.0),
            ("modified", "修改时间", 122.0),
            ("type", "类型", 72.0),
            ("size", "大小", 70.0),
        ] {
            let active = s.file_sort == key || (s.file_sort.is_empty() && key == "modified");
            let cell = segment(t, s.tr(label), active, move |s| {
                s.file_sort_direction =
                    if s.file_sort == key && s.file_sort_direction == "ascending" {
                        "descending"
                    } else {
                        "ascending"
                    };
                s.file_sort = key;
                s.read_directory(None);
            });
            table_header = table_header.child(if width == 0.0 {
                cell.grow(1.0)
            } else {
                cell.w(width)
            });
        }
        browser = browser.child(table_header);
    }
    if s.file_layout == "grid" {
        for chunk in entries.chunks(5) {
            browser = browser.child(
                row().gap(7.0).px(8.0).children(
                    chunk
                        .iter()
                        .map(|entry| file_entry(s, t, entry, true, false)),
                ),
            );
        }
    } else {
        browser = browser.children(
            entries
                .iter()
                .map(|entry| file_entry(s, t, entry, false, show_details)),
        );
    }
    if let Some(cursor) = directory["nextCursor"].as_str().map(str::to_owned) {
        browser = browser.child(row().justify_center().py(8.0).child(button(
            t,
            s.tr("加载更多"),
            Button::Secondary,
            move |s| s.read_directory(Some(cursor.clone())),
        )));
    }
    if in_share && s.file_writable {
        browser = browser.on_drop_files(|s: &mut State, paths, _| {
            let mut args = s.file_args(&s.file_path);
            args["paths"] = json!(
                paths
                    .iter()
                    .filter_map(|path| path.to_str())
                    .collect::<Vec<_>>()
            );
            s.call("refresh-file-transfers", "start_remote_upload_paths", args);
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
                .child(subnav(t, s.tr("设备"), nav))
                .child(el().w(1.0).h_full().fill(t.border))
                .child(
                    col()
                        .grow(1.0)
                        .min_w(0.0)
                        .h_full()
                        .min_h(0.0)
                        .child(scroller(browser).grow(1.0)),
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

fn file_entry(s: &State, t: Theme, entry: &Value, grid: bool, details: bool) -> El {
    let path = str_at(entry, "relativePath").to_owned();
    let open_path = path.clone();
    let drag_path = path.clone();
    let menu_path = path.clone();
    let selected = s.file_selection.contains(&path);
    let folder = entry["kind"] == "folder";
    let icon_name = if folder { "Folder" } else { "FileText" };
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
    let background = if selected { t.accent_soft } else { t.surface };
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
    let file_preview = data_image(
        s.datum(&format!(
            "file-thumb:{}:{drag_source}",
            s.file_generation,
            drag_source = str_at(entry, "relativePath")
        ))
        .as_str()
        .unwrap_or(""),
        [67.0, 42.0],
    );
    if grid {
        return col()
            .w(106.0)
            .h(84.0)
            .items_center()
            .justify_center()
            .px(5.0)
            .gap(7.0)
            .radius(7.0)
            .fill(background)
            .hover(t.hover)
            .label(name.clone())
            .role("button")
            .on_press(select)
            .on_double_press(open)
            .on_secondary_press(menu)
            .drag_out(drag)
            .child(file_preview.unwrap_or_else(|| icon(icon_name, 32.0, t.accent, folder)))
            .child(copy(t, name).max_lines(1));
    }
    let checkbox_path = str_at(entry, "relativePath").to_owned();
    let mut item = row()
        .w_full()
        .h(if details { 42.0 } else { 33.0 })
        .center_y()
        .gap(8.0)
        .px(12.0)
        .fill(background)
        .hover(t.hover)
        .child(
            row()
                .size(15.0, 15.0)
                .center_y()
                .justify_center()
                .radius(4.0)
                .border(1.0, if selected { t.accent } else { t.strong_border })
                .fill(if selected { t.accent } else { t.raised })
                .label(s.tr("选择"))
                .role("checkbox")
                .on_press(move |s: &mut State| s.select_file(checkbox_path.clone(), true))
                .child(if selected {
                    icon("Check", 11.0, rune::Color::WHITE, false)
                } else {
                    el()
                }),
        )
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
            .child(copy(t, time(entry, "modifiedAtMs")).w(117.0))
            .child(
                copy(t, s.tr(if folder { "文件夹" } else { "文件" }))
                    .w(70.0)
                    .max_lines(1),
            )
            .child(
                copy(
                    t,
                    if folder {
                        "—".to_owned()
                    } else {
                        bytes(num(entry, "size"))
                    },
                )
                .w(67.0),
            );
    }
    col().w_full().child(item).child(line(t))
}

fn printer_status(s: &State, status: &str) -> String {
    s.tr(match status {
        "ready" => "就绪",
        "busy" | "printing" => "正在打印",
        "offline" => "离线",
        "completed" => "已完成",
        "queued" => "排队中",
        "cancelled" => "已取消",
        "failed" => "失败",
        "held" => "已暂停",
        "submitting" | "receiving" => "正在接收",
        "validating" => "正在验证",
        _ => "状态未知",
    })
}

pub(super) fn printers(s: &State, t: Theme) -> El {
    let snapshot = s.datum("printers");
    let local = list(&snapshot["localPrinters"]);
    let remote = list(&snapshot["remotePrinters"]);
    let hosting = flag(snapshot, "hostingSupported");
    let actions = row()
        .gap(8.0)
        .child(button_icon(
            t,
            s.tr("打印任务"),
            Button::Secondary,
            "List",
            |s| {
                s.modal = "file-jobs";
                s.call("print-jobs", "get_print_job_activity", Value::Null);
            },
        ))
        .child(button_icon(
            t,
            s.tr("刷新"),
            Button::Secondary,
            "ArrowClockwise",
            |s| s.call("printers", "refresh_printer_sharing_state", Value::Null),
        ));
    let mut body = col().gap(22.0).w_full();
    if !hosting {
        body = body.child(card(t).padding(15.0).child(copy(
            t,
            s.tr("当前平台暂不支持共享本机打印机；你仍可发现并安装其他设备共享的打印机。"),
        )));
    }
    let mut local_list = card(t);
    if local.is_empty() {
        local_list = local_list.child(empty(
            t,
            "Printer",
            s.tr("没有找到系统打印机"),
            s.tr("请先在系统设置中添加打印机，然后刷新此页面。"),
        ));
    }
    for printer in local {
        let local_id = id(printer);
        let share = list(&snapshot["shares"]).iter().find(|share| {
            share["localPrinterId"] == printer["id"] && share["state"] == "published"
        });
        let control = if let Some(share) = share {
            let key = id(share);
            row()
                .center_y()
                .gap(8.0)
                .child(chip(t, s.tr("局域网共享中")))
                .child(button(t, s.tr("停止共享"), Button::Danger, move |s| {
                    s.call("printers", "suspend_printer_share", json!({"shareId":key}))
                }))
        } else {
            button(t, s.tr("共享"), Button::Secondary, move |s| {
                s.call(
                    "printers",
                    "publish_printer",
                    json!({"localPrinterId":local_id}),
                )
            })
            .disabled(!hosting)
        };
        let status = printer_status(s, str_at(printer, "status"));
        let status = if flag(printer, "isDefault") {
            format!("{} · {status}", s.tr("默认打印机"))
        } else {
            status
        };
        local_list = local_list
            .child(
                row()
                    .center_y()
                    .pl(14.0)
                    .child(icon("Printer", 24.0, t.accent, false))
                    .child(item_row(t, str_at(printer, "displayName"), status, control)),
            )
            .child(line(t));
    }
    let mut remote_list = card(t);
    if remote.is_empty() {
        remote_list = remote_list.child(empty(
            t,
            "WifiHigh",
            s.tr("正在等待其他 ArcRelay 设备共享打印机"),
            s.tr("请确认设备处于同一局域网，并已在 ArcRelay 中开启打印机共享。"),
        ));
    }
    for remote in remote {
        let printer = &remote["printer"];
        let binding = list(&snapshot["queueBindings"]).iter().find(|binding| {
            binding["remoteDeviceId"] == printer["sourceDeviceId"]
                && binding["printerShareId"] == printer["shareId"]
        });
        let control = if let Some(binding) = binding {
            let binding_id = id(binding);
            row()
                .center_y()
                .gap(7.0)
                .child(chip(
                    t,
                    s.tr(if binding["state"] == "ready" {
                        "已安装"
                    } else if binding["state"] == "failed" {
                        "安装失败"
                    } else {
                        "已发现"
                    }),
                ))
                .child(button(t, s.tr("移除"), Button::Danger, move |s| {
                    s.call(
                        "printers",
                        "remove_remote_printer",
                        json!({"bindingId":binding_id}),
                    )
                }))
        } else {
            let keys =
                json!({"sourceDeviceId":printer["sourceDeviceId"],"shareId":printer["shareId"]});
            button(t, s.tr("安装到系统"), Button::Secondary, move |s| {
                s.call("printers", "install_remote_printer", keys.clone())
            })
        };
        remote_list = remote_list
            .child(
                row()
                    .center_y()
                    .pl(14.0)
                    .child(icon("Printer", 24.0, t.accent, false))
                    .child(item_row(
                        t,
                        str_at(printer, "displayName"),
                        format!(
                            "{} · {}",
                            str_at(printer, "sourceDeviceName"),
                            printer_status(s, str_at(printer, "status"))
                        ),
                        control,
                    )),
            )
            .child(line(t));
    }
    body = body
        .child(section(t, s.tr("这台电脑的打印机"), local_list))
        .child(section(t, s.tr("局域网打印机"), remote_list));
    page(
        t,
        s.tr("打印机共享"),
        s.tr("将本机打印机公开给同一局域网中的 ArcRelay 设备，无需逐台授权。"),
        actions,
        body,
    )
}

pub(super) fn dialog(s: &State, t: Theme) -> El {
    let (title, body) = match s.modal {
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
        _ if s.page == Page::Printers => {
            let all = s.datum("print-jobs");
            let received = s.print_tab != "sent";
            let jobs = list(&all[if received { "received" } else { "sent" }]);
            let mut body = col()
                .gap(10.0)
                .child(copy(
                    t,
                    s.tr("查看共享打印机收到的任务，以及发送到其他设备的打印进度。"),
                ))
                .child(
                    row()
                        .gap(7.0)
                        .child(segment(t, s.tr("收到的任务"), received, |s| {
                            s.print_tab = "received"
                        }))
                        .child(segment(t, s.tr("发出的任务"), !received, |s| {
                            s.print_tab = "sent"
                        }))
                        .child(button_icon(
                            t,
                            s.tr("刷新"),
                            Button::Quiet,
                            "ArrowClockwise",
                            |s| s.call("print-jobs", "get_print_job_activity", Value::Null),
                        )),
                );
            for job in jobs {
                let failure = str_at(job, "failureMessage");
                let text = format!(
                    "{} · {} {}",
                    str_at(job, "printerName"),
                    printer_status(s, str_at(job, "state")),
                    failure
                );
                body = body.child(card(t).child(item_row(
                    t,
                    str_at(job, "documentName"),
                    text,
                    copy(t, time(job, "createdAtMs")),
                )));
            }
            if jobs.is_empty() {
                body = body.child(empty(t, "Printer", s.tr("暂无打印任务"), ""));
            }
            (s.tr("打印任务"), body)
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
