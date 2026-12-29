use super::*;
use crate::motion::MotionExt;
mod agents;
use agents::agent;
pub(super) mod capture;
mod privacy;
pub(super) mod sharing;
pub(super) mod sounds;
use capture::{clipboard, screenshot};
use privacy::app_matches;
pub(super) use privacy::privacy;
use sharing::file_settings;
use sounds::notifications;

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
    #[cfg(all(test, feature = "headless"))]
    pub(crate) fn capture_settings_tab(&mut self, tab: &str) {
        self.settings_tab = TABS
            .iter()
            .find(|(key, _)| *key == tab)
            .expect("known tab")
            .0;
        self.navigate(Page::Settings);
    }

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
        let input_active = self.input_active();
        let clipboard_active = self.clipboard_active();
        self.store("settings", next);
        if self.open
            && ((self.page == Page::Input && self.input_active() && !input_active)
                || (self.page == Page::Settings
                    && self.settings_tab == "clipboard"
                    && self.clipboard_active()
                    && !clipboard_active))
        {
            self.refresh();
        }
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
                if !self.clipboard_active() {
                    return;
                }
                self.call(
                    "capture:sensitive",
                    "get_clipboard_sensitive_settings",
                    Value::Null,
                );
                self.call(
                    "capture:retention-load",
                    "get_clipboard_retention_days",
                    Value::Null,
                );
            }
            "notifications" => {
                self.retrieve("get_sound_mute_until");
                self.call("sound-automations", "list_automations", Value::Null);
            }
            "agent" => {
                self.call("mcp-default", "native_agent_preset", Value::Null);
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

    fn reset_web_password(&mut self) {
        for key in ["web-password", "web-password-confirm"] {
            let mut value = TextEdit::new("");
            value.set_secure(true);
            self.fields.insert(key.to_owned(), value);
        }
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

fn setting_icon(key: &str) -> &'static str {
    match key {
        "theme" => "Palette",
        "language" => "Translate",
        "launchAtStartup" => "Rocket",
        "launchSilently" => "Megaphone",
        "autoUpdateEnabled" => "ArrowsClockwise",
        "updateChannel" => "Clock",
        "clipboardEnabled" => "ClipboardText",
        "clipboardLockWhenOwnerUnconfirmed" => "LockKey",
        "clipboardAutoFocusSearch" => "TextAa",
        "clipboardSyncEnabled" => "LinkSimpleHorizontal",
        "clipboardReceiveFiles" => "FileText",
        "clipboardSortBy" => "ClockCounterClockwise",
        "clipboardShortcut" | "screenshotShortcut" => "Keyboard",
        "screenshotIncludeCursor" => "Mouse",
        "screenshotFormat" => "FileImage",
        "screenshotFileNameTemplate" => "PencilSimple",
        "enhancedScreenshotEnabled" => "Camera",
        "nearbyDiscoverable" => "WifiHigh",
        _ => "SlidersHorizontal",
    }
}

fn setting_row(
    t: Theme,
    symbol: &str,
    title: impl Into<String>,
    description: impl Into<String>,
    control: El,
) -> El {
    let detail = description.into();
    let mut labels = col()
        .min_w(0.)
        .grow(1.)
        .gap(4.)
        .child(strong(t, title).wrap());
    if !detail.is_empty() {
        labels = labels.child(copy(t, detail));
    }
    row()
        .w_full()
        .center_y()
        .min_h(67.)
        .px(18.)
        .py(10.)
        .gap(15.)
        .child(icon(symbol, 21., t.secondary, false))
        .child(labels)
        .child(control.shrink_by(0.))
}

fn settings_title(s: &State, t: Theme, title: &str, info: &str, control: El) -> El {
    row()
        .gap(14.)
        .center_y()
        .w_full()
        .child(
            col()
                .gap(5.)
                .min_w(0.)
                .grow(1.)
                .child(heading(t, s.tr(title), 22.))
                .child(copy(t, s.tr(info))),
        )
        .child(control)
}

fn boolean(s: &State, t: Theme, key: &'static str, title: &str, description: &str) -> El {
    let current = flag(s.datum("settings"), key);
    setting_row(
        t,
        setting_icon(key),
        s.tr(title),
        s.tr(description),
        switch(t, s.tr(title), current, move |s| {
            s.patch(json!({key:!current}))
        }),
    )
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
    let open = s.datum("preference-choice") == key;
    let caption = options
        .iter()
        .find(|(value, _)| *value == current)
        .map(|(_, label)| *label)
        .unwrap_or(current);
    let toggle = row()
        .key(format!("preference-{key}"))
        .w(if t.narrow { 157. } else { 190. })
        .h(36.)
        .center_y()
        .px(12.)
        .gap(7.)
        .role("button")
        .expanded(open)
        .label(s.tr(title))
        .radius(9.)
        .fill(t.raised)
        .hover(t.hover)
        .jelly()
        .border(1., if open { t.accent } else { t.strong_border })
        .on_press(move |s: &mut State| {
            s.store(
                "preference-choice",
                if open { Value::Null } else { json!(key) },
            )
        })
        .child(
            label_text(s.tr(caption), 14., 450., t.text)
                .max_lines(1)
                .grow(1.)
                .min_w(0.),
        )
        .child(
            icon("CaretDown", 15., t.muted, false)
                .rotate(if open { std::f32::consts::PI } else { 0. })
                .rotate_motion(rune::Curve::tween(0.16, rune::Easing::EASE_OUT)),
        );
    let item = col().w_full().child(setting_row(
        t,
        setting_icon(key),
        s.tr(title),
        s.tr(description),
        toggle,
    ));
    if !open {
        return item;
    }
    let choices = card(t)
        .key(format!("preference-options-{key}"))
        .sheet_in()
        .w(190.)
        .padding(5.)
        .box_shadow(panel_shadow(t))
        .children(options.iter().map(|&(value, label)| {
            row()
                .w_full()
                .h(33.)
                .px(8.)
                .radius(6.)
                .center_y()
                .role("button")
                .label(s.tr(label))
                .fill(if current == value {
                    t.accent_soft
                } else {
                    t.raised
                })
                .hover(t.hover)
                .on_press(move |s: &mut State| {
                    s.data.remove("preference-choice");
                    s.patch(json!({key:value}));
                })
                .child(label_text(s.tr(label), 14., 450., t.text).grow(1.))
                .child(if current == value {
                    icon("Check", 16., t.accent, false)
                } else {
                    el()
                })
        }));
    item.child(row().justify_end().pr(18.).pb(8.).child(choices))
}

fn text_setting(
    s: &State,
    t: Theme,
    title: &str,
    description: &str,
    field_key: &'static str,
    setting_key: &'static str,
) -> El {
    if matches!(setting_key, "clipboardShortcut" | "screenshotShortcut") {
        let capturing = s.datum("shortcut-capture") == field_key;
        let caption = if capturing {
            s.tr("请按下快捷键")
        } else {
            str_at(s.datum("settings"), setting_key).replace(
                "CmdOrCtrl",
                if cfg!(target_os = "macos") {
                    "⌘"
                } else {
                    "Ctrl"
                },
            )
        };
        return setting_row(
            t,
            setting_icon(setting_key),
            s.tr(title),
            s.tr(description),
            button(t, caption, Button::Secondary, move |s| {
                s.store(
                    "shortcut-capture",
                    if capturing {
                        Value::Null
                    } else {
                        json!(field_key)
                    },
                );
            })
            .min_w(190.)
            .h(36.)
            .border(1., if capturing { t.accent } else { t.strong_border })
            .disabled(!flag(
                s.datum("settings"),
                if setting_key == "clipboardShortcut" {
                    "clipboardEnabled"
                } else {
                    "enhancedScreenshotEnabled"
                },
            )),
        );
    }
    let save = move |s: &mut State| {
        let value = s.field_text(field_key).trim();
        if !value.is_empty() {
            s.patch(json!({setting_key:value}));
        }
    };
    setting_row(
        t,
        setting_icon(setting_key),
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
        "clipboard" if !s.clipboard_active() => focused::owner(s, t, Product::Clipboard),
        "clipboard" => clipboard(s, t),
        "screenshot" => screenshot(s, t),
        "notifications" => notifications(s, t),
        "agent" => agent(s, t),
        _ => connection(s, t),
    };
    if s.host.product != Product::Suite {
        return scroller(
            col()
                .w_full()
                .px(t.page_padding)
                .pt(24.)
                .pb(30.)
                .child(content),
        )
        .key(format!("focused-settings-{active}"))
        .fold_in();
    }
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
                        .gap(if t.narrow { 19.0 } else { 34.0 })
                        .pl(13.0)
                        .children(TABS.into_iter().map(|(key, label)| {
                            let label = s.tr(label);
                            let current = active == key;
                            let marker = el().w_full().h(2.0);
                            col()
                                .key(format!("settings-tab-{key}"))
                                .min_h(43.0)
                                .gap(20.0)
                                .px(1.0)
                                .justify_end()
                                .role("tab")
                                .checked(current)
                                .label(label.clone())
                                .on_press(move |s: &mut State| {
                                    s.data.remove("shortcut-capture");
                                    s.data.remove("preference-choice");
                                    s.settings_tab = key;
                                    s.refresh_settings();
                                })
                                .child(label_text(
                                    label,
                                    14.0,
                                    if current { 650.0 } else { 400.0 },
                                    if current { t.accent_text } else { t.muted },
                                ))
                                .child(if current {
                                    marker
                                        .key(format!("settings-underline-{key}"))
                                        .fill(t.accent)
                                        .radius(1.0)
                                        .matched("settings-underline")
                                        .matched_in_place()
                                        .matched_motion(rune::Spring::new(0.26, 0.12))
                                } else {
                                    marker
                                })
                        })),
                )
                .child(line(t)),
        )
        .child(
            scroller(
                col()
                    .px(t.page_padding)
                    .pt(if matches!(active, "agent" | "notifications") {
                        50.0
                    } else {
                        26.0
                    })
                    .pb(30.0)
                    .w_full()
                    .child(content),
            )
            .key(format!("settings-content-{active}"))
            .fold_in()
            .grow(1.0),
        )
}

fn general(s: &State, t: Theme) -> El {
    let update = s.datum("update");
    let store = update["source"] == "microsoftStore";
    let version = update["currentVersion"].as_str().unwrap_or(&s.host.version);
    let progress = s.datum("update-progress");
    let downloading = str_at(progress, "phase") == "downloading";
    let installing = downloading || matches!(str_at(progress, "phase"), "downloaded" | "installed");
    let checking = s.datum("checking-update") == true;
    let suite = s.host.product == Product::Suite;
    let offered = str_at(&update["update"], "version");
    let controls = row()
        .gap(7.0)
        .child(button(t, s.tr(if checking { "正在检查…" } else { "检查更新" }), Button::Secondary, |s| {
            s.store("checking-update", json!(true));
            s.call("manual-update", "check_for_app_update", Value::Null)
        }).key("check-app-update").disabled(checking || installing))
        .child(if store {
            button(t, s.tr("打开 Microsoft Store"), Button::Secondary, |s| {
                s.retrieve("open_microsoft_store")
            })
        } else if !offered.is_empty() {
            let version = offered.to_owned();
            let caption = s.tr(if installing { "正在安装…" } else { "安装并重启" });
            button(t, caption, Button::Primary, move |s| {
                s.ask(format!("{} {version}", s.host.product.name()),
                    s.tr("更新包会先经过签名验证。安装期间 ArcRelay 将退出并重新启动，请先保存正在编辑的工作。")
                        .replace("ArcRelay", s.host.product.name()),
                    |s| {
                        s.store("update-progress", json!({"phase":"downloading"}));
                        s.retrieve("install_app_update")
                    })
            }).key("install-app-update").disabled(checking || installing)
        } else {
            el()
        });
    let mut updates = card(t)
        .child(boolean(
            s,
            t,
            "autoUpdateEnabled",
            "自动检查更新",
            if suite {
                "启动后及每 6 小时检查一次所选更新通道。"
            } else {
                s.bilingual(
                    "启动后及每 6 小时检查一次稳定版更新。",
                    "Check for stable releases at startup and every six hours.",
                )
            },
        ))
        .child(line(t));
    if suite {
        updates = updates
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
            .child(line(t));
    }
    let detail = if downloading {
        let downloaded = num(progress, "downloadedBytes");
        let total = num(progress, "totalBytes");
        if total > 0 {
            format!(
                "{} {:.0}%",
                s.tr("正在下载更新…"),
                (downloaded as f64 / total as f64 * 100.).min(100.)
            )
        } else {
            s.tr("正在下载更新…")
        }
    } else if offered.is_empty() {
        format!("{} {version}", s.tr("版本"))
    } else {
        format!("{version} → {offered}")
    };
    updates = updates.child(item_row(t, s.tr("应用更新"), detail, controls));
    let notes = str_at(&update["update"], "notes");
    if !notes.is_empty() {
        updates = updates.child(col().px(15.).pb(12.).child(copy(t, notes)));
    }
    let mut body = col()
        .gap(18.0)
        .child(settings_title(s, t, "通用", "个性化外观、启动与更新", el()))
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
                    if suite {
                        "自动保持设备连接和附近传输可用。"
                    } else {
                        s.bilingual(
                            "登录电脑后自动运行。",
                            "Run automatically when you sign in.",
                        )
                    },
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
        .child(section(t, s.tr("更新"), updates));
    if suite && cfg!(target_os = "macos") {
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
        s.host.product.name(),
        format!("{} {version}", s.tr("版本")),
        button(t, s.tr("退出应用"), Button::Danger, |s| {
            s.ask(
                s.tr("退出 ArcRelay？")
                    .replace("ArcRelay", s.host.product.name()),
                s.tr("退出后，本机会停止设备连接和同步。"),
                |s| s.call("quiet", "quit_app", Value::Null),
            )
        }),
    ))
}

fn connection(s: &State, t: Theme) -> El {
    if s.host.product == Product::Clipboard {
        if !s.clipboard_active() {
            return focused::owner(s, t, Product::Clipboard);
        }
        if s.restart_pending() {
            return focused::restart_prompt(s, t);
        }
        if !flag(s.datum("settings"), "clipboardNetworkEnabled") {
            return col()
                .gap(16.)
                .items_center()
                .child(empty(
                    t,
                    "WifiHigh",
                    s.tr("设备与连接"),
                    s.bilingual(
                        "开启跨设备同步后，即可配对同一局域网内的其他设备。",
                        "Enable clipboard sync to pair devices on this network.",
                    ),
                ))
                .child(button(
                    t,
                    s.tr("在设备间同步剪贴板"),
                    Button::Primary,
                    |s| s.change_clipboard_sync(true),
                ));
        }
    }
    if s.host.product == Product::Input && !s.input_active() {
        return focused::owner(s, t, Product::Input);
    }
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
            .key("pairing-request")
            .fill(t.accent_soft)
            .padding(14.0)
            .gap(9.0)
            .child(crate::motion::rim(
                1.0,
                14.0,
                t.accent.alpha(0.26),
                t.accent,
                t.accent_soft,
            ))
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
                .key(format!("device-{key}"))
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
                .tint_motion()
                .hover(if selected { t.accent_soft } else { t.hover })
                .label(name.clone())
                .role("button")
                .on_press(move |s: &mut State| s.selected_device.clone_from(&key))
                .child(selection_rail(t, selected, "device-marker"))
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
    let device_icon = icon(
        if local_device {
            "DesktopTower"
        } else {
            "DeviceMobile"
        },
        29.0,
        t.accent,
        false,
    );
    let mut detail = col()
        .key(format!("device-detail-{selected_id}"))
        .fold_in()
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
                        .child(if available && !local_device {
                            crate::motion::sparkle(device_icon, 29.0, t.success)
                        } else {
                            device_icon
                        }),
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
        .child(line(t));
    if s.host.product != Product::Clipboard {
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
    }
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
                .child(copy(
                    t,
                    if s.host.product == Product::Clipboard {
                        s.bilingual(
                            "配对后可在这里管理剪贴板同步设备。",
                            "Manage your paired clipboard devices here.",
                        )
                        .to_owned()
                    } else {
                        s.tr("添加设备后，可在这里管理连接与控制状态。")
                    },
                ))
                .child(
                    button_icon(t, s.tr("添加设备"), Button::Primary, "Plus", open_add)
                        .disabled(!online),
                ),
        );
    }
    let logs = s.datum("get_log_status");
    let detailed = logs["detailedUntilMs"].as_u64().is_some();
    let mut log_actions = row().gap(7.0).child(button(
        t,
        s.tr("打开日志目录"),
        Button::Secondary,
        |s| s.retrieve("open_log_directory"),
    ));
    if s.input_active() {
        log_actions =
            log_actions.child(button(t, s.tr("导出诊断包"), Button::Secondary, |s| {
                s.retrieve("export_diagnostic_bundle")
            }));
    }
    let info = format!(
        "{}\n{}: {port}\n{}: TLS 1.3\n{}: {}",
        s.host.product.name(),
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
                log_actions,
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

const MCP_PERMISSIONS: [(&str, &str); 6] = [
    ("notifications", "发送通知"),
    ("read", "读取自动化"),
    ("manage", "编辑自动化"),
    ("enable", "启用自动化"),
    ("execute", "执行自动化"),
    ("scripts", "执行脚本"),
];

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
                    .any(|previous| app_matches(previous, app));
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
            content = content.child(agents::presets(s, t, false));
            for (key, label) in MCP_PERMISSIONS {
                let current = flag(&s.dialog_value["permissions"], key);
                content = content.child(toggle_row(t, s.tr(label), "", current, move |s| {
                    agents::set_scope(&mut s.dialog_value["permissions"], key, !current)
                }));
            }
            if manage {
                content = content.child(agents::manage_controls(s, t));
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
        _ => return el(),
    };
    modal(t, title, body, |s| {
        s.modal = "";
        s.data.remove("mcp-config");
        s.fields.remove("web-password");
        s.fields.remove("web-password-confirm");
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::protocol::Request;

    #[test]
    fn tab_changes_retarget_the_underline_and_leave_only_the_current_content() {
        for reduced in [false, true] {
            let mut state = State {
                page: Page::Settings,
                settings_tab: "general",
                ..Default::default()
            };
            state.store("settings", json!({"language":"zhCn","theme":"light"}));
            let mut rt = rune::Runtime::new(
                state,
                crate::main_window::view,
                (1180., 760.),
                rune::Env::new(false, 1.),
            );
            rt.set_system_reduced_motion(reduced);
            rt.frame(0.);
            rt.settle_all();
            rt.frame(1. / 60.);
            for tab in ["screenshot", "connection", "general"] {
                // Runtime::click settles motion first. Dispatch real pointer events
                // so the next click arrives while the previous tab is still moving.
                let (x, y) = rt.find(&format!("settings-tab-{tab}")).unwrap();
                rt.pointer_move(x, y);
                rt.pointer_down(x, y);
                rt.pointer_up(x, y);
                rt.frame(1. / 60.);
                assert_eq!(rt.state.settings_tab, tab);
                let key = format!("settings-underline-{tab}");
                let marker = rt
                    .elements()
                    .into_iter()
                    .find(|e| e.key.as_deref() == Some(&key) && !e.exiting)
                    .unwrap();
                assert_eq!(marker.flying, !reduced);
            }
            for _ in 0..90 {
                if !rt.frame(1. / 60.) {
                    break;
                }
            }
            assert!(!rt.animating());
            assert!(rt.find("preference-theme").is_some());
            assert!(rt.find("settings-content-screenshot").is_none());
            assert!(rt.find("settings-content-connection").is_none());
        }
    }

    #[test]
    fn privacy_identity_handles_missing_paths_and_distinct_apps_with_the_same_name() {
        let a = json!({"identifier":"org.first", "path":null,"name":"Notes"});
        let b = json!({"identifier":"org.second","path":null,"name":"Notes"});
        assert!(!privacy::app_matches(&a, &b));
        assert!(privacy::app_matches(
            &a,
            &json!({"identifier":"org.first","name":"笔记"})
        ));
        assert!(!privacy::app_matches(
            &json!({"path":null}),
            &json!({"path":null})
        ));
        assert!(privacy::app_matches(
            &json!({"path":"/notes"}),
            &json!({"path":"/notes"})
        ));
    }

    #[test]
    fn capture_shortcuts_send_only_the_requested_patch_and_escape_cancels() {
        let (send, receive) = std::sync::mpsc::channel();
        let mut state = State {
            host: Host {
                label: "main".to_owned(),
                requests: Some(send),
                ..Default::default()
            },
            ..Default::default()
        };
        for (target, property) in [
            ("clipboard-shortcut", "clipboardShortcut"),
            ("screenshot-shortcut", "screenshotShortcut"),
        ] {
            state.store("shortcut-capture", json!(target));
            assert!(state.shortcut_key(&KeyEvent {
                key: Key::Escape,
                mods: Default::default()
            }));
            assert!(receive.try_recv().is_err());
            state.store("shortcut-capture", json!(target));
            let mut event = KeyEvent {
                key: Key::Command('k'),
                mods: Default::default(),
            };
            event.mods.cmd = true;
            event.mods.shift = true;
            assert!(state.shortcut_key(&event));
            assert!(!state.shortcut_key(&event));
            let Request::Call { command, args, .. } = receive.try_recv().unwrap() else {
                panic!("missing settings change")
            };
            assert_eq!(command, "update_app_settings");
            assert_eq!(args, json!({"patch":{(property):"CmdOrCtrl+Shift+K"}}));
        }
    }
}
