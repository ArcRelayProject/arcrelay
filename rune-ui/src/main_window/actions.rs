use super::*;
use crate::motion::{self, MotionExt};

const TYPES: [(&str, &str); 12] = [
    ("LaunchApp", "启动应用"),
    ("OpenPath", "打开文件或文件夹"),
    ("OpenUrl", "打开网址"),
    ("ShellCommand", "Shell 命令"),
    ("Hotkey", "模拟快捷键"),
    ("AppleScript", "AppleScript"),
    ("System", "系统操作"),
    ("Media", "媒体控制"),
    ("SetSystemVolume", "设置系统音量"),
    ("SetSystemMuted", "设置系统静音"),
    ("SetMicrophone", "设置麦克风"),
    ("ToggleShellCommand", "切换 Shell 命令"),
];

const TYPE_FIELDS: [(&str, &str); 14] = [
    ("app_name", "应用名称"),
    ("app_path", "应用路径"),
    ("path", "路径"),
    ("url", "网址"),
    ("command", "命令"),
    ("working_dir", "工作目录"),
    ("modifiers", "修饰键"),
    ("key", "按键"),
    ("script", "脚本"),
    ("start_command", "启动命令"),
    ("stop_command", "停止命令"),
    ("volume", "音量"),
    ("operation", "操作"),
    ("value", "值"),
];

const ACTION_ICONS: [(&str, &str, &str); 18] = [
    ("zap", "闪电", include_str!("../../../assets/icons/zap.svg")),
    (
        "folder",
        "文件夹",
        include_str!("../../../assets/icons/folder.svg"),
    ),
    (
        "globe",
        "网页",
        include_str!("../../../assets/icons/globe.svg"),
    ),
    (
        "terminal",
        "终端",
        include_str!("../../../assets/icons/terminal.svg"),
    ),
    (
        "keyboard",
        "键盘",
        include_str!("../../../assets/icons/keyboard.svg"),
    ),
    (
        "scroll",
        "脚本",
        include_str!("../../../assets/icons/scroll.svg"),
    ),
    (
        "settings",
        "系统",
        include_str!("../../../assets/icons/settings.svg"),
    ),
    (
        "play",
        "播放",
        include_str!("../../../assets/icons/play.svg"),
    ),
    (
        "radio",
        "音频",
        include_str!("../../../assets/icons/radio.svg"),
    ),
    (
        "link",
        "组合",
        include_str!("../../../assets/icons/link.svg"),
    ),
    (
        "toggle",
        "开关",
        include_str!("../../../assets/icons/toggle-left.svg"),
    ),
    (
        "crosshair",
        "捕获",
        include_str!("../../../assets/icons/crosshair.svg"),
    ),
    (
        "smartphone",
        "移动设备",
        include_str!("../../../assets/icons/smartphone.svg"),
    ),
    (
        "masks",
        "模式",
        include_str!("../../../assets/icons/masks.svg"),
    ),
    (
        "edit",
        "编辑",
        include_str!("../../../assets/icons/edit.svg"),
    ),
    (
        "circle",
        "圆点",
        include_str!("../../../assets/icons/circle.svg"),
    ),
    (
        "grip",
        "控制",
        include_str!("../../../assets/icons/grip.svg"),
    ),
    ("close", "停止", include_str!("../../../assets/icons/x.svg")),
];

fn action_display(s: &State, action: &Value) -> String {
    if action["source_preset_id"].is_string() {
        s.tr(str_at(action, "name"))
    } else {
        str_at(action, "name").to_owned()
    }
}

fn representative(action: &Value) -> &'static str {
    match str_at(&action["action_type"], "type") {
        "LaunchApp" => "SquaresFour",
        "OpenPath" => "FolderOpen",
        "OpenUrl" => "GlobeHemisphereWest",
        "Hotkey" => "Keyboard",
        "ShellCommand" | "ToggleShellCommand" | "AppleScript" => "Code",
        "System" => "Power",
        "Media" => "Play",
        _ => "Lightning",
    }
}

fn description(s: &State, action: &Value) -> String {
    let kind = &action["action_type"];
    let label = match str_at(kind, "type") {
        "LaunchApp" => {
            return s
                .tr("快速打开 {name}，无需离开当前工作流。")
                .replace("{name}", str_at(kind, "app_name"));
        }
        "OpenPath" => "使用系统文件管理器打开预设文件或目录。",
        "OpenUrl" => "在系统默认浏览器中打开预设地址。",
        "ShellCommand" => "在指定目录运行本地命令，并保留最近的输出记录。",
        "Hotkey" => "向当前系统发送预设快捷键组合。",
        "AppleScript" => "通过 AppleScript 自动操作本机应用。",
        "System" => "调用当前操作系统的原生系统能力。",
        "Media" => "控制当前系统媒体会话，不依赖特定播放器。",
        "SetSystemVolume" | "SetSystemMuted" => "调整系统默认输出设备的音量状态。",
        "SetMicrophone" => "调整系统默认麦克风的启用状态。",
        "ToggleShellCommand" => "第一次运行启动进程，再次运行时安全停止。",
        _ => str_at(action, "actionTypeLabel"),
    };
    s.tr(label)
}

fn content_label(s: &State, action: &Value) -> (&'static str, String, bool) {
    let kind = &action["action_type"];
    match str_at(kind, "type") {
        "LaunchApp" => (
            "动作内容",
            kind["app_path"]
                .as_str()
                .unwrap_or_else(|| str_at(kind, "app_name"))
                .to_owned(),
            false,
        ),
        "OpenPath" => ("文件或目录", str_at(kind, "path").to_owned(), false),
        "OpenUrl" => ("动作内容", str_at(kind, "url").to_owned(), false),
        "ShellCommand" => ("脚本内容", str_at(kind, "command").to_owned(), true),
        "AppleScript" => ("脚本内容", str_at(kind, "script").to_owned(), true),
        "ToggleShellCommand" => ("命令内容", str_at(kind, "start_command").to_owned(), true),
        "Hotkey" => (
            "快捷键",
            list(&kind["modifiers"])
                .iter()
                .filter_map(Value::as_str)
                .chain(kind["key"].as_str())
                .collect::<Vec<_>>()
                .join(" + "),
            false,
        ),
        "SetSystemVolume" => ("动作内容", format!("{}%", num(kind, "volume")), false),
        "SetSystemMuted" => (
            "动作内容",
            s.tr(if flag(kind, "muted") {
                "静音"
            } else {
                "取消静音"
            }),
            false,
        ),
        "SetMicrophone" => (
            "动作内容",
            s.tr(if flag(kind, "active") {
                "开启"
            } else {
                "静音"
            }),
            false,
        ),
        _ => ("动作内容", s.tr(str_at(kind, "operation")), false),
    }
}

fn detail_line(t: Theme, label: String, value: El) -> El {
    row()
        .w_full()
        .min_h(41.0)
        .py(5.0)
        .center_y()
        .gap(7.0)
        .child(copy(t, label).grow(1.0).min_w(0.0))
        .child(value)
}

fn detail_title(t: Theme, symbol: &str, label: String) -> El {
    row()
        .w_full()
        .gap(8.0)
        .center_y()
        .h(36.0)
        .child(icon(symbol, 15.0, t.muted, false))
        .child(label_text(label, 13.0, 650.0, t.text))
}

fn glyph(t: Theme, action: &Value, size: f32) -> El {
    let hue = rune::hex(str_at(action, "color")).unwrap_or(t.accent);
    row()
        .size(size, size)
        .center_y()
        .justify_center()
        .radius(10.0)
        .border(1.0, hue.alpha(0.24))
        .fill(hue.alpha(0.11))
        .child(
            svg_icon(str_at(action, "icon_svg"), hue, size * 0.62)
                .or_else(|| {
                    ACTION_ICONS
                        .iter()
                        .find(|(id, _, _)| action["icon_id"] == *id)
                        .and_then(|(_, _, svg)| svg_icon(svg, hue, size * 0.62))
                })
                .unwrap_or_else(|| icon(representative(action), size * 0.55, hue, false)),
        )
}

impl State {
    pub(super) fn observe_action(&self) {
        if !self.open || self.selected_action.is_empty() {
            return;
        }
        let args = json!({"actionId":self.selected_action});
        self.call("quiet", "observe_action_output", args.clone());
        self.call("action-output", "get_action_output", args);
    }

    pub(super) fn edit_action(&mut self, action: Option<Value>) {
        let action = action.unwrap_or_else(|| {
            json!({
                "id":uuid::Uuid::new_v4().to_string(), "revision":0, "name":"",
                "icon_id":"zap", "icon_svg":ACTION_ICONS[0].2, "color":"#5b5ff0", "group":"",
                "sort_order": self.actions.len(), "source_preset_id":null,
                "confirm_before_run":false, "global_shortcut":null,
                "action_type":{"type":"LaunchApp"}
            })
        });
        for key in [
            "name",
            "group",
            "color",
            "icon_id",
            "icon_svg",
            "global_shortcut",
        ] {
            self.field(&format!("action-{key}"), str_at(&action, key));
        }
        for (key, _) in TYPE_FIELDS {
            let value = &action["action_type"][key];
            let field = if value.is_array() {
                list(value)
                    .iter()
                    .filter_map(Value::as_str)
                    .collect::<Vec<_>>()
                    .join(", ")
            } else if value.is_null() {
                String::new()
            } else {
                compact(value)
            };
            self.field(&format!("action-{key}"), field);
        }
        self.field("action-app-search", "");
        self.action_draft = action;
        self.modal = "action-editor";
        if self.datum("installed-apps").is_null() {
            self.call(
                "installed-apps",
                "list_installed_apps",
                json!({"refresh":false}),
            );
        }
    }

    fn save_action(&mut self) {
        if self.datum("action-pending").is_object() {
            return;
        }
        let mut action = self.action_draft.clone();
        let name = self.field_text("action-name").trim();
        if name.is_empty() {
            self.feedback(self.tr("请输入动作名称"), true);
            return;
        }
        for key in [
            "name",
            "group",
            "color",
            "icon_id",
            "icon_svg",
            "global_shortcut",
        ] {
            let value = self.field_text(&format!("action-{key}")).trim();
            action[key] = if key == "global_shortcut" && value.is_empty() {
                Value::Null
            } else {
                json!(value)
            };
        }
        let kind = str_at(&action["action_type"], "type");
        let get = |key| self.field_text(key).trim();
        let optional = |key| {
            let value = get(key);
            if value.is_empty() {
                Value::Null
            } else {
                json!(value)
            }
        };
        let previous = &action["action_type"];
        let payload = match kind {
            "LaunchApp" => {
                json!({"type":kind,"app_name":get("action-app_name"),"app_path":optional("action-app_path")})
            }
            "OpenPath" => json!({"type":kind,"path":get("action-path")}),
            "OpenUrl" => json!({"type":kind,"url":get("action-url")}),
            "ShellCommand" => {
                json!({"type":kind,"command":get("action-command"),"working_dir":optional("action-working_dir")})
            }
            "ToggleShellCommand" => {
                json!({"type":kind,"start_command":get("action-start_command"),"stop_command":optional("action-stop_command"),"working_dir":optional("action-working_dir")})
            }
            "Hotkey" => {
                json!({"type":kind,"modifiers":get("action-modifiers").split(',').map(str::trim).filter(|part|!part.is_empty()).collect::<Vec<_>>(),"key":get("action-key")})
            }
            "AppleScript" => json!({"type":kind,"script":get("action-script")}),
            "System" => {
                json!({"type":kind,"operation":previous["operation"].as_str().unwrap_or("lock_screen")})
            }
            "Media" => {
                json!({"type":kind,"operation":previous["operation"].as_str().unwrap_or("toggle_play_pause")})
            }
            "SetMicrophone" => json!({"type":kind,"active":flag(previous,"active")}),
            "SetSystemMuted" => json!({"type":kind,"muted":flag(previous,"muted")}),
            "SetSystemVolume" => {
                json!({"type":kind,"volume":get("action-volume").parse::<u8>().unwrap_or(0).min(100)})
            }
            _ => return,
        };
        action["action_type"] = payload;
        let shortcut = str_at(&action, "global_shortcut");
        self.store("action-pending", action.clone());
        if shortcut.is_empty() {
            self.call("refresh-actions", "save_action", json!({"action":action}));
        } else {
            self.call(
                "validate-action-shortcut",
                "validate_action_shortcut",
                json!({"actionId":action["id"],"shortcut":shortcut}),
            );
        }
    }

    pub(super) fn validated_action(&mut self) {
        if self.modal == "action-editor" && self.datum("action-pending").is_object() {
            self.call(
                "refresh-actions",
                "save_action",
                json!({"action":self.datum("action-pending")}),
            );
        } else {
            self.data.remove("action-pending");
        }
    }

    pub(super) fn shortcut_key(&mut self, event: &KeyEvent) -> bool {
        let capture = self
            .datum("shortcut-capture")
            .as_str()
            .unwrap_or("")
            .to_owned();
        if capture.is_empty() {
            return false;
        }
        if event.key == Key::Escape {
            self.data.remove("shortcut-capture");
            return true;
        }
        let mods = event.mods;
        let mut parts = Vec::new();
        if mods.cmd || mods.ctrl {
            parts.push("CmdOrCtrl".to_owned());
        }
        if mods.alt {
            parts.push("Alt".to_owned());
        }
        if mods.shift {
            parts.push("Shift".to_owned());
        }
        let key = match &event.key {
            Key::Command(value) => value.to_ascii_uppercase().to_string(),
            Key::Text(value) if value.len() == 1 => value.to_ascii_uppercase(),
            Key::Function(number) => format!("F{number}"),
            Key::Enter => "Enter".to_owned(),
            Key::Tab => "Tab".to_owned(),
            Key::Up => "Up".to_owned(),
            Key::Down => "Down".to_owned(),
            Key::Left => "Left".to_owned(),
            Key::Right => "Right".to_owned(),
            Key::Delete => "Delete".to_owned(),
            Key::Home => "Home".to_owned(),
            Key::End => "End".to_owned(),
            _ => return true,
        };
        if parts.is_empty() && !matches!(event.key, Key::Function(_)) {
            return true;
        }
        parts.push(if key == " " { "Space".to_owned() } else { key });
        let shortcut = parts.join("+");
        match capture.as_str() {
            "clipboard-shortcut" => self.patch(json!({"clipboardShortcut":shortcut})),
            "screenshot-shortcut" => self.patch(json!({"screenshotShortcut":shortcut})),
            _ => self.field(&capture, shortcut),
        }
        self.data.remove("shortcut-capture");
        true
    }

    fn run_action(&mut self, action: Value) {
        let action_id = id(&action);
        let run = move |s: &mut State| {
            s.call(
                "action-result",
                "execute_action",
                json!({"actionId":action_id}),
            );
        };
        if flag(&action, "requiresConfirmation") && !flag(&action, "isRunning") {
            self.ask(
                self.tr("运行需确认的动作？"),
                action_display(self, &action),
                run,
            );
        } else {
            run(self);
        }
    }
}

pub(super) fn view(s: &State, t: Theme) -> El {
    let query = s.field_text("action-search").to_lowercase();
    let matches: Vec<_> = s
        .actions
        .iter()
        .filter(|action| {
            [
                action_display(s, action),
                s.tr(str_at(action, "actionTypeLabel")),
                str_at(action, "group").to_owned(),
            ]
            .iter()
            .any(|label| label.to_lowercase().contains(&query))
        })
        .collect();
    let selected = matches
        .iter()
        .copied()
        .find(|action| action["id"] == s.selected_action);
    let headings = row()
        .h(48.0)
        .center_y()
        .px(16.0)
        .gap(14.0)
        .fill(t.table_header)
        .child(
            label_text(s.tr("动作名称"), 12.0, 560.0, t.muted)
                .grow(1.6)
                .min_w(128.0),
        )
        .child(if t.narrow {
            el()
        } else {
            label_text(s.tr("动作类型"), 12.0, 560.0, t.muted)
                .grow(0.85)
                .min_w(76.0)
        })
        .child(
            label_text(s.tr("所属分组"), 12.0, 560.0, t.muted)
                .grow(0.7)
                .min_w(60.0),
        )
        .child(if t.compact {
            el()
        } else {
            label_text(s.tr("全局快捷键"), 12.0, 560.0, t.muted)
                .grow(0.78)
                .min_w(82.0)
        })
        .child(label_text(s.tr("操作"), 12.0, 560.0, t.muted).w(36.0));
    let mut table = col().w_full();
    if matches.is_empty() {
        table = table.child(
            empty(
                t,
                "MagnifyingGlass",
                s.tr("没有找到动作"),
                s.tr("换一个关键词，或者新建一个动作。"),
            )
            .min_h(260.0),
        );
    }
    for action in &matches {
        let key = id(action);
        let for_run = (*action).clone();
        let label = s.tr(str_at(action, "actionTypeLabel"));
        let name = action_display(s, action);
        let group = s.tr(str_at(action, "group"));
        let selected = s.selected_action == key;
        let running = flag(action, "isRunning");
        let activate = key.clone();
        table = table.child(line(t)).child(
            row()
                .key(format!("action-{key}"))
                .w_full()
                .h(if t.short {
                    67.0
                } else if t.compact {
                    71.0
                } else {
                    77.0
                })
                .center_y()
                .gap(14.0)
                .px(16.0)
                .fill(if selected { t.selected_row } else { t.raised })
                .hover(if selected { t.selected_row } else { t.hover })
                .child(selection_rail(t, selected, "action-selection"))
                .child(
                    row()
                        .h_full()
                        .grow(1.6)
                        .min_w(128.0)
                        .center_y()
                        .gap(13.0)
                        .role("button")
                        .label(name.clone())
                        .on_press(move |s: &mut State| {
                            s.selected_action.clone_from(&activate);
                            s.observe_action();
                        })
                        .child(glyph(t, action, 40.0))
                        .child(
                            col()
                                .min_w(0.0)
                                .gap(4.0)
                                .child(strong(t, name).max_lines(1))
                                .child(label_text(&label, 12.0, 400.0, t.secondary).max_lines(1)),
                        ),
                )
                .child(if t.narrow {
                    el()
                } else {
                    label_text(label, 12.0, 400.0, t.secondary)
                        .grow(0.85)
                        .min_w(76.0)
                        .max_lines(1)
                })
                .child(
                    col().grow(0.7).min_w(60.0).items_start().child(
                        row()
                            .px(7.0)
                            .py(3.0)
                            .radius(10.0)
                            .border(1.0, t.border)
                            .fill(t.sunken)
                            .child(label_text(group, 12.0, 400.0, t.secondary)),
                    ),
                )
                .child(if t.compact {
                    el()
                } else {
                    copy(t, compact(&action["global_shortcut"]))
                        .grow(0.78)
                        .min_w(82.0)
                })
                .child(
                    icon_button(
                        t,
                        s.tr(if running {
                            "停止动作"
                        } else {
                            "运行动作"
                        }),
                        if running { "Stop" } else { "Play" },
                        move |s| s.run_action(for_run.clone()),
                    )
                    .size(34.0, 34.0)
                    .px(0.0)
                    .fill(t.raised)
                    .border(1.0, t.strong_border),
                ),
        );
    }
    let title_and_count = row()
        .center_y()
        .gap(9.0)
        .child(heading(
            t,
            s.tr("快捷动作"),
            if t.short { 25.0 } else { 28.0 },
        ))
        .child(chip(t, matches.len().to_string()));
    let mut title = col().grow(1.0).min_w(0.0).gap(5.0).child(title_and_count);
    if !t.compact {
        title = title.child(copy(
            t,
            s.tr("运行常用操作，或从预设库添加更多跨平台动作。"),
        ));
    }
    let utilities = row()
        .gap(7.0)
        .child(
            button_icon(
                t,
                s.tr("预设库"),
                Button::Secondary,
                "PuzzlePiece",
                |s| {
                    s.modal = "action-presets";
                    s.call("presets", "get_action_presets", Value::Null);
                },
            )
            .h(42.0),
        )
        .child(
            button(t, s.tr("导入"), Button::Secondary, |s| {
                s.field("action-import", "");
                s.modal = "action-import";
            })
            .h(42.0),
        )
        .child(
            button(t, s.tr("导出"), Button::Secondary, |s| {
                s.modal = "action-export";
                s.call("action-export", "export_actions_text", Value::Null);
            })
            .h(42.0),
        );
    let search = search(s, t, "action-search", "搜索动作")
        .grow(1.0)
        .min_w(110.0)
        .h(42.0);
    let toolbar = if t.narrow {
        col()
            .gap(8.0)
            .child(search)
            .child(row().justify_end().child(utilities))
    } else {
        row()
            .w_full()
            .center_y()
            .gap(12.0)
            .child(search)
            .child(utilities)
    };
    let primary = col()
        .w_full()
        .min_w(0.0)
        .min_h(0.0)
        .grow(1.0)
        .px(t.page_padding)
        .pt(if t.short { 15.0 } else { 23.0 })
        .child(
            row().w_full().center_y().gap(12.0).child(title).child(
                button_icon(t, s.tr("新建动作"), Button::Primary, "Plus", |s| {
                    s.edit_action(None)
                })
                .h(44.0)
                .px(15.0),
            ),
        )
        .child(toolbar.py(12.0))
        .child(line(t))
        .child(
            col().py(13.0).pb(28.0).min_h(0.0).grow(1.0).child(
                card(t)
                    .clip_rounded(14.0)
                    .box_shadow(panel_shadow(t))
                    .min_h(0.0)
                    .grow(1.0)
                    .child(headings)
                    .child(scroller(table).grow(1.0)),
            ),
        );
    let panel = if let Some(action) = selected {
        let for_run = action.clone();
        let for_edit = action.clone();
        let action_id = id(action);
        let output = s.datum("action-output");
        let running = flag(action, "isRunning");
        let status = s.tr(if running { "运行中" } else { "就绪" });
        let tone = if running { t.accent_text } else { t.success };
        let detail_description = description(s, action);
        let mut status_chip = row()
            .h(24.0)
            .center_y()
            .px(9.0)
            .radius(12.0)
            .fill(tone.alpha(0.12))
            .tint_motion();
        if running {
            status_chip = status_chip.child(motion::rim(
                1.0,
                12.0,
                t.accent.alpha(0.18),
                t.accent,
                t.accent_soft,
            ));
        }
        let status_chip = status_chip.child(label_text(&status, 11.0, 660.0, tone));
        let shortcut = if action["global_shortcut"].is_null() {
            s.tr("添加全局快捷键")
        } else {
            compact(&action["global_shortcut"])
        };
        let for_shortcut = action.clone();
        let basic = col()
            .w_full()
            .px(2.0)
            .gap(0.0)
            .child(detail_title(t, "Info", s.tr("基本信息")))
            .child(detail_line(
                t,
                s.tr("动作类型"),
                copy(t, s.tr(str_at(action, "actionTypeLabel"))),
            ))
            .child(line(t))
            .child(detail_line(
                t,
                s.tr("所属分组"),
                copy(t, s.tr(str_at(action, "group"))),
            ))
            .child(line(t))
            .child(detail_line(
                t,
                s.tr("全局快捷键"),
                row()
                    .gap(4.0)
                    .center_y()
                    .role("button")
                    .jelly()
                    .label(shortcut.clone())
                    .on_press(move |s: &mut State| s.edit_action(Some(for_shortcut.clone())))
                    .child(icon("Plus", 14.0, t.accent, false))
                    .child(label_text(shortcut, 13.0, 540.0, t.accent_text)),
            ))
            .child(line(t))
            .child(detail_line(
                t,
                s.tr("运行状态"),
                row()
                    .gap(7.0)
                    .center_y()
                    .child(el().size(7.0, 7.0).radius(4.0).fill(tone).tint_motion())
                    .child(copy(t, &status)),
            ));
        let mut content = col()
            .gap(12.0)
            .child(
                card(t)
                    .border(1.0, t.strong_border)
                    .box_shadow(panel_shadow(t))
                    .padding(14.0)
                    .gap(15.0)
                    .child(
                        row()
                            .gap(14.0)
                            .center_y()
                            .child(glyph(t, action, 58.0))
                            .child(
                                col()
                                    .gap(8.0)
                                    .grow(1.0)
                                    .min_w(0.0)
                                    .items_start()
                                    .child(status_chip)
                                    .child(
                                        label_text(&detail_description, 12.0, 400.0, t.secondary)
                                            .wrap(),
                                    ),
                            ),
                    )
                    .child(
                        button_icon(
                            t,
                            s.tr(if running {
                                "停止动作"
                            } else {
                                "运行动作"
                            }),
                            Button::Outline,
                            if running { "Stop" } else { "Play" },
                            move |s| s.run_action(for_run.clone()),
                        )
                        .h(42.0),
                    ),
            )
            .child(line(t))
            .child(basic);
        let (label, value, is_code) = content_label(s, action);
        let style = rune::tok::TextStyle::new(12.0, 400.0).lh(19.0);
        if !value.is_empty() {
            content = content.child(line(t)).child(
                col()
                    .gap(5.0)
                    .child(detail_title(t, "FileText", s.tr(label)))
                    .child(
                        card(t)
                            .padding(14.0)
                            .gap(6.0)
                            .radius(10.0)
                            .fill(t.accent_soft)
                            .border(1.0, t.accent.alpha(0.28))
                            .child(
                                rune::text(value)
                                    .font(if is_code { style.mono() } else { style })
                                    .color(t.text)
                                    .wrap()
                                    .selectable(true),
                            )
                            .child(label_text(detail_description, 12.0, 400.0, t.secondary).wrap()),
                    ),
            );
        }
        if output["actionId"] == action["id"] && !list(&output["lines"]).is_empty() {
            let recent = list(&output["lines"])
                .iter()
                .rev()
                .take(5)
                .rev()
                .filter_map(Value::as_str)
                .collect::<Vec<_>>()
                .join("\n");
            content = content.child(section(
                t,
                s.tr("最近输出"),
                card(t)
                    .padding(11.0)
                    .child(copy(t, recent).selectable(true)),
            ));
        }
        detail(
            t,
            action_display(s, action),
            s.tr("取消选择"),
            content,
            row()
                .px(14.0)
                .py(10.0)
                .gap(8.0)
                .fill(t.surface)
                .child(
                    button_icon(
                        t,
                        s.tr("编辑"),
                        Button::Secondary,
                        "PencilSimple",
                        move |s| s.edit_action(Some(for_edit.clone())),
                    )
                    .grow(1.0)
                    .h(42.0),
                )
                .child(
                    button_icon(t, s.tr("删除"), Button::Danger, "Trash", move |s| {
                        let action_id = action_id.clone();
                        s.ask(
                            s.tr("删除动作？"),
                            s.tr("此操作无法撤销。"),
                            move |s| {
                                s.call(
                                    "refresh-actions",
                                    "delete_action",
                                    json!({"actionId":action_id}),
                                )
                            },
                        );
                    })
                    .grow(1.0),
                ),
            |s| {
                s.selected_action.clear();
                s.call("quiet", "observe_action_output", json!({"actionId":null}));
            },
        )
        .key(format!("action-detail-{}", s.selected_action))
    } else {
        col()
            .w(t.detail_width)
            .h_full()
            .justify_center()
            .fill(t.sunken)
            .child(empty(
                t,
                "Lightning",
                s.tr("选择一个动作"),
                s.tr("查看详细信息、测试或编辑动作。"),
            ))
    };
    row()
        .min_w(0.0)
        .min_h(0.0)
        .child(primary)
        .child(el().w(1.0).h_full().fill(t.border))
        .child(panel)
}

impl State {
    fn notification_request(&mut self, action: &'static str, args: Value) {
        if !self.datum("notification-mutation").is_null() {
            return;
        }
        self.store("notification-mutation", json!(action));
        let command = match action {
            "create" => "create_test_notification",
            "read" => "mark_notification_read",
            "delete" => "delete_notification",
            _ => return,
        };
        self.call(format!("notification:{action}"), command, args);
    }

    pub(super) fn notification_reply(&mut self, tag: &str, result: Result<Value, String>) {
        self.data.remove("notification-mutation");
        match result {
            Ok(entries) => {
                if tag != "notification:read"
                    || !list(&entries)
                        .iter()
                        .any(|notice| notice["id"] == self.selected_notification)
                {
                    self.selected_notification = list(&entries).first().map(id).unwrap_or_default();
                }
                self.store("notifications", entries);
                let message = match tag {
                    "notification:create" => "测试通知已写入 Host 队列",
                    "notification:delete" => "通知已删除",
                    _ => "已在 Host 标记为全局已读",
                };
                self.feedback(self.tr(message), false);
            }
            Err(error) => self.feedback(error, true),
        }
    }
}

fn notice_time(s: &State, entry: &Value, full: bool) -> String {
    let millis = entry["createdAtMs"].as_i64().unwrap_or(0);
    let Some(when) = chrono::DateTime::from_timestamp_millis(millis).filter(|_| millis > 0) else {
        return "—".to_owned();
    };
    let when = when.with_timezone(&chrono::Local);
    let format = if full {
        if s.tr("时间") == "Time" {
            "%-m/%-d/%Y, %H:%M:%S"
        } else {
            "%Y/%-m/%-d %H:%M:%S"
        }
    } else if when.date_naive() == chrono::Local::now().date_naive() {
        "%H:%M"
    } else {
        "%m/%d"
    };
    when.format(format).to_string()
}

fn notice_icon(t: Theme, entry: &Value, large: bool) -> El {
    let (symbol, color) = match str_at(entry, "kind") {
        "action_required" => ("Code", t.accent),
        "task_completed" => ("CheckCircle", rune::Color::srgb(0x22965a)),
        _ => ("FileText", rune::Color::srgb(0x3478d8)),
    };
    let size = if large { 72.0 } else { 42.0 };
    let glyph_size = if large { 30.0 } else { 23.0 };
    let glyph = icon(symbol, glyph_size, color, false);
    row()
        .size(size, size)
        .center_y()
        .justify_center()
        .radius(if large { 14.0 } else { 10.0 })
        .fill(if symbol == "Code" {
            t.accent_soft
        } else {
            color.alpha(0.09)
        })
        .border(1.0, color.alpha(0.18))
        .child(if large && entry["kind"] == "task_completed" {
            motion::sparkle(glyph, glyph_size, color)
        } else {
            glyph
        })
}

fn notice_columns(content: El, source: El, status: El, time: El) -> [El; 4] {
    [
        col().grow(1.0).min_w(0.0).child(content),
        col().w_frac(0.218).min_w(0.0).child(source),
        col().w_frac(0.161).min_w(0.0).child(status),
        col().w(60.0).min_w(0.0).child(time),
    ]
}

pub(super) fn notifications(s: &State, t: Theme) -> El {
    let query = s.field_text("notification-search").trim().to_lowercase();
    let all = list(s.datum("notifications"));
    let matches = all
        .iter()
        .filter(|entry| {
            ["title", "body", "source"].into_iter().any(|key| {
                let value = str_at(entry, key);
                value.to_lowercase().contains(&query) || s.tr(value).to_lowercase().contains(&query)
            })
        })
        .collect::<Vec<_>>();
    let selected = all
        .iter()
        .find(|entry| entry["id"] == s.selected_notification);
    let busy = s.datum("notification-mutation").is_string();
    let delivery = |value: &Value| {
        s.tr(match str_at(value, "deliveryState") {
            "read" => "已读",
            "waitingForDevice" => "等待上线",
            _ => "未读",
        })
    };
    let headings = row()
        .h(48.0)
        .px(16.0)
        .center_y()
        .gap(14.0)
        .fill(t.table_header)
        .children(notice_columns(
            label_text(s.tr("通知内容"), 12.0, 560.0, t.muted),
            label_text(s.tr("来源"), 12.0, 560.0, t.muted),
            label_text(s.tr("状态"), 12.0, 560.0, t.muted),
            label_text(s.tr("时间"), 12.0, 560.0, t.muted),
        ));
    let mut records = col().w_full();
    if matches.is_empty() {
        records = records.child(
            empty(
                t,
                "Bell",
                s.tr("暂无通知"),
                s.tr("Agent 发送的通知会保存在 Host，设备上线后再拉取。"),
            )
            .min_h(260.0),
        );
    }
    for notice in &matches {
        let key = id(notice);
        let chosen = key == s.selected_notification;
        let title = s.tr(str_at(notice, "title"));
        let state_color = match str_at(notice, "deliveryState") {
            "read" => rune::Color::srgb(0x29965a),
            "waitingForDevice" => t.muted,
            _ => rune::Color::srgb(0xdd7a00),
        };
        records = records.child(line(t)).child(
            row()
                .key(format!("notification-{key}"))
                .h(81.0)
                .px(16.0)
                .gap(14.0)
                .center_y()
                .fill(if chosen { t.selected_row } else { t.surface })
                .hover(if chosen { t.selected_row } else { t.hover })
                .label(title.clone())
                .role("button")
                .on_press(move |s: &mut State| s.selected_notification.clone_from(&key))
                .child(selection_rail(t, chosen, "notification-selection"))
                .children(notice_columns(
                    row()
                        .center_y()
                        .gap(13.0)
                        .min_w(0.0)
                        .child(notice_icon(t, notice, false))
                        .child(
                            col()
                                .min_w(0.0)
                                .grow(1.0)
                                .gap(5.0)
                                .child(strong(t, title).max_lines(1))
                                .child(
                                    label_text(str_at(notice, "body"), 12.0, 400.0, t.secondary)
                                        .max_lines(1),
                                ),
                        ),
                    label_text(str_at(notice, "source"), 12.0, 400.0, t.muted).max_lines(1),
                    row()
                        .center_y()
                        .gap(8.0)
                        .min_w(0.0)
                        .child(el().size(7.0, 7.0).radius(4.0).fill(state_color))
                        .child(label_text(delivery(notice), 12.0, 400.0, state_color).max_lines(1)),
                    row().justify_end().child(label_text(
                        notice_time(s, notice, false),
                        12.0,
                        400.0,
                        t.muted,
                    )),
                )),
        );
    }
    let mut title = col().gap(5.0).child(
        row()
            .center_y()
            .gap(9.0)
            .child(heading(t, s.tr("通知"), if t.short { 25.0 } else { 28.0 }))
            .child(chip(t, matches.len().to_string())),
    );
    if !t.compact {
        title = title.child(copy(
            t,
            s.tr("Agent 写入 Host 的通知会在设备上线后送达，并由 Host 聚合已读状态。"),
        ));
    }
    let toolbar = row()
        .w_full()
        .center_y()
        .gap(12.0)
        .py(13.0)
        .child(
            search(s, t, "notification-search", "搜索通知")
                .grow(1.0)
                .min_w(0.0)
                .h(42.0),
        )
        .child(
            button_icon(
                t,
                s.tr("发送测试通知"),
                Button::Secondary,
                "Bell",
                |s| s.notification_request("create", Value::Null),
            )
            .h(42.0)
            .disabled(busy),
        );
    let main = col()
        .grow(1.0)
        .min_w(0.0)
        .min_h(0.0)
        .px(t.page_padding)
        .pt(if t.short { 15.0 } else { 23.0 })
        .child(title)
        .child(toolbar)
        .child(line(t))
        .child(
            col().pt(13.0).pb(28.0).min_h(0.0).grow(1.0).child(
                card(t)
                    .clip_rounded(14.0)
                    .box_shadow(panel_shadow(t))
                    .min_h(0.0)
                    .grow(1.0)
                    .child(headings)
                    .child(scroller(records).grow(1.0)),
            ),
        );
    let panel = if let Some(entry) = selected {
        let key = id(entry);
        let read_key = key.clone();
        let mark_read =
            move |s: &mut State| s.notification_request("read", json!({"notificationId":read_key}));
        let read = entry["deliveryState"] == "read";
        let facts = [
            (s.tr("来源"), str_at(entry, "source").to_owned()),
            (s.tr("状态"), delivery(entry)),
            (s.tr("时间"), notice_time(s, entry, true)),
            (s.tr("目标"), s.tr("所有已配对设备")),
        ];
        let mut information = col().gap(10.0).child(strong(t, s.tr("基本信息")));
        let mut details = col().pt(4.0).gap(11.0);
        for (label, value) in facts.into_iter().chain(
            entry["readByDeviceName"]
                .as_str()
                .filter(|name| !name.is_empty())
                .map(|name| (s.tr("阅读设备"), name.to_owned())),
        ) {
            details = details.child(
                row()
                    .gap(6.0)
                    .justify_between()
                    .child(label_text(label, 13.0, 400.0, t.muted))
                    .child(
                        label_text(value, 13.0, 400.0, t.secondary)
                            .min_w(0.0)
                            .max_lines(1),
                    ),
            );
        }
        information = information.child(details);
        let content_panel = |title: &str, text: &str| {
            card(t)
                .fill(t.sunken)
                .border(0.0, t.border)
                .padding(16.0)
                .gap(11.0)
                .box_shadow(panel_shadow(t))
                .child(strong(t, s.tr(title)))
                .child(
                    label_text(s.tr(text), 13.0, 400.0, t.secondary)
                        .wrap()
                        .selectable(true),
                )
        };
        let content = col()
            .w_full()
            .gap(12.0)
            .child(
                card(t)
                    .border(1.0, t.strong_border)
                    .box_shadow(panel_shadow(t))
                    .px(14.0)
                    .pt(14.0)
                    .pb(14.0)
                    .gap(16.0)
                    .items_center()
                    .child(notice_icon(t, entry, true))
                    .child(if read {
                        row()
                            .h(42.0)
                            .center_y()
                            .gap(7.0)
                            .child(icon("CheckCircle", 17.0, t.success, false))
                            .child(label_text(
                                s.tr("已在 Host 确认阅读"),
                                12.0,
                                620.0,
                                t.success,
                            ))
                    } else {
                        button_icon(
                            t,
                            s.tr("标记已读"),
                            Button::Outline,
                            "CheckCircle",
                            mark_read.clone(),
                        )
                        .w_full()
                        .h(42.0)
                        .disabled(busy)
                    }),
            )
            .child(
                card(t)
                    .fill(t.sunken)
                    .border(0.0, t.border)
                    .padding(16.0)
                    .box_shadow(panel_shadow(t))
                    .child(information),
            )
            .child(content_panel(
                "通知内容",
                entry["body"]
                    .as_str()
                    .filter(|body| !body.is_empty())
                    .unwrap_or("无附加内容"),
            ))
            .child(content_panel(
                "说明",
                "任一已配对设备阅读后，Host 会记录全局已读，其他设备不再重新拉取。",
            ));
        let title = s.tr(str_at(entry, "title"));
        let mut footer = row().px(12.0).py(11.0).gap(10.0).fill(t.surface);
        if !read {
            footer = footer.child(
                button_icon(
                    t,
                    s.tr("标记已读"),
                    Button::Secondary,
                    "CheckCircle",
                    mark_read,
                )
                .grow(1.0)
                .h(42.0)
                .disabled(busy),
            );
        }
        footer = footer.child(
            button_icon(t, s.tr("删除"), Button::Danger, "Trash", {
                let title = title.clone();
                move |s| {
                    let key = key.clone();
                    s.ask(
                        s.tr("删除通知？"),
                        s.tr("“{name}”将被永久删除，此操作无法撤销。")
                            .replace("{name}", &title),
                        move |s| s.notification_request("delete", json!({"notificationId":key})),
                    );
                }
            })
            .h(42.0)
            .grow(1.0)
            .disabled(busy),
        );
        col()
            .key(format!("notification-detail-{}", s.selected_notification))
            .fold_in()
            .w(t.detail_width)
            .h_full()
            .min_h(0.0)
            .fill(t.sunken)
            .child(
                row()
                    .w_full()
                    .h(if t.short { 58.0 } else { 64.0 })
                    .px(20.0)
                    .gap(6.0)
                    .center_y()
                    .fill(t.surface)
                    .child(
                        label_text(title, 15.0, 640.0, t.text)
                            .grow(1.0)
                            .min_w(0.0)
                            .max_lines(1),
                    )
                    .child(
                        icon_button(t, s.tr("取消选择"), "X", |s| {
                            s.selected_notification.clear()
                        })
                        .size(31.0, 31.0)
                        .px(0.0),
                    ),
            )
            .child(line(t))
            .child(scroller(col().w_full().padding(12.0).child(content)).grow(1.0))
            .child(line(t))
            .child(footer)
    } else {
        col()
            .w(t.detail_width)
            .h_full()
            .justify_center()
            .fill(t.sunken)
            .child(empty(
                t,
                "Bell",
                s.tr("选择一条通知"),
                s.tr("查看来源、内容和 Host 已读状态。"),
            ))
    };
    row()
        .w_full()
        .min_w(0.0)
        .min_h(0.0)
        .child(main)
        .child(el().w(1.0).h_full().fill(t.border))
        .child(panel)
}

pub(super) fn dialog(s: &State, t: Theme) -> El {
    let cancel = |s: &mut State| {
        if !s.return_to_automation(false) {
            s.modal = "";
        }
        s.data.remove("shortcut-capture");
        s.data.remove("action-pending");
    };
    let (title, body) = match s.modal {
        "action-presets" => {
            let mut content = col()
                .gap(8.0)
                .child(search(s, t, "preset-search", "搜索预设"));
            let query = s.field_text("preset-search").to_lowercase();
            for preset in list(s.datum("presets"))
                .iter()
                .filter(|p| s.tr(str_at(p, "name")).to_lowercase().contains(&query))
            {
                let key = id(preset);
                let control = if flag(preset, "installed") {
                    chip(t, s.tr("已添加"))
                } else {
                    button(t, s.tr("添加"), Button::Secondary, move |s| {
                        s.call(
                            "install-preset",
                            "install_action_preset",
                            json!({"presetId":key}),
                        )
                    })
                };
                content = content.child(card(t).child(item_row(
                    t,
                    s.tr(str_at(preset, "name")),
                    s.tr(str_at(preset, "description")),
                    control,
                )));
            }
            (s.tr("预设库"), content)
        }
        "action-import" => (
            s.tr("导入动作"),
            col()
                .gap(10.0)
                .child(field(s, t, "action-import", s.tr("粘贴动作配置"), true))
                .child(
                    row()
                        .justify_end()
                        .gap(8.0)
                        .child(button(t, s.tr("取消"), Button::Secondary, cancel))
                        .child(button(t, s.tr("导入"), Button::Primary, |s| {
                            s.call(
                                "import-actions",
                                "import_actions_text",
                                json!({"text":s.field_text("action-import")}),
                            )
                        })),
                ),
        ),
        "action-export" => {
            let output = s.datum("action-export").as_str().unwrap_or("").to_owned();
            let for_clipboard = output.clone();
            (
                s.tr("导出动作"),
                col()
                    .gap(10.0)
                    .child(
                        card(t)
                            .padding(12.0)
                            .child(copy(t, output).selectable(true)),
                    )
                    .child(row().justify_end().child(button_tx(
                        t,
                        s.tr("复制"),
                        Button::Primary,
                        move |_, tx| tx.copy(for_clipboard.clone()),
                    ))),
            )
        }
        _ => {
            let action = &s.action_draft;
            let kind = str_at(&action["action_type"], "type");
            let mut fields = col()
                .gap(9.0)
                .child(
                    row()
                        .gap(8.0)
                        .child(field(s, t, "action-name", s.tr("动作名称"), false).grow(1.0))
                        .child(field(s, t, "action-group", s.tr("所属分组"), false).grow(1.0)),
                )
                .child(strong(t, s.tr("动作类型")));
            for types in TYPES.chunks(3) {
                fields =
                    fields.child(row().gap(4.0).children(types.iter().map(|&(value, label)| {
                        segment(t, s.tr(label), kind == value, move |s| {
                            s.action_draft["action_type"] = json!({"type":value})
                        })
                    })));
            }
            let names: &[(&str, &str, bool)] = match kind {
                "LaunchApp" => &[
                    ("action-app_name", "应用名称", false),
                    ("action-app_path", "应用路径", false),
                ],
                "OpenPath" => &[("action-path", "路径", false)],
                "OpenUrl" => &[("action-url", "网址", false)],
                "Hotkey" => &[
                    ("action-modifiers", "修饰键", false),
                    ("action-key", "按键", false),
                ],
                "ShellCommand" => &[
                    ("action-command", "命令", true),
                    ("action-working_dir", "工作目录", false),
                ],
                "ToggleShellCommand" => &[
                    ("action-start_command", "启动命令", true),
                    ("action-stop_command", "停止命令", true),
                    ("action-working_dir", "工作目录", false),
                ],
                "AppleScript" => &[("action-script", "脚本", true)],
                "SetSystemVolume" => &[("action-volume", "音量", false)],
                _ => &[],
            };
            for &(key, label, multiline) in names {
                fields = fields.child(copy(t, s.tr(label))).child(field(
                    s,
                    t,
                    key,
                    s.tr(label),
                    multiline,
                ));
            }
            if kind == "LaunchApp" && !list(s.datum("installed-apps")).is_empty() {
                let query = s.field_text("action-app-search").to_lowercase();
                fields = fields.child(field(s, t, "action-app-search", s.tr("搜索应用"), false));
                if !query.is_empty() {
                    for app in list(s.datum("installed-apps"))
                        .iter()
                        .filter(|a| str_at(a, "name").to_lowercase().contains(&query))
                        .take(6)
                    {
                        let (name, path) = (
                            str_at(app, "name").to_owned(),
                            str_at(app, "path").to_owned(),
                        );
                        fields = fields.child(button(t, &name, Button::Secondary, {
                            let name = name.clone();
                            move |s| {
                                s.field("action-app_name", &name);
                                s.field("action-app_path", &path);
                                s.field("action-app-search", "");
                                s.call(
                                    format!("app-icon:{path}"),
                                    "get_installed_app_icon",
                                    json!({"path":path}),
                                );
                            }
                        }));
                    }
                }
                let image = s.datum(&format!("app-icon:{}", s.field_text("action-app_path")));
                if let Some(preview) = image.as_str().and_then(|url| data_image(url, [36.0, 36.0]))
                {
                    fields = fields.child(
                        row()
                            .gap(7.0)
                            .center_y()
                            .child(preview)
                            .child(strong(t, s.field_text("action-app_name"))),
                    );
                }
            }
            let operations: &[(&str, &str)] = match kind {
                "System" => &[
                    ("lock_screen", "锁定屏幕"),
                    ("sleep", "睡眠"),
                    ("display_sleep", "关闭显示器"),
                    ("shutdown", "关机"),
                    ("restart", "重新启动"),
                    ("screenshot_full", "全屏截图"),
                    ("screenshot_region", "区域截图"),
                ],
                "Media" => &[
                    ("toggle_play_pause", "播放 / 暂停"),
                    ("play", "播放"),
                    ("pause", "暂停"),
                    ("next", "下一首"),
                    ("previous", "上一首"),
                    ("seek_forward", "快进"),
                    ("seek_backward", "快退"),
                ],
                _ => &[],
            };
            for values in operations.chunks(4) {
                let current = action["action_type"]["operation"]
                    .as_str()
                    .unwrap_or(operations[0].0);
                fields = fields.child(row().gap(4.0).children(values.iter().map(
                    |&(value, label)| {
                        segment(t, s.tr(label), value == current, move |s| {
                            s.action_draft["action_type"]["operation"] = json!(value)
                        })
                    },
                )));
            }
            if matches!(kind, "SetMicrophone" | "SetSystemMuted") {
                let (key, label) = if kind == "SetMicrophone" {
                    ("active", "启用麦克风")
                } else {
                    ("muted", "静音")
                };
                fields = fields.child(toggle_row(
                    t,
                    s.tr(label),
                    "",
                    flag(&action["action_type"], key),
                    move |s| {
                        s.action_draft["action_type"][key] =
                            json!(!flag(&s.action_draft["action_type"], key))
                    },
                ));
            }
            let mut icons = col().gap(5.0);
            for chunk in ACTION_ICONS.chunks(6) {
                icons = icons.child(row().gap(5.0).children(chunk.iter().map(
                    |&(key, label, svg)| {
                        let selected = s.field_text("action-icon_id") == key;
                        let color = if selected { t.accent } else { t.secondary };
                        row()
                            .size(36.0, 36.0)
                            .center_y()
                            .justify_center()
                            .radius(8.0)
                            .border(1.0, if selected { t.accent } else { t.border })
                            .fill(if selected { t.accent_soft } else { t.surface })
                            .role("button")
                            .label(s.tr(label))
                            .on_press(move |s: &mut State| {
                                s.field("action-icon_id", key);
                                s.field("action-icon_svg", svg);
                            })
                            .child(
                                svg_icon(svg, color, 20.0)
                                    .unwrap_or_else(|| icon("Lightning", 20.0, color, false)),
                            )
                    },
                )));
            }
            let capturing = s.datum("shortcut-capture") == "action-global_shortcut";
            fields = fields
                .child(strong(t, s.tr("图标")))
                .child(icons)
                .child(field(s, t, "action-icon_svg", s.tr("SVG 图标"), true))
                .child(
                    row()
                        .gap(8.0)
                        .child(
                            field(s, t, "action-global_shortcut", s.tr("全局快捷键"), false)
                                .grow(1.0),
                        )
                        .child(button(
                            t,
                            s.tr(if capturing {
                                "请按快捷键"
                            } else {
                                "录制快捷键"
                            }),
                            Button::Secondary,
                            |s| s.store("shortcut-capture", json!("action-global_shortcut")),
                        )),
                )
                .child(field(s, t, "action-color", s.tr("颜色"), false))
                .child(toggle_row(
                    t,
                    s.tr("运行前确认"),
                    "",
                    flag(action, "confirm_before_run"),
                    |s| {
                        s.action_draft["confirm_before_run"] =
                            json!(!flag(&s.action_draft, "confirm_before_run"))
                    },
                ))
                .child(
                    row()
                        .justify_end()
                        .gap(8.0)
                        .child(button(t, s.tr("取消"), Button::Secondary, cancel))
                        .child(
                            button(t, s.tr("保存"), Button::Primary, State::save_action)
                                .disabled(s.datum("action-pending").is_object()),
                        ),
                );
            (
                s.tr(if num(action, "revision") == 0 {
                    "新建动作"
                } else {
                    "编辑动作"
                }),
                fields,
            )
        }
    };
    modal(t, title, body, cancel)
}

#[cfg(test)]
pub(crate) fn fixture(state: &mut State) {
    let rows = [
        (
            "action-dev",
            "启动开发环境",
            "terminal",
            "#252A34",
            "开发",
            "Shell 脚本",
            json!({"type":"ShellCommand","command":"cd ~/projects/my-app\nnpm install\nnpm run dev","working_dir":"~/projects/my-app"}),
        ),
        (
            "action-folder",
            "打开工作目录",
            "folder",
            "#3B82F6",
            "开发",
            "打开文件夹",
            json!({"type":"LaunchApp","app_name":"Finder","app_path":null}),
        ),
        (
            "action-music",
            "播放专注歌单",
            "play",
            "#9333EA",
            "媒体",
            "媒体播放",
            json!({"type":"AppleScript","script":"tell application \"Music\" to play playlist \"Focus\""}),
        ),
        (
            "action-git",
            "Git 推送",
            "terminal",
            "#F15A3C",
            "开发",
            "Shell 脚本",
            json!({"type":"ShellCommand","command":"git push","working_dir":"~/projects/my-app"}),
        ),
        (
            "action-db",
            "本地数据库启动",
            "toggle",
            "#22A06B",
            "开发",
            "开关命令",
            json!({"type":"ToggleShellCommand","start_command":"docker compose up -d db","stop_command":"docker compose stop db","working_dir":"~/projects/my-app"}),
        ),
        (
            "action-capture",
            "截取并复制",
            "crosshair",
            "#111827",
            "常用",
            "自动化",
            json!({"type":"Hotkey","modifiers":["command","shift"],"key":"4"}),
        ),
    ];
    let actions=rows.into_iter().enumerate().map(|(index,(id,name,icon,color,group,label,action_type))|{
        let svg=ACTION_ICONS.iter().find(|(key,_,_)|*key==icon).unwrap().2;
        json!({"id":id,"name":name,"icon_id":icon,"icon_svg":svg,"color":color,"group":group,"sort_order":index,
            "source_preset_id":null,"revision":0,"confirm_before_run":false,"global_shortcut":null,"action_type":action_type,
            "actionTypeLabel":label,"isToggle":id=="action-db","isRunning":false,"requiresConfirmation":false,"globalShortcutError":null})
    }).collect::<Vec<_>>();
    state.apply_desktop(json!({
        "revision":0,"port":8765,"localDeviceName":"设计工作站","localPlatform":"macos","serverRunning":true,
        "actions":actions,
        "connectedDevices":[{"id":"device-iphone","name":"我的 iPhone","autoConnect":true}],
        "pairedDevices":[{"id":"device-iphone","name":"我的 iPhone","autoConnect":true},{"id":"device-ipad","name":"iPad Pro","autoConnect":false}],
        "unreadNotificationCount":2,"pendingPairing":null,"outgoingPairings":[],"inputPermission":"Granted",
        "activeInputDevice":null,"inputMetrics":null,"mcpRunning":true,"mcpPort":8766,
        "privacy":{"active":false,"manualEnabled":false,"mirrorDetected":false,"presenceGuard":false,"visibleProtectedWindows":[],
            "settings":{"autoEnableOnMirror":true,"autoEnableOnUntrustedPresence":true,"allowRemoteActions":true,
                "maskStyle":"frosted","protectedApps":[
                    {"name":"微信","identifier":"com.tencent.xinWeChat","path":null,"enabled":true},
                    {"name":"钉钉","identifier":"com.alibaba.DingTalkMac","path":null,"enabled":true},
                    {"name":"飞书","identifier":"com.bytedance.Feishu","path":null,"enabled":true}
                ]
            }},
    }));
    state.apply_transfers(json!({"revision":0,"deviceId":"fixture","deviceName":"设计工作站","receiveDirectory":"~/Downloads",
        "discoverable":true,"peers":[],"transfers":[]}));
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::protocol::Request;

    #[test]
    fn action_editor_validates_shortcut_then_saves_existing_command_and_revision() {
        let (send, receive) = std::sync::mpsc::channel();
        let mut state = State {
            host: Host {
                label: "main".to_owned(),
                requests: Some(send),
                ..Default::default()
            },
            ..Default::default()
        };
        fixture(&mut state);
        let mut action = state.actions[0].clone();
        action["revision"] = json!(4);
        state.edit_action(Some(action));
        assert!(
            matches!(receive.try_recv().unwrap(),Request::Call{command,..} if command=="list_installed_apps")
        );
        state.field("action-name", "New title");
        state.field("action-global_shortcut", "CmdOrCtrl+Shift+D");
        state.save_action();
        match receive.try_recv().unwrap() {
            Request::Call { command, args, .. } => {
                assert_eq!(command, "validate_action_shortcut");
                assert_eq!(
                    args,
                    json!({"actionId":"action-dev","shortcut":"CmdOrCtrl+Shift+D"})
                );
            }
            _ => panic!("expected shortcut validation"),
        }
        assert!(receive.try_recv().is_err());
        state.reply("validate-action-shortcut".to_owned(), Ok(Value::Null));
        match receive.try_recv().unwrap() {
            Request::Call { command, args, .. } => {
                assert_eq!(command, "save_action");
                let action = &args["action"];
                assert_eq!(action["id"], "action-dev");
                assert_eq!(action["revision"], 4);
                assert_eq!(action["name"], "New title");
                assert_eq!(
                    action["action_type"]["command"],
                    "cd ~/projects/my-app\nnpm install\nnpm run dev"
                );
                assert_eq!(action["action_type"]["working_dir"], "~/projects/my-app");
                assert_eq!(action["global_shortcut"], "CmdOrCtrl+Shift+D");
            }
            _ => panic!("expected action save"),
        }
    }
}
