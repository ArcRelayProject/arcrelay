use super::*;

const TABS: [(&str, &str); 7] = [
    ("general", "通用"),
    ("connection", "设备与连接"),
    ("files", "文件共享"),
    ("clipboard", "剪贴板"),
    ("screenshot", "截图"),
    ("notifications", "声音与通知"),
    ("agent", "Agent 接入"),
];

impl State {
    pub(super) fn apply_settings(&mut self, next: Value) {
        if !next.is_object() || num(&next, "revision") < num(self.datum("settings"), "revision") {
            return;
        }
        for (key, property) in [
            ("device-name", "deviceName"),
            ("clipboard-shortcut", "clipboardShortcut"),
            ("screenshot-shortcut", "screenshotShortcut"),
            ("screenshot-template", "screenshotFileNameTemplate"),
        ] {
            if self.field_text(key).is_empty()
                || self.field_text(key) == str_at(self.datum("settings"), property)
            {
                self.field(key, str_at(&next, property));
            }
        }
        let web = &next["webFiles"];
        if self.field_text("site-name").is_empty() {
            self.field("site-name", str_at(web, "siteName"));
        }
        if self.field_text("site-port").is_empty() {
            self.field("site-port", num(web, "port").to_string());
        }
        if self.field_text("site-idle").is_empty() {
            self.field("site-idle", num(web, "sessionIdleMinutes").to_string());
        }
        let volume = num(&next["sounds"], "volume").to_string();
        if self.field_text("sound-volume").is_empty() {
            self.field("sound-volume", volume);
        }
        self.store("settings", next);
    }

    pub(super) fn refresh_settings(&self) {
        match self.settings_tab {
            "general" => {
                self.call("update", "get_app_update_status", Value::Null);
                self.retrieve("get_log_status");
            }
            "files" => {
                self.call("local-shares", "get_local_file_shares", Value::Null);
                self.call("web-status", "get_web_gateway_status", Value::Null);
                self.call("system-folders", "list_system_folders", Value::Null);
            }
            "clipboard" => {
                self.retrieve("get_clipboard_sensitive_settings");
                self.retrieve("get_clipboard_retention_days");
            }
            "notifications" => {
                self.retrieve("get_sound_mute_until");
                self.call("automations", "list_automations", Value::Null);
            }
            "agent" => {
                self.retrieve("list_mcp_clients");
                self.call(
                    "mcp-changes",
                    "list_mcp_configuration_changes",
                    json!({"limit":12}),
                );
            }
            "screenshot" => {}
            _ => self.retrieve("get_log_status"),
        }
    }

    fn update_privacy(&self, settings: Value) {
        self.call(
            "privacy",
            "update_privacy_settings",
            json!({"settings":settings}),
        );
    }

    fn show_file_link(&mut self, url: &str) {
        self.dialog_value = json!(url);
        self.data.remove("file-qr");
        self.modal = "file-qr";
        self.call("file-qr", "web_gateway_qr_code", json!({"url":url}));
    }

    fn reset_web_password(&mut self) {
        for key in ["web-password", "web-password-confirm"] {
            let mut value = TextEdit::new("");
            value.set_secure(true);
            self.fields.insert(key.to_owned(), value);
        }
    }

    fn save_web_policy(&mut self) {
        let web = &self.dialog_value["web"];
        let password = self.field_text("web-password");
        if web["mode"] == "password"
            && (!flag(web, "hasPassword") || !password.is_empty())
            && (password.len() < 8 || password != self.field_text("web-password-confirm"))
        {
            self.feedback(self.tr("密码至少 8 个字符，两次输入必须一致。"), true);
            return;
        }
        self.call("local-shares-updated","set_remote_file_share_web_policy",json!({"shareId":self.dialog_value["id"],
            "newPassword":(!password.is_empty()).then_some(password),
            "policy":{"mode":web["mode"],"listed":web["listed"],"allowPreview":web["allowPreview"],"allowDownload":web["allowDownload"]}}));
    }

    fn connect_at(&mut self) {
        let host = self.field_text("manual-host").trim();
        let port = self.field_text("manual-port").trim();
        let parsed = port.parse::<u16>().ok().filter(|p| *p > 0);
        if host.is_empty()
            || host.len() > 253
            || host.chars().any(char::is_whitespace)
            || (!port.is_empty() && parsed.is_none())
        {
            self.feedback(self.tr("请输入有效的 IP 或主机名；端口可留空。"), true);
            return;
        }
        self.call(
            "refresh-desktop",
            "connect_desktop_address",
            json!({"host":host,"port":parsed}),
        );
    }
}

fn boolean(s: &State, t: Theme, key: &'static str, title: &str, description: &str) -> El {
    let current = flag(s.datum("settings"), key);
    toggle_row(t, s.tr(title), s.tr(description), current, move |s| {
        s.patch(json!({key:!current}))
    })
}

fn nested_boolean(
    s: &State,
    t: Theme,
    parent: &'static str,
    key: &'static str,
    title: &str,
    description: &str,
) -> El {
    let current = flag(&s.datum("settings")[parent], key);
    toggle_row(t, s.tr(title), s.tr(description), current, move |s| {
        s.patch(json!({parent:{key:!current}}))
    })
}

fn choices(
    s: &State,
    t: Theme,
    key: &'static str,
    title: &str,
    description: &str,
    options: &[(&'static str, &str)],
) -> El {
    let current = str_at(s.datum("settings"), key);
    let controls = options.iter().map(|&(value, label)| {
        segment(t, s.tr(label), current == value, move |s| {
            s.patch(json!({key:value}))
        })
    });
    if options.len() > 4 {
        let controls: Vec<_> = controls.collect();
        let mut rows = col().w_full().gap(4.0).px(14.0).pb(10.0);
        let mut current = row().gap(5.0);
        for (index, control) in controls.into_iter().enumerate() {
            if index > 0 && index % 4 == 0 {
                rows = rows.child(current);
                current = row().gap(5.0);
            }
            current = current.child(control);
        }
        col()
            .child(item_row(t, s.tr(title), s.tr(description), el()))
            .child(rows.child(current))
    } else {
        item_row(
            t,
            s.tr(title),
            s.tr(description),
            row().gap(4.0).children(controls),
        )
    }
}

fn text_setting(
    s: &State,
    t: Theme,
    title: &str,
    description: &str,
    field_key: &'static str,
    setting_key: &'static str,
) -> El {
    let save = move |s: &mut State| {
        let value = s.field_text(field_key).trim();
        if !value.is_empty() {
            s.patch(json!({setting_key:value}));
        }
    };
    item_row(
        t,
        s.tr(title),
        s.tr(description),
        row()
            .gap(7.0)
            .center_y()
            .child(
                field(s, t, field_key, s.tr(title), false)
                    .w(200.0)
                    .on_submit(move |s: &mut State, _| save(s)),
            )
            .child(button(t, s.tr("保存"), Button::Secondary, save)),
    )
}

pub(super) fn view(s: &State, t: Theme) -> El {
    let active = if s.settings_tab.is_empty() {
        "connection"
    } else {
        s.settings_tab
    };
    let content = match active {
        "general" => general(s, t),
        "files" => file_settings(s, t),
        "clipboard" => clipboard(s, t),
        "screenshot" => screenshot(s, t),
        "notifications" => notifications(s, t),
        "agent" => agent(s, t),
        _ => connection(s, t),
    };
    col()
        .min_w(0.0)
        .min_h(0.0)
        .child(
            col()
                .w_full()
                .px(t.page_padding)
                .pt(20.0)
                .child(heading(t, s.tr("设置"), 28.0))
                .child(
                    row()
                        .h(59.0)
                        .gap(if t.narrow { 19.0 } else { 30.0 })
                        .pl(13.0)
                        .children(TABS.into_iter().map(|(key, label)| {
                            let label = s.tr(label);
                            let current = active == key;
                            col()
                                .min_h(43.0)
                                .gap(20.0)
                                .px(1.0)
                                .justify_end()
                                .role("tab")
                                .label(label.clone())
                                .on_press(move |s: &mut State| {
                                    s.settings_tab = key;
                                    s.refresh_settings();
                                })
                                .child(label_text(
                                    label,
                                    14.0,
                                    if current { 650.0 } else { 400.0 },
                                    if current { t.accent_text } else { t.muted },
                                ))
                                .child(el().w_full().h(2.0).fill(if current {
                                    t.accent
                                } else {
                                    rune::Color::TRANSPARENT
                                }))
                        })),
                )
                .child(line(t)),
        )
        .child(
            scroller(
                col()
                    .px(t.page_padding)
                    .pt(26.0)
                    .pb(30.0)
                    .w_full()
                    .child(content),
            )
            .grow(1.0),
        )
}

fn general(s: &State, t: Theme) -> El {
    let update = s.datum("update");
    let store = update["source"] == "microsoftStore";
    let version = update["currentVersion"].as_str().unwrap_or("—");
    let offered = str_at(&update["update"], "version");
    let controls = row()
        .gap(7.0)
        .child(button(t, s.tr("检查更新"), Button::Secondary, |s| {
            s.call("update", "check_for_app_update", Value::Null)
        }))
        .child(if store {
            button(t, s.tr("打开 Microsoft Store"), Button::Secondary, |s| {
                s.retrieve("open_microsoft_store")
            })
        } else if !offered.is_empty() {
            let version = offered.to_owned();
            button(t, s.tr("安装更新"), Button::Primary, move |s| {
                s.ask(format!("ArcRelay {version}"), s.tr("安装更新"), |s| {
                    s.retrieve("install_app_update")
                })
            })
        } else {
            el()
        });
    let mut body = col()
        .gap(18.0)
        .child(heading(t, s.tr("通用"), 22.0))
        .child(copy(t, s.tr("个性化外观、启动与更新")))
        .child(section(
            t,
            s.tr("外观"),
            card(t)
                .child(choices(
                    s,
                    t,
                    "theme",
                    "主题",
                    "选择界面的显示方式。",
                    &[("system", "跟随系统"), ("light", "浅色"), ("dark", "深色")],
                ))
                .child(line(t))
                .child(choices(
                    s,
                    t,
                    "language",
                    "语言",
                    "选择 ArcRelay 的界面显示语言。",
                    &[
                        ("system", "跟随系统"),
                        ("zhCn", "简体中文"),
                        ("enUs", "English"),
                        ("jaJp", "日本語"),
                        ("koKr", "한국어"),
                        ("deDe", "Deutsch"),
                        ("frFr", "Français"),
                        ("esEs", "Español"),
                        ("ptBr", "Português (Brasil)"),
                    ],
                )),
        ))
        .child(section(
            t,
            s.tr("启动设置"),
            card(t)
                .child(boolean(
                    s,
                    t,
                    "launchAtStartup",
                    "登录时自动启动",
                    "自动保持设备连接和附近传输可用。",
                ))
                .child(line(t))
                .child(boolean(
                    s,
                    t,
                    "launchSilently",
                    "静默启动",
                    "下次启动时仅在后台运行，可从托盘打开主页面。",
                )),
        ))
        .child(section(
            t,
            s.tr("更新"),
            card(t)
                .child(boolean(
                    s,
                    t,
                    "autoUpdateEnabled",
                    "自动检查更新",
                    "启动后及每 6 小时检查一次所选更新通道。",
                ))
                .child(line(t))
                .child(
                    choices(
                        s,
                        t,
                        "updateChannel",
                        "更新通道",
                        "",
                        &[("stable", "稳定版"), ("test", "测试版")],
                    )
                    .disabled(store),
                )
                .child(line(t))
                .child(item_row(
                    t,
                    s.tr("应用更新"),
                    format!("{} {version}", s.tr("版本")),
                    controls,
                )),
        ));
    if cfg!(target_os = "macos") {
        body = body.child(section(
            t,
            s.tr("权限"),
            card(t).child(item_row(
                t,
                s.tr("完全磁盘访问"),
                "",
                button(t, s.tr("前往系统设置"), Button::Secondary, |s| {
                    s.retrieve("open_full_disk_access_settings")
                }),
            )),
        ));
    }
    body.child(item_row(
        t,
        "ArcRelay",
        format!("{} {version}", s.tr("版本")),
        button(t, s.tr("退出应用"), Button::Danger, |s| {
            s.ask(
                s.tr("退出 ArcRelay？"),
                s.tr("退出后，本机会停止设备连接和同步。"),
                |s| s.call("quiet", "quit_app", Value::Null),
            )
        }),
    ))
}

fn connection(s: &State, t: Theme) -> El {
    let name = str_at(&s.desktop, "localDeviceName");
    let local = if name.is_empty() {
        str_at(s.datum("settings"), "deviceName")
    } else {
        name
    };
    let port = num(&s.desktop, "port");
    let online = flag(&s.desktop, "serverRunning");
    let peers = list(&s.desktop["pairedDevices"]);
    let connected = list(&s.desktop["connectedDevices"]);
    let pending = &s.desktop["pendingPairing"];
    let selected_id = if s.selected_device.is_empty() {
        peers
            .iter()
            .find(|peer| {
                connected
                    .iter()
                    .any(|connected| connected["id"] == peer["id"])
            })
            .or_else(|| peers.first())
            .map_or("__local__", |peer| str_at(peer, "id"))
    } else {
        s.selected_device.as_str()
    };
    let open_add = |s: &mut State| {
        s.modal = "connect";
        s.retrieve("discover_desktop_devices");
    };
    let mut body = col()
        .gap(18.0)
        .child(
            col()
                .gap(8.0)
                .child(heading(t, s.tr("设备与连接"), 20.0))
                .child(copy(t, s.tr("管理已配对设备与安全连接"))),
        )
        .child(
            row()
                .h(45.0)
                .center_y()
                .gap(11.0)
                .child(strong(
                    t,
                    format!("{} {}", peers.len(), s.tr("台已配对设备")),
                ))
                .child(label_text("·", 13.0, 400.0, t.muted))
                .child(label_text(
                    format!("{} {}", connected.len(), s.tr("台在线")),
                    14.0,
                    600.0,
                    t.success,
                ))
                .child(el().grow(1.0))
                .child(
                    button_icon(t, s.tr("添加设备"), Button::Primary, "Plus", open_add)
                        .h(36.0)
                        .px(20.0)
                        .disabled(!online),
                ),
        );
    if pending.is_object() {
        let grants = list(&pending["grants"]);
        let selection = list(s.datum("pairing-grants"));
        let mut banner = card(t)
            .fill(t.accent_soft)
            .padding(14.0)
            .gap(9.0)
            .child(strong(t, s.tr("有新的配对请求")))
            .child(strong(t, str_at(pending, "deviceName")))
            .child(chip(t, str_at(pending, "pairingCode")));
        for grant in grants {
            let key = id(grant);
            let enabled = !selection.iter().any(|part| part == &key);
            banner = banner.child(toggle_row(
                t,
                s.tr(str_at(grant, "label")),
                s.tr(str_at(grant, "direction")),
                enabled,
                move |s| {
                    let mut choices = list(s.datum("pairing-grants")).to_vec();
                    if enabled {
                        choices.push(json!(key));
                    } else {
                        choices.retain(|part| part != &key);
                    }
                    s.store("pairing-grants", json!(choices));
                },
            ));
        }
        banner = banner.child(
            row()
                .gap(8.0)
                .justify_end()
                .child(button(t, s.tr("拒绝"), Button::Danger, |s| {
                    s.call(
                        "refresh-desktop",
                        "respond_pairing",
                        json!({"accepted":false,"approvedGrantIds":null}),
                    )
                }))
                .child(button(t, s.tr("接受"), Button::Primary, |s| {
                    let grants = list(&s.desktop["pendingPairing"]["grants"])
                        .iter()
                        .map(id)
                        .filter(|key| {
                            !list(s.datum("pairing-grants"))
                                .iter()
                                .any(|part| part == key)
                        })
                        .collect::<Vec<_>>();
                    s.call(
                        "refresh-desktop",
                        "respond_pairing",
                        json!({"accepted":true,"approvedGrantIds":grants}),
                    );
                })),
        );
        body = body.child(banner);
    }
    for pair in list(&s.desktop["outgoingPairings"]) {
        body = body.child(card(t).child(item_row(
            t,
            str_at(pair, "deviceName"),
            s.tr("等待对方确认"),
            chip(t, str_at(pair, "pairingCode")),
        )));
    }
    let device_button =
        |key: String, name: &str, available: bool, local_device: bool, manual: bool| {
            let selected = selected_id == key;
            let state = s.tr(if available {
                if local_device { "可连接" } else { "在线" }
            } else if local_device {
                "服务停止"
            } else {
                "离线"
            });
            let name = name.to_owned();
            row()
                .w_full()
                .h(76.0)
                .center_y()
                .gap(10.0)
                .px(12.0)
                .radius(11.0)
                .fill(if selected {
                    t.accent_soft
                } else {
                    rune::Color::TRANSPARENT
                })
                .hover(t.hover)
                .label(name.clone())
                .role("button")
                .on_press(move |s: &mut State| s.selected_device.clone_from(&key))
                .child(if selected {
                    el().absolute(0.0, 0.0)
                        .w(3.0)
                        .h_full()
                        .radius(3.0)
                        .fill(t.accent)
                } else {
                    el().absolute(0.0, 0.0)
                })
                .child(
                    row()
                        .size(38.0, 38.0)
                        .center_y()
                        .justify_center()
                        .radius(10.0)
                        .fill(t.raised)
                        .border(1.0, t.border)
                        .child(icon(
                            if local_device {
                                "DesktopTower"
                            } else {
                                "DeviceMobile"
                            },
                            20.0,
                            if selected { t.accent } else { t.secondary },
                            false,
                        )),
                )
                .child(
                    col()
                        .grow(1.0)
                        .min_w(0.0)
                        .gap(5.0)
                        .child(label_text(name, 13.0, 640.0, t.text).max_lines(1))
                        .child(
                            row()
                                .gap(6.0)
                                .center_y()
                                .child(el().size(6.0, 6.0).radius(3.0).fill(if available {
                                    t.success
                                } else {
                                    t.muted
                                }))
                                .child(label_text(
                                    state,
                                    11.0,
                                    400.0,
                                    if available { t.success } else { t.muted },
                                )),
                        ),
                )
                .child(if local_device {
                    chip(t, s.tr("本机"))
                } else if manual {
                    chip(t, s.tr("手动"))
                } else {
                    el()
                })
                .child(icon("CaretRight", 15.0, t.muted, false))
        };
    let mut devices = col()
        .w(if t.narrow { 238.0 } else { 293.0 })
        .fill(t.sidebar)
        .child(
            row()
                .w_full()
                .h(57.0)
                .px(20.0)
                .center_y()
                .justify_between()
                .child(heading(t, s.tr("我的设备"), 16.0))
                .child(chip(t, (peers.len() + 1).to_string())),
        )
        .child(line(t));
    let mut list_view = col().w_full().padding(9.0).child(device_button(
        "__local__".to_owned(),
        local,
        online,
        true,
        false,
    ));
    for peer in peers {
        let key = id(peer);
        let available = connected.iter().any(|device| device["id"] == key);
        list_view = list_view.child(device_button(
            key,
            str_at(peer, "name"),
            available,
            false,
            !flag(peer, "autoConnect"),
        ));
    }
    devices = devices.child(list_view).child(el().grow(1.0));
    let peer = peers.iter().find(|peer| peer["id"] == selected_id);
    let device_name = peer.map_or(local, |peer| str_at(peer, "name"));
    let available = peer.map_or(online, |peer| {
        connected.iter().any(|device| device["id"] == peer["id"])
    });
    let local_device = peer.is_none();
    let mut facts = row().w_full().gap(14.0);
    let property = |label: &str, value: String| {
        col()
            .gap(7.0)
            .grow(1.0)
            .min_w(0.0)
            .child(label_text(s.tr(label), 12.0, 400.0, t.muted))
            .child(label_text(value, 12.0, 570.0, t.text).wrap())
    };
    if let Some(peer) = peer {
        facts = facts
            .child(property("连接方式", s.tr("局域网 · QUIC 安全连接")))
            .child(property("设备身份", str_at(peer, "id").to_owned()));
    } else {
        facts = facts
            .child(property(
                "系统",
                str_at(&s.desktop, "localPlatform").to_owned(),
            ))
            .child(property("网络端口", port.to_string()))
            .child(property("安全连接", "QUIC · TLS 1.3".to_owned()));
    }
    let controller = &s.desktop["activeInputDevice"];
    let current_control = if controller.is_null() {
        s.tr("无设备正在控制")
    } else if controller["id"] == selected_id {
        s.tr("这台设备正在控制本机")
    } else {
        format!("{} · {}", str_at(controller, "name"), s.tr("控制中"))
    };
    let description = s.tr(if available {
        if local_device {
            "本机可连接"
        } else {
            "在线"
        }
    } else if local_device {
        "连接服务已停止"
    } else {
        "离线"
    });
    let mut detail = col()
        .grow(1.0)
        .min_w(0.0)
        .gap(14.0)
        .px(24.0)
        .pt(24.0)
        .pb(25.0)
        .child(
            row()
                .gap(15.0)
                .center_y()
                .child(
                    row()
                        .size(52.0, 52.0)
                        .center_y()
                        .justify_center()
                        .radius(9.0)
                        .fill(t.accent_soft)
                        .child(icon(
                            if local_device {
                                "DesktopTower"
                            } else {
                                "DeviceMobile"
                            },
                            29.0,
                            t.accent,
                            false,
                        )),
                )
                .child(
                    col()
                        .gap(6.0)
                        .grow(1.0)
                        .min_w(0.0)
                        .child(heading(t, device_name, 22.0).max_lines(1))
                        .child(
                            row()
                                .gap(6.0)
                                .center_y()
                                .child(el().size(7.0, 7.0).radius(4.0).fill(if available {
                                    t.success
                                } else {
                                    t.muted
                                }))
                                .child(label_text(
                                    description,
                                    11.0,
                                    400.0,
                                    if available { t.success } else { t.muted },
                                )),
                        ),
                ),
        )
        .child(col().pt(7.0).pb(5.0).child(facts))
        .child(line(t))
        .child(
            row()
                .center_y()
                .gap(13.0)
                .child(
                    row()
                        .size(38.0, 38.0)
                        .center_y()
                        .justify_center()
                        .radius(10.0)
                        .child(icon("HandTap", 20.0, t.muted, false)),
                )
                .child(
                    col()
                        .grow(1.0)
                        .min_w(0.0)
                        .gap(5.0)
                        .child(strong(t, s.tr("当前控制")))
                        .child(label_text(current_control, 11.0, 400.0, t.muted)),
                )
                .child(chip(
                    t,
                    s.tr(if controller.is_null() {
                        "空闲"
                    } else {
                        "控制中"
                    }),
                )),
        )
        .child(line(t));
    if let Some(peer) = peer {
        let id = id(peer);
        let connect = id.clone();
        let forget = id.clone();
        let auto = flag(peer, "autoConnect");
        detail = detail
            .child(
                row()
                    .center_y()
                    .gap(13.0)
                    .child(
                        row()
                            .size(38.0, 38.0)
                            .center_y()
                            .justify_center()
                            .radius(10.0)
                            .child(icon("Link", 20.0, t.muted, false)),
                    )
                    .child(
                        col()
                            .grow(1.0)
                            .min_w(0.0)
                            .gap(5.0)
                            .child(strong(t, s.tr("自动连接")))
                            .child(label_text(
                                s.tr(if auto {
                                    "设备可用时自动重新连接"
                                } else {
                                    "仅在你点击连接时建立连接"
                                }),
                                11.0,
                                400.0,
                                t.muted,
                            )),
                    )
                    .child(switch(t, s.tr("自动连接"), auto, move |s| {
                        s.call(
                            "refresh-desktop",
                            "set_device_auto_connect",
                            json!({"deviceId":id,"enabled":!auto}),
                        )
                    })),
            )
            .child(line(t))
            .child(
                row()
                    .gap(14.0)
                    .pt(10.0)
                    .child(
                        button_icon(
                            t,
                            s.tr(if available { "断开" } else { "重新连接" }),
                            Button::Secondary,
                            if available { "Power" } else { "Link" },
                            move |s| {
                                s.call(
                                    "refresh-desktop",
                                    if available {
                                        "disconnect_device"
                                    } else {
                                        "connect_desktop_device"
                                    },
                                    json!({"deviceId":connect}),
                                )
                            },
                        )
                        .grow(1.0)
                        .h(36.0),
                    )
                    .child(
                        button_icon(t, s.tr("忘记设备"), Button::Danger, "Trash", move |s| {
                            let id = forget.clone();
                            s.ask(
                                s.tr("忘记此设备？"),
                                s.tr("再次连接时需要重新配对。"),
                                move |s| {
                                    s.call(
                                        "refresh-desktop",
                                        "forget_paired_device",
                                        json!({"deviceId":id}),
                                    )
                                },
                            );
                        })
                        .grow(1.0)
                        .h(36.0),
                    ),
            );
    } else {
        detail = detail.child(
            card(t)
                .padding(13.0)
                .gap(8.0)
                .child(strong(t, s.tr("连接另一台设备")))
                .child(copy(t, s.tr("添加设备后，可在这里管理连接与控制状态。")))
                .child(button_icon(
                    t,
                    s.tr("添加设备"),
                    Button::Primary,
                    "Plus",
                    open_add,
                )),
        );
    }
    let logs = s.datum("get_log_status");
    let detailed = logs["detailedUntilMs"].as_u64().is_some();
    let info = format!(
        "ArcRelay\n{}: {port}\n{}: TLS 1.3\n{}: {}",
        s.tr("端口"),
        s.tr("加密"),
        s.tr("状态"),
        s.tr(if online { "已就绪" } else { "已停止" })
    );
    body.child(
        row()
            .w_full()
            .min_h(415.0)
            .radius(15.0)
            .clip_rounded(15.0)
            .border(1.0, t.strong_border)
            .child(devices)
            .child(el().w(1.0).fill(t.border))
            .child(detail),
    )
    .child(section(
        t,
        s.tr("本机连接"),
        card(t)
            .child(text_setting(
                s,
                t,
                "设备名称",
                "",
                "device-name",
                "deviceName",
            ))
            .child(item_row(
                t,
                s.tr("连接信息"),
                format!("{} {port}", s.tr("端口")),
                button_tx(
                    t,
                    s.tr("复制连接信息"),
                    Button::Secondary,
                    move |s, tx| {
                        tx.copy(info.clone());
                        s.feedback(s.tr("诊断信息已复制"), false);
                    },
                ),
            )),
    ))
    .child(section(
        t,
        s.tr("诊断"),
        card(t)
            .child(item_row(
                t,
                s.tr("运行日志"),
                str_at(logs, "currentLogFile"),
                row()
                    .gap(7.0)
                    .child(button(
                        t,
                        s.tr("打开日志目录"),
                        Button::Secondary,
                        |s| s.retrieve("open_log_directory"),
                    ))
                    .child(button(t, s.tr("导出诊断包"), Button::Secondary, |s| {
                        s.retrieve("export_diagnostic_bundle")
                    })),
            ))
            .child(toggle_row(
                t,
                s.tr("详细日志"),
                "",
                detailed,
                move |s| {
                    s.call(
                        "get_log_status",
                        "set_detailed_logging",
                        json!({"enabled":!detailed}),
                    )
                },
            )),
    ))
}

fn file_settings(s: &State, t: Theme) -> El {
    let web = s.datum("web-status");
    let address = list(&web["addresses"])
        .first()
        .and_then(Value::as_str)
        .unwrap_or("");
    let mut local = card(t);
    for share in list(s.datum("local-shares")) {
        let key = id(share);
        let remove = key.clone();
        let revoke = key.clone();
        let policy = share.clone();
        let web_policy = &share["web"];
        let slug = str_at(web_policy, "slug");
        let clickable = web_policy["mode"] != "disabled" && !address.is_empty() && !slug.is_empty();
        let share_url = format!("{}/s/{slug}", address.trim_end_matches('/'));
        let writable = flag(share, "writable");
        local = local
            .child(item_row(
                t,
                str_at(share, "name"),
                str_at(share, "path"),
                row()
                    .gap(5.0)
                    .center_y()
                    .child(button(
                        t,
                        s.tr(if writable { "可读写" } else { "只读" }),
                        Button::Secondary,
                        move |s| {
                            s.call(
                                "local-shares-updated",
                                "set_remote_file_share_writable",
                                json!({"shareId":key,"writable":!writable}),
                            )
                        },
                    ))
                    .child(icon_button(
                        t,
                        s.tr("网页访问"),
                        "GlobeHemisphereWest",
                        move |s| {
                            s.dialog_value = policy.clone();
                            s.reset_web_password();
                            s.modal = "web-policy";
                        },
                    ))
                    .child(
                        icon_button(t, s.tr("分享链接"), "Link", move |s| {
                            s.show_file_link(&share_url)
                        })
                        .disabled(!clickable),
                    )
                    .child(
                        icon_button(t, s.tr("撤销访问"), "Shield", move |s| {
                            let share = revoke.clone();
                            s.ask(s.tr("撤销网页会话？"), "", move |s| {
                                s.call(
                                    "web-revoke",
                                    "revoke_web_sessions",
                                    json!({"shareId":share}),
                                )
                            });
                        })
                        .disabled(!clickable),
                    )
                    .child(icon_button(t, s.tr("停止共享"), "Trash", move |s| {
                        let key = remove.clone();
                        s.ask(s.tr("停止共享？"), "", move |s| {
                            s.call(
                                "local-shares-updated",
                                "remove_remote_file_share",
                                json!({"shareId":key}),
                            )
                        });
                    })),
            ))
            .child(line(t));
    }
    local = local.child(item_row(
        t,
        s.tr("共享文件夹"),
        "",
        button_icon(t, s.tr("添加文件夹"), Button::Primary, "Plus", |s| {
            s.call("local-shares-updated", "add_remote_file_share", Value::Null)
        }),
    ));
    let enabled = flag(&s.datum("settings")["webFiles"], "enabled");
    let mut gateway=card(t).child(toggle_row(t,s.tr("启用网页文件访问"),"",enabled,move |s|{
            if enabled {s.patch(json!({"webFiles":{"enabled":false}}))}
            else{s.ask(s.tr("启用网页文件访问？"),s.tr("同一局域网内的浏览器可以访问允许公开的共享文件夹。"),|s|s.patch(json!({"webFiles":{"enabled":true}})));}
        }))
        .child(nested_boolean(s,t,"webFiles","allowVpnPrivate","允许 VPN 私有网络访问",""))
        .child(item_row(t,s.tr("站点名称"),"",field(s,t,"site-name",s.tr("站点名称"),false).w(250.0)))
        .child(item_row(t,s.tr("端口"),"",field(s,t,"site-port",s.tr("端口"),false).w(250.0)))
        .child(item_row(t,s.tr("会话空闲时长"),"",field(s,t,"site-idle",s.tr("分钟"),false).w(250.0)))
        .child(row().justify_end().padding(12.0).child(button(t,s.tr("保存"),Button::Primary,|s|{
            if let (Ok(port),Ok(idle))=(s.field_text("site-port").parse::<u16>(),s.field_text("site-idle").parse::<u32>()){
                s.patch(json!({"webFiles":{"siteName":s.field_text("site-name"),"port":port,"sessionIdleMinutes":idle}}));
            }
        })));
    for address in list(&web["addresses"]).iter().filter_map(Value::as_str) {
        let address = address.to_owned();
        let open_url = address.clone();
        let qr = address.clone();
        gateway = gateway.child(item_row(
            t,
            address,
            "",
            row()
                .gap(7.0)
                .child(button(t, s.tr("打开"), Button::Secondary, move |s| {
                    s.call("quiet", "open_web_gateway_url", json!({"url":open_url}))
                }))
                .child(button(t, s.tr("二维码"), Button::Secondary, move |s| {
                    s.show_file_link(&qr)
                })),
        ));
    }
    gateway = gateway.child(item_row(
        t,
        s.tr("网页会话"),
        num(web, "sessionCount").to_string(),
        button(t, s.tr("撤销所有会话"), Button::Danger, |s| {
            s.ask(s.tr("撤销所有网页会话？"), "", |s| {
                s.call("web-revoke", "revoke_web_sessions", json!({"shareId":null}))
            })
        }),
    ));
    col()
        .gap(18.0)
        .child(heading(t, s.tr("文件共享"), 22.0))
        .child(section(t, s.tr("本机共享文件夹"), local))
        .child(section(t, s.tr("网页文件访问"), gateway))
}

fn clipboard(s: &State, t: Theme) -> El {
    let sensitivity = s.datum("get_clipboard_sensitive_settings");
    let options = [
        ("enabled", "检测敏感内容"),
        ("credentialAssignments", "凭证赋值"),
        ("bearerTokens", "Bearer 令牌"),
        ("privateKeys", "私钥"),
        ("saveSensitive", "记录敏感内容"),
    ];
    let mut rules = card(t);
    for (key, label) in options {
        let value = flag(sensitivity, key);
        rules = rules.child(toggle_row(t, s.tr(label), "", value, move |s| {
            let mut settings = s.datum("get_clipboard_sensitive_settings").clone();
            settings[key] = json!(!value);
            s.call(
                "get_clipboard_sensitive_settings",
                "set_clipboard_sensitive_settings",
                json!({"settings":settings}),
            );
        }));
    }
    let retention = s
        .datum("get_clipboard_retention_days")
        .as_u64()
        .unwrap_or(0);
    let keywords = list(&sensitivity["customKeywords"])
        .iter()
        .filter_map(Value::as_str)
        .collect::<Vec<_>>()
        .join(", ");
    let prepared = keywords.clone();
    rules = rules.child(item_row(
        t,
        s.tr("自定义关键词"),
        keywords,
        row()
            .gap(7.0)
            .child(
                field(
                    s,
                    t,
                    "sensitive-keywords",
                    s.tr("关键词，以逗号分隔"),
                    false,
                )
                .w(210.0),
            )
            .child(button(t, s.tr("保存"), Button::Secondary, move |s| {
                let mut settings = s.datum("get_clipboard_sensitive_settings").clone();
                let input = s
                    .fields
                    .get("sensitive-keywords")
                    .map_or(prepared.as_str(), |edit| edit.text.as_str());
                settings["customKeywords"] = json!(
                    input
                        .split([',', '，', '\n'])
                        .map(str::trim)
                        .filter(|word| !word.is_empty())
                        .collect::<Vec<_>>()
                );
                s.call(
                    "get_clipboard_sensitive_settings",
                    "set_clipboard_sensitive_settings",
                    json!({"settings":settings}),
                );
            })),
    ));
    col()
        .gap(17.0)
        .child(heading(t, s.tr("剪贴板"), 22.0))
        .child(section(
            t,
            s.tr("保存与访问"),
            card(t)
                .child(boolean(s, t, "clipboardEnabled", "启用剪贴板历史", ""))
                .child(text_setting(
                    s,
                    t,
                    "剪贴板快捷键",
                    "",
                    "clipboard-shortcut",
                    "clipboardShortcut",
                ))
                .child(item_row(
                    t,
                    s.tr("剪贴板保留天数"),
                    retention.to_string(),
                    row()
                        .gap(7.0)
                        .child(field(s, t, "retention-days", s.tr("天数"), false).w(100.0))
                        .child(button(t, s.tr("保存"), Button::Secondary, |s| {
                            if let Ok(days) = s.field_text("retention-days").parse::<u32>() {
                                s.call(
                                    "get_clipboard_retention_days",
                                    "set_clipboard_retention_days",
                                    json!({"days":days}),
                                );
                            }
                        })),
                )),
        ))
        .child(section(
            t,
            s.tr("跨设备同步"),
            card(t)
                .child(boolean(s, t, "clipboardSyncEnabled", "同步剪贴板", ""))
                .child(boolean(
                    s,
                    t,
                    "clipboardSyncUpdateSystemClipboard",
                    "收到内容时更新系统剪贴板",
                    "",
                ))
                .child(boolean(s, t, "clipboardReceiveFiles", "接收文件", ""))
                .child(boolean(
                    s,
                    t,
                    "clipboardSyncEditsAndDeletes",
                    "同步编辑和删除",
                    "",
                ))
                .child(boolean(s, t, "clipboardSyncFavorites", "同步收藏", ""))
                .child(boolean(
                    s,
                    t,
                    "clipboardLockWhenOwnerUnconfirmed",
                    "身份未确认时锁定同步",
                    "",
                )),
        ))
        .child(section(
            t,
            s.tr("使用方式"),
            card(t)
                .child(boolean(
                    s,
                    t,
                    "clipboardAutoFocusSearch",
                    "打开时聚焦搜索框",
                    "",
                ))
                .child(choices(
                    s,
                    t,
                    "clipboardSortBy",
                    "排序方式",
                    "",
                    &[("updatedAt", "最近使用"), ("createdAt", "复制时间")],
                )),
        ))
        .child(section(t, s.tr("敏感内容规则"), rules))
        .child(section(
            t,
            s.tr("记录维护"),
            card(t).child(item_row(
                t,
                s.tr("剪贴板历史"),
                "",
                row()
                    .gap(7.0)
                    .child(button(
                        t,
                        s.tr("合并设备历史"),
                        Button::Secondary,
                        |s| s.retrieve("clipboard_merge_devices"),
                    ))
                    .child(button(t, s.tr("清空历史"), Button::Danger, |s| {
                        s.ask(
                            s.tr("清空剪贴板历史？"),
                            s.tr("此操作无法撤销。"),
                            |s| s.retrieve("clipboard_clear_history"),
                        )
                    })),
            )),
        ))
}

fn screenshot(s: &State, t: Theme) -> El {
    col()
        .gap(17.0)
        .child(heading(t, s.tr("截图"), 22.0))
        .child(section(
            t,
            s.tr("快捷键与启动"),
            card(t)
                .child(boolean(
                    s,
                    t,
                    "enhancedScreenshotEnabled",
                    "启用增强截图",
                    "",
                ))
                .child(text_setting(
                    s,
                    t,
                    "截图快捷键",
                    "",
                    "screenshot-shortcut",
                    "screenshotShortcut",
                ))
                .child(item_row(
                    t,
                    s.tr("测试截图"),
                    "",
                    row()
                        .gap(7.0)
                        .child(button(t, s.tr("截图"), Button::Primary, |s| {
                            s.retrieve("start_screenshot_capture")
                        }))
                        .child(button(
                            t,
                            s.tr("打开截图设置"),
                            Button::Secondary,
                            |s| s.retrieve("open_sniptra_settings"),
                        )),
                )),
        ))
        .child(section(
            t,
            s.tr("捕获"),
            card(t).child(boolean(s, t, "screenshotIncludeCursor", "包括鼠标指针", "")),
        ))
        .child(section(
            t,
            s.tr("输出"),
            card(t)
                .child(choices(
                    s,
                    t,
                    "screenshotFormat",
                    "图片格式",
                    "",
                    &[("png", "PNG"), ("jpeg", "JPEG"), ("webp", "WebP")],
                ))
                .child(text_setting(
                    s,
                    t,
                    "文件名模板",
                    "",
                    "screenshot-template",
                    "screenshotFileNameTemplate",
                )),
        ))
}

fn notifications(s: &State, t: Theme) -> El {
    let mut preferences = card(t);
    for (key, label) in [
        ("enabled", "系统通知"),
        ("onlyWhenInactive", "仅在应用未激活时通知"),
        ("showPreviews", "显示通知预览"),
        ("pairingRequests", "配对请求"),
        ("transferRequests", "传输请求"),
        ("transferCompleted", "传输完成"),
        ("transferFailed", "传输失败"),
        ("remoteFileCompleted", "远程文件完成"),
        ("remoteFileFailed", "远程文件失败"),
        ("printCompleted", "打印完成"),
        ("printFailed", "打印失败"),
        ("deviceConnections", "设备连接"),
        ("workflowActionRequired", "自动化需要确认"),
        ("workflowCompleted", "自动化完成"),
        ("workflowFailed", "自动化失败"),
        ("inputPermissionRequired", "输入权限"),
        ("agentNotifications", "Agent 通知"),
        ("updateAvailable", "应用更新"),
    ] {
        preferences = preferences
            .child(nested_boolean(s, t, "notifications", key, label, ""))
            .child(line(t));
    }
    preferences = preferences.child(item_row(
        t,
        s.tr("发送测试通知"),
        "",
        button(t, s.tr("发送测试通知"), Button::Secondary, |s| {
            s.retrieve("show_test_system_notification")
        }),
    ));
    let sounds = &s.datum("settings")["sounds"];
    let mute = s.datum("get_sound_mute_until").is_number();
    let mut audio = card(t)
        .child(nested_boolean(s, t, "sounds", "enabled", "启用声音", ""))
        .child(nested_boolean(
            s,
            t,
            "sounds",
            "muteDuringPrivacy",
            "投屏隐私开启时静音",
            "",
        ))
        .child(toggle_row(t, s.tr("暂时静音"), "", mute, move |s| {
            s.call(
                "get_sound_mute_until",
                "set_sound_temporary_mute",
                json!({"muted":!mute}),
            )
        }))
        .child(item_row(
            t,
            s.tr("音量"),
            "",
            row()
                .center_y()
                .gap(7.0)
                .child(field(s, t, "sound-volume", s.tr("音量"), false).w(80.0))
                .child(button(t, s.tr("保存"), Button::Secondary, |s| {
                    if let Ok(volume) = s.field_text("sound-volume").parse::<u8>() {
                        s.patch(json!({"sounds":{"volume":volume.min(100)}}));
                    }
                })),
        ));
    for (key, label) in [
        ("clipboardAdded", "添加剪贴板"),
        ("clipboardReceived", "收到剪贴板"),
        ("clipboardUsed", "使用剪贴板"),
        ("transferRequest", "传输请求"),
        ("transferSent", "已发送文件"),
        ("transferReceived", "已接收文件"),
        ("transferFailed", "传输失败"),
        ("actionStarted", "动作开始"),
        ("actionSucceeded", "动作成功"),
        ("actionFailed", "动作失败"),
        ("automationStarted", "自动化开始"),
        ("automationConfirmation", "自动化需要确认"),
        ("automationSucceeded", "自动化成功"),
        ("automationFailed", "自动化失败"),
        ("automationInterrupted", "自动化中断"),
    ] {
        let value = flag(sounds, key);
        audio = audio.child(line(t)).child(item_row(
            t,
            s.tr(label),
            "",
            row()
                .gap(8.0)
                .center_y()
                .child(button_icon(
                    t,
                    s.tr("试听"),
                    Button::Quiet,
                    "Play",
                    move |s| s.call("quiet", "preview_sound", json!({"event":key})),
                ))
                .child(switch(t, s.tr(label), value, move |s| {
                    s.patch(json!({"sounds":{key:!value}}))
                })),
        ));
    }
    for rule in list(s.datum("automations")) {
        let id = id(rule);
        let enabled = !list(&sounds["mutedAutomationIds"])
            .iter()
            .any(|key| key == &id);
        audio = audio.child(toggle_row(
            t,
            str_at(rule, "name"),
            s.tr("自动化声音"),
            enabled,
            move |s| {
                let mut ids = list(&s.datum("settings")["sounds"]["mutedAutomationIds"]).to_vec();
                if enabled {
                    ids.push(json!(id));
                } else {
                    ids.retain(|key| key != &id);
                }
                s.patch(json!({"sounds":{"mutedAutomationIds":ids}}));
            },
        ));
    }
    audio = audio.child(item_row(
        t,
        s.tr("恢复默认声音设置"),
        "",
        button(t, s.tr("恢复默认"), Button::Secondary, |s| {
            s.call("settings", "reset_sound_preferences", Value::Null)
        }),
    ));
    col()
        .gap(17.0)
        .child(heading(t, s.tr("声音与通知"), 22.0))
        .child(section(t, s.tr("声音"), audio))
        .child(section(t, s.tr("系统通知"), preferences))
}

const MCP_PERMISSIONS: [(&str, &str); 6] = [
    ("notifications", "发送通知"),
    ("read", "读取自动化"),
    ("manage", "编辑自动化"),
    ("enable", "启用自动化"),
    ("execute", "执行自动化"),
    ("scripts", "执行脚本"),
];

fn agent(s: &State, t: Theme) -> El {
    let mut clients=card(t).child(item_row(t,s.tr("Agent 客户端"),"",button(t,s.tr("添加客户端"),Button::Primary,|s|{
        s.field("mcp-name","");
        s.dialog_value=json!({"permissions":{"notifications":true,"read":true,"manage":false,"enable":false,"execute":false,"scripts":false}});
        s.modal="mcp-create";
    })));
    for client in list(s.datum("list_mcp_clients")) {
        let id = id(client);
        let config = id.clone();
        let rotate = id.clone();
        let manage = client.clone();
        clients = clients.child(line(t)).child(item_row(
            t,
            str_at(client, "name"),
            s.tr(if flag(client, "revoked") {
                "已撤销"
            } else {
                "已启用"
            }),
            row()
                .gap(5.0)
                .child(button(t, s.tr("配置"), Button::Secondary, move |s| {
                    s.call(
                        "mcp-config",
                        "get_mcp_client_config",
                        json!({"clientId":config}),
                    )
                }))
                .child(button(t, s.tr("权限"), Button::Secondary, move |s| {
                    s.dialog_value = manage.clone();
                    s.modal = "mcp-create";
                }))
                .child(button(
                    t,
                    s.tr("轮换令牌"),
                    Button::Secondary,
                    move |s| {
                        let key = rotate.clone();
                        s.ask(s.tr("轮换令牌？"), "", move |s| {
                            s.call(
                                "mcp-client-created",
                                "rotate_mcp_client_token",
                                json!({"clientId":key}),
                            )
                        });
                    },
                ))
                .child(button(t, s.tr("撤销"), Button::Danger, move |s| {
                    let key = id.clone();
                    s.ask(s.tr("撤销客户端？"), "", move |s| {
                        s.call(
                            "mcp-client-updated",
                            "revoke_mcp_client",
                            json!({"clientId":key}),
                        )
                    });
                }))
                .disabled(flag(client, "revoked")),
        ));
    }
    let mut audit = card(t);
    for item in list(s.datum("mcp-changes")) {
        audit = audit.child(item_row(
            t,
            str_at(item, "entity"),
            format!("{} · {}", str_at(item, "actor"), str_at(item, "status")),
            copy(t, str_at(item, "createdAt")),
        ));
    }
    col()
        .gap(17.0)
        .child(heading(t, s.tr("Agent 接入"), 22.0))
        .child(section(t, s.tr("Agent 客户端"), clients))
        .child(section(t, s.tr("配置变更"), audit))
}

pub(super) fn privacy(s: &State, t: Theme) -> El {
    let snapshot = &s.desktop["privacy"];
    let settings = &snapshot["settings"];
    let active = flag(snapshot, "active");
    let manual = flag(snapshot, "manualEnabled");
    let controls = switch(t, s.tr("投屏隐私"), manual, move |s| {
        s.call("privacy", "set_privacy_enabled", json!({"enabled":!manual}))
    });
    let mut modes = card(t);
    for (key, label, description) in [
        (
            "autoEnableOnMirror",
            "检测到镜像时自动开启",
            "镜像显示器时自动保护选中的应用。",
        ),
        (
            "autoEnableOnUntrustedPresence",
            "有陌生人在场时自动开启",
            "使用在场检测保护选中的应用。",
        ),
        (
            "allowRemoteActions",
            "允许远程切换",
            "允许已授权设备切换投屏隐私。",
        ),
    ] {
        let value = flag(settings, key);
        modes = modes
            .child(toggle_row(
                t,
                s.tr(label),
                s.tr(description),
                value,
                move |s| {
                    let mut settings = s.desktop["privacy"]["settings"].clone();
                    settings[key] = json!(!value);
                    s.update_privacy(settings);
                },
            ))
            .child(line(t));
    }
    let mut apps = card(t).child(item_row(
        t,
        s.tr("保护这些应用"),
        "",
        button_icon(t, s.tr("添加应用"), Button::Primary, "Plus", |s| {
            s.modal = "privacy-apps";
            s.field("privacy-app-search", "");
            s.call(
                "installed-apps",
                "list_installed_apps",
                json!({"refresh":false}),
            );
        }),
    ));
    for (index, app) in list(&settings["protectedApps"]).iter().enumerate() {
        let enabled = flag(app, "enabled");
        apps = apps.child(line(t)).child(item_row(
            t,
            str_at(app, "name"),
            str_at(app, "path"),
            row()
                .gap(8.0)
                .center_y()
                .child(switch(t, s.tr("启用"), enabled, move |s| {
                    let mut settings = s.desktop["privacy"]["settings"].clone();
                    if let Some(app) = settings["protectedApps"].get_mut(index) {
                        app["enabled"] = json!(!enabled);
                        s.update_privacy(settings);
                    }
                }))
                .child(icon_button(t, s.tr("移除"), "Trash", move |s| {
                    s.ask(s.tr("移除受保护应用？"), "", move |s| {
                        let mut settings = s.desktop["privacy"]["settings"].clone();
                        if let Some(apps) = settings["protectedApps"].as_array_mut()
                            && index < apps.len()
                        {
                            apps.remove(index);
                            s.update_privacy(settings);
                        }
                    })
                })),
        ));
    }
    let mask = row()
        .gap(8.0)
        .children(
            [("frosted", "磨砂"), ("solid", "纯色")]
                .into_iter()
                .map(|(key, label)| {
                    segment(t, s.tr(label), settings["maskStyle"] == key, move |s| {
                        let mut settings = s.desktop["privacy"]["settings"].clone();
                        settings["maskStyle"] = json!(key);
                        s.update_privacy(settings);
                    })
                }),
        );
    let body = col()
        .gap(17.0)
        .child(
            card(t).padding(16.0).fill(t.accent_soft).child(
                row()
                    .gap(13.0)
                    .center_y()
                    .child(icon("Shield", 29.0, t.accent, active))
                    .child(strong(
                        t,
                        s.tr(if active {
                            "投屏隐私已开启"
                        } else {
                            "投屏隐私已关闭"
                        }),
                    )),
            ),
        )
        .child(section(t, s.tr("开启方式"), modes))
        .child(apps)
        .child(section(
            t,
            s.tr("遮罩样式"),
            card(t).padding(12.0).child(mask),
        ));
    page(
        t,
        s.tr("投屏隐私"),
        s.tr("共享屏幕时保护敏感应用。"),
        controls,
        body,
    )
}

pub(super) fn dialog(s: &State, t: Theme) -> El {
    let (title, body) = match s.modal {
        "connect" => {
            let mut content = col().gap(10.0).child(item_row(
                t,
                s.tr("附近设备"),
                "",
                button_icon(
                    t,
                    s.tr("刷新"),
                    Button::Secondary,
                    "ArrowClockwise",
                    |s| s.retrieve("discover_desktop_devices"),
                ),
            ));
            for peer in list(s.datum("discover_desktop_devices")) {
                let id = str_at(peer, "deviceId").to_owned();
                content = content.child(card(t).child(item_row(
                    t,
                    str_at(peer, "deviceName"),
                    str_at(peer, "host"),
                    button(t, s.tr("连接"), Button::Primary, move |s| {
                        s.call(
                            "refresh-desktop",
                            "connect_desktop_device",
                            json!({"deviceId":id}),
                        )
                    }),
                )));
            }
            content = content.child(heading(t, s.tr("手动连接"), 17.0)).child(
                row()
                    .gap(7.0)
                    .child(field(s, t, "manual-host", s.tr("IP 地址或主机名"), false).grow(1.0))
                    .child(field(s, t, "manual-port", s.tr("端口"), false).w(90.0))
                    .child(button(t, s.tr("连接"), Button::Primary, State::connect_at)),
            );
            (s.tr("添加设备"), content)
        }
        "privacy-apps" => {
            let query = s.field_text("privacy-app-search").to_lowercase();
            let mut content = col()
                .gap(7.0)
                .child(search(s, t, "privacy-app-search", "搜索应用"))
                .child(button_icon(
                    t,
                    s.tr("刷新"),
                    Button::Secondary,
                    "ArrowClockwise",
                    |s| {
                        s.call(
                            "installed-apps",
                            "list_installed_apps",
                            json!({"refresh":true}),
                        )
                    },
                ));
            for app in list(s.datum("installed-apps"))
                .iter()
                .filter(|app| str_at(app, "name").to_lowercase().contains(&query))
            {
                let protected = json!({"name":app["name"],"identifier":app["identifier"],"path":app["path"],"enabled":true});
                let added = list(&s.desktop["privacy"]["settings"]["protectedApps"])
                    .iter()
                    .any(|previous| previous["path"] == app["path"]);
                content = content.child(
                    card(t).child(item_row(
                        t,
                        str_at(app, "name"),
                        "",
                        button(t, s.tr("添加"), Button::Secondary, move |s| {
                            let mut settings = s.desktop["privacy"]["settings"].clone();
                            if let Some(apps) = settings["protectedApps"].as_array_mut() {
                                apps.push(protected.clone());
                                s.update_privacy(settings);
                                s.modal = "";
                            }
                        })
                        .disabled(added),
                    )),
                );
            }
            (s.tr("添加受保护应用"), content)
        }
        "mcp-create" => {
            let manage = s.dialog_value["id"].is_string();
            let mut content = col().gap(8.0).child(if manage {
                strong(t, str_at(&s.dialog_value, "name"))
            } else {
                field(s, t, "mcp-name", s.tr("客户端名称"), false)
            });
            for (key, label) in MCP_PERMISSIONS {
                let current = flag(&s.dialog_value["permissions"], key);
                content = content.child(toggle_row(t, s.tr(label), "", current, move |s| {
                    s.dialog_value["permissions"][key] = json!(!current)
                }));
            }
            content=content.child(row().justify_end().child(button(t,s.tr("保存"),Button::Primary,move|s|{
                if manage{
                    s.call("mcp-client-updated","set_mcp_client_permissions",json!({"clientId":s.dialog_value["id"],"permissions":s.dialog_value["permissions"]}));
                }else{
                    let name=s.field_text("mcp-name").trim();
                    if !name.is_empty(){s.call("mcp-client-created","create_mcp_client",json!({"name":name,"permissions":s.dialog_value["permissions"]}));}
                }
            })));
            (
                s.tr(if manage {
                    "客户端权限"
                } else {
                    "添加客户端"
                }),
                content,
            )
        }
        "mcp-config" => {
            let value = s.datum("mcp-config");
            let mut body = col().gap(10.0);
            for (key, label) in [
                ("codex", "Codex"),
                ("claudeDesktop", "Claude Desktop"),
                ("httpJson", "JSON"),
                ("codexHttp", "Codex HTTP"),
                ("installPrompt", "安装提示"),
            ] {
                if let Some(config) = value[key].as_str() {
                    let config = config.to_owned();
                    body = body.child(section(
                        t,
                        s.tr(label),
                        card(t)
                            .padding(9.0)
                            .gap(8.0)
                            .child(copy(t, &config).selectable(true))
                            .child(button_tx(
                                t,
                                s.tr("复制"),
                                Button::Secondary,
                                move |_, tx| tx.copy(config.clone()),
                            )),
                    ));
                }
            }
            (s.tr("客户端配置"), body)
        }
        "file-qr" => {
            let url = s.dialog_value.as_str().unwrap_or("").to_owned();
            let open = url.clone();
            let body = s
                .datum("file-qr")
                .as_str()
                .and_then(|url| data_image(url, [260.0, 260.0]))
                .unwrap_or_else(el);
            (
                s.tr("分享链接"),
                col()
                    .items_center()
                    .gap(11.0)
                    .child(body)
                    .child(copy(t, &url).selectable(true))
                    .child(
                        row()
                            .gap(7.0)
                            .child(button(t, s.tr("打开"), Button::Secondary, move |s| {
                                s.call("quiet", "open_web_gateway_url", json!({"url":open}))
                            }))
                            .child(button_tx(
                                t,
                                s.tr("复制链接"),
                                Button::Primary,
                                move |s, tx| {
                                    tx.copy(url.clone());
                                    s.feedback(s.tr("已复制"), false);
                                },
                            )),
                    ),
            )
        }
        _ => {
            let share = &s.dialog_value;
            let web = &share["web"];
            let options = [
                ("disabled", "不开放"),
                ("public", "公开"),
                ("password", "密码保护"),
            ];
            let mut body = col()
                .gap(9.0)
                .child(
                    row()
                        .gap(7.0)
                        .children(options.into_iter().map(|(key, label)| {
                            segment(t, s.tr(label), web["mode"] == key, move |s| {
                                s.dialog_value["web"]["mode"] = json!(key)
                            })
                        })),
                );
            if web["mode"] == "password" {
                body = body
                    .child(field(s, t, "web-password", s.tr("设置密码"), false))
                    .child(field(s, t, "web-password-confirm", s.tr("确认密码"), false));
            }
            for (key, label) in [
                ("listed", "显示在站点首页"),
                ("allowPreview", "允许预览"),
                ("allowDownload", "允许下载"),
            ] {
                let current = flag(web, key);
                body = body.child(toggle_row(t, s.tr(label), "", current, move |s| {
                    s.dialog_value["web"][key] = json!(!current)
                }));
            }
            body = body.child(row().justify_end().child(button(
                t,
                s.tr("保存"),
                Button::Primary,
                State::save_web_policy,
            )));
            (s.tr("网页访问"), body)
        }
    };
    modal(t, title, body, |s| {
        s.modal = "";
        s.fields.remove("web-password");
        s.fields.remove("web-password-confirm");
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::protocol::Request;

    #[test]
    fn web_password_change_requires_confirmation_and_passes_exact_share() {
        let (send, receive) = std::sync::mpsc::channel();
        let host = Host {
            label: "main".to_owned(),
            requests: Some(send),
            ..Default::default()
        };
        let mut state = State {
            host,
            ..Default::default()
        };
        state.dialog_value = json!({"id":"art","web":{"mode":"password","hasPassword":false,"listed":false,"allowPreview":true,"allowDownload":false}});
        state.reset_web_password();
        state.field("web-password", "a-test-password");
        state.save_web_policy();
        assert!(receive.try_recv().is_err());
        state.field("web-password-confirm", "a-test-password");
        state.save_web_policy();
        match receive.try_recv().unwrap() {
            Request::Call { command, args, .. } => {
                assert_eq!(command, "set_remote_file_share_web_policy");
                assert_eq!(args["shareId"], "art");
                assert_eq!(args["policy"]["listed"], false);
                assert_eq!(args["newPassword"], "a-test-password");
            }
            _ => panic!("expected a web policy update"),
        }
    }
}
