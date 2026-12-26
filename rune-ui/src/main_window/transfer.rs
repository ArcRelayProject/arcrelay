use super::*;

impl State {
    pub(super) fn apply_transfers(&mut self, snapshot: Value) {
        if num(&snapshot, "revision") >= num(self.datum("transfers"), "revision") {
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

    pub(super) fn transfer_progress(&mut self, progress: Value) {
        if !self.open || self.page != Page::Transfer {
            return;
        }
        let revision = num(&progress, "revision");
        let Some(snapshot) = self.data.get_mut("transfers") else {
            self.call("transfers", "get_transfer_state", Value::Null);
            return;
        };
        if revision <= num(snapshot, "revision") {
            return;
        }
        if num(&progress, "baseRevision") != num(snapshot, "revision") {
            self.call("transfers", "get_transfer_state", Value::Null);
            return;
        }
        let Some(transfer) = snapshot["transfers"].as_array_mut().and_then(|entries| {
            entries
                .iter_mut()
                .find(|entry| entry["id"] == progress["transferId"])
        }) else {
            self.call("transfers", "get_transfer_state", Value::Null);
            return;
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
    }

    pub(super) fn inspect_transfer_files(&self, paths: Value) {
        if paths.as_array().is_some_and(|paths| !paths.is_empty()) {
            self.call(
                "transfer-inspected",
                "inspect_transfer_files",
                json!({"paths":paths}),
            );
        }
    }

    pub(super) fn append_transfer_files(&mut self, files: Value) {
        for entry in list(&files) {
            if !self.transfer_files.iter().any(|previous| {
                previous["path"] == entry["path"]
                    || (entry["canonicalPath"].is_string()
                        && previous["canonicalPath"] == entry["canonicalPath"])
            }) {
                self.transfer_files.push(entry.clone());
            }
        }
        self.try_automatic_transfer();
    }

    pub(super) fn stage_system_share(&mut self, request: Value) {
        if !request.is_object()
            || self
                .transfer_requests
                .iter()
                .any(|key| key == str_at(&request, "id"))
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
        if self.transfer_sending || self.page != Page::Transfer || !self.open {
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

    pub(super) fn transfer_automatic_done(&mut self, key: &str, error: Option<String>) {
        self.transfer_sending = false;
        if let Some(error) = error {
            self.store(format!("transfer-auto-failed:{key}"), Value::Bool(true));
            self.feedback(error, true);
            return;
        }
        let consumed = self
            .data
            .remove(&format!("system-share:{key}"))
            .unwrap_or(Value::Null);
        self.transfer_requests.retain(|request| request != key);
        let paths = list(&consumed["items"])
            .iter()
            .filter_map(|item| item["path"].as_str())
            .collect::<Vec<_>>();
        self.remove_submitted_files(&paths);
        self.call("transfers", "get_transfer_state", Value::Null);
    }

    pub(super) fn finish_manual_transfer(&mut self) {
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
        self.remove_submitted_files(&paths);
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

    pub(super) fn reset_transfer_draft(&mut self) {
        for key in &self.transfer_requests {
            self.data.remove(&format!("system-share:{key}"));
            self.data.remove(&format!("transfer-auto-failed:{key}"));
        }
        self.transfer_requests.clear();
        self.transfer_files.clear();
    }

    fn send_files(&mut self, key: String) {
        if self.transfer_sending || self.transfer_files.is_empty() {
            return;
        }
        if !list(&self.datum("transfers")["peers"])
            .iter()
            .any(|peer| peer["id"] == key)
        {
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
        if self.transfer_sending {
            return;
        }
        for key in &self.transfer_requests {
            self.call(
                "quiet",
                "discard_system_share_request",
                json!({"requestId":key}),
            );
        }
        self.reset_transfer_draft();
    }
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
                .label(visible_label.clone())
                .role("switch")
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
        body = body.child(card(t).fill(t.accent_soft).child(item_row(
            t,
            str_at(task, "peerName"),
            s.tr("接收请求"),
            button(t, s.tr("查看请求"), Button::Secondary, move |s| {
                s.transfer_detail.clone_from(&transfer_id);
                s.modal = "transfer-detail";
            }),
        )));
    }
    let size = s.transfer_files.iter().map(|item| num(item, "size")).sum();
    let caption = if s.transfer_files.is_empty() {
        s.tr("尚未添加文件")
    } else {
        format!(
            "{} · {}",
            s.tr("{count} 个文件")
                .replace("{count}", &s.transfer_files.len().to_string()),
            bytes(size)
        )
    };
    let mut draft = card(t)
        .radius(12.0)
        .border(1.0, t.strong_border)
        .clip_rounded(12.0)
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
            .label(s.tr("添加文件"))
            .role("button")
            .on_press(|s: &mut State| s.call("transfer-picked", "pick_transfer_files", Value::Null))
            .child(icon("UploadSimple", 30.0, t.accent, false))
            .child(label_text(s.tr("拖放文件到这里"), 17.0, 650.0, t.text))
            .child(label_text(
                s.tr("或点击“添加文件”选择文件"),
                12.0,
                400.0,
                t.muted,
            ))
            .child(label_text(
                s.tr("先添加文件，再选择接收设备。"),
                11.0,
                400.0,
                t.muted,
            ));
        draft = draft.child(col().w_full().px(12.0).pb(12.0).child(drop));
    } else {
        for file in &s.transfer_files {
            let path = str_at(file, "path").to_owned();
            let label = s.tr("移除");
            let remove = icon_button(t, label, "X", move |s| {
                s.transfer_files.retain(|file| file["path"] != path)
            })
            .disabled(s.transfer_sending);
            let thumbnail =
                if let Some(preview) = data_image(str_at(file, "thumbnailDataUrl"), [45.0, 42.0]) {
                    let file = file.clone();
                    preview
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
    }
    draft = draft.on_drop_files(|s: &mut State, paths, _| {
        let paths: Vec<_> = paths.iter().filter_map(|path| path.to_str()).collect();
        s.inspect_transfer_files(json!(paths));
    });
    body = body.child(draft);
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
                |s| s.call("transfers", "refresh_transfer_devices", Value::Null),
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
                    .w_full()
                    .h(78.0)
                    .px(20.0)
                    .gap(18.0)
                    .center_y()
                    .fill(if selected { t.accent_soft } else { t.raised })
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
                        button_icon(
                            t,
                            s.tr("发送"),
                            Button::Outline,
                            "PaperPlaneTilt",
                            move |s| s.send_files(key.clone()),
                        )
                        .min_w(124.0)
                        .disabled(s.transfer_files.is_empty() || s.transfer_sending || !online),
                    )
                    .child(
                        icon_button(t, s.tr("设备详情"), "Info", move |s| {
                            s.transfer_peer.clone_from(&show_key);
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
        let key = id(task);
        let file_caption = list(&task["files"])
            .first()
            .map_or("", |file| str_at(file, "name"));
        let detail_button = button(t, s.tr("查看详情"), Button::Quiet, move |s| {
            s.transfer_detail.clone_from(&key);
            s.modal = "transfer-detail";
        });
        let progress = format!(
            "{} · {} / {}",
            status(s, task),
            bytes(num(task, "completedBytes")),
            bytes(num(task, "totalBytes"))
        );
        history = history
            .child(item_row(
                t,
                format!("{} · {file_caption}", str_at(task, "peerName")),
                progress,
                detail_button,
            ))
            .child(line(t));
    }
    let active = tasks.iter().any(|task| {
        matches!(
            str_at(task, "status"),
            "preparing" | "connecting" | "transferring" | "awaitingApproval" | "paused"
        )
    });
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
            .h(if t.short { 84.0 } else { 96.0 }),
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
                .child(section(t, s.tr("接收确认"), copy(t, s.tr("默认每次确认"))));
            s.tr("本机接收设置")
        }
        "transfer-peer" => {
            if let Some(peer) = list(s.datum("known-transfer-peers"))
                .iter()
                .find(|peer| peer["id"] == s.transfer_peer)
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
                                s.call(
                                    "refresh-transfers",
                                    "set_transfer_receive_policy",
                                    json!({"peerId":peer_id,"automatic":!automatic}),
                                )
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
                    for (label, accepted, automatic, style) in [
                        ("拒绝", false, false, Button::Danger),
                        ("接受", true, false, Button::Primary),
                        ("接受并自动接收", true, true, Button::Secondary),
                    ] {
                        let transfer_id = key.clone();
                        controls=controls.child(button(t,s.tr(label),style,move |s|s.call("transfer-resolved","respond_transfer",json!({
                            "transferId":transfer_id,"accepted":accepted,"automaticReceive":automatic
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
                body = body.child(controls);
            }
            s.tr("传输详情")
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
        state.append_transfer_files(
            json!([{"path":"/tmp/first","error":null},{"path":"/tmp/other","error":null}]),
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
