use super::*;
use std::collections::BTreeSet;

const PANEL: &str = "automation-step-panel";
const TARGET: &str = "automation-step-variable-target";
const DRAGGING: &str = "automation-step-dragging";
const HOVERED: &str = "automation-step-hovered";
const FOCUSED: &str = "automation-step-focused";
const SEARCH: &str = "automation-step-action-search";
const MAX_STEPS: usize = 64;
const PRIVACY: [(&str, &str); 2] = [
    ("builtin-automation-privacy-on", "开启投屏隐私"),
    ("builtin-automation-privacy-off", "关闭投屏隐私"),
];
const SHELLS: [&str; 5] = ["system", "sh", "bash", "zsh", "powershell"];

#[derive(Clone)]
struct StepDrag {
    definition_id: String,
    index: usize,
    count: usize,
}

impl State {
    pub(in crate::main_window) fn close_step_tool_panel(&mut self) -> bool {
        self.data.remove(HOVERED);
        self.data.remove(FOCUSED);
        self.data.remove(PANEL).is_some()
    }

    pub(super) fn open_step_tool_panel(&mut self, mode: &str) {
        let owner = str_at(&self.automation_draft, "id").to_owned();
        if str_at(self.datum(PANEL), "owner") == owner {
            self.data.get_mut(PANEL).expect("panel exists")["mode"] = json!(mode);
            return;
        }
        self.field(SEARCH, "");
        self.store(
            PANEL,
            json!({"owner":owner,"mode":mode,"tab":"mine","group":null}),
        );
    }

    fn set_step_panel_option(&mut self, key: &str, value: Value) {
        if let Some(panel) = self.data.get_mut(PANEL) {
            panel[key] = value;
        }
    }

    fn take_step_variable_target(&self) -> Option<(usize, &'static str)> {
        let target = self.datum(TARGET);
        if target["owner"] != self.automation_draft["id"] {
            return None;
        }
        let index = usize::try_from(target["index"].as_u64()?).ok()?;
        let step = list(&self.automation_draft["steps"]).get(index)?;
        let field = match (str_at(step, "type"), str_at(target, "field")) {
            ("shell", "script") => "script",
            ("notification", "title") => "title",
            ("notification", "body") => "body",
            _ => return None,
        };
        Some((index, field))
    }

    fn set_step_variable_target(&mut self, index: usize, field: &'static str) {
        self.store(
            TARGET,
            json!({
                "owner":self.automation_draft["id"],"index":index,"field":field,
            }),
        );
    }

    fn insert_step_variable(&mut self, variable: &str) -> Option<(String, usize)> {
        if !variables(&self.automation_draft["trigger"])
            .iter()
            .any(|(_, key)| *key == variable)
        {
            return None;
        }
        let (index, field) = self.take_step_variable_target()?;
        let key = step_key(index, field);
        let editor = self.fields.get_mut(&key)?;
        let token = format!("{{{{ {variable} }}}}");
        if field == "title"
            && editor.text.chars().count() - editor.selected().chars().count()
                + token.chars().count()
                > 256
        {
            return None;
        }
        editor.insert(&token);
        Some((key, editor.focus))
    }

    fn move_editor_step(&mut self, from: usize, to: usize) {
        let count = list(&self.automation_draft["steps"]).len();
        if from == to || from >= count || to >= count {
            return;
        }
        let remap = |index| {
            if index == from {
                to
            } else if from < index && index <= to {
                index - 1
            } else if to <= index && index < from {
                index + 1
            } else {
                index
            }
        };
        self.rearrange_steps(from, Some(to), |index| Some(remap(index)));
    }

    fn delete_editor_step(&mut self, index: usize) {
        if index >= list(&self.automation_draft["steps"]).len() {
            return;
        }
        self.rearrange_steps(index, None, |old| {
            if old == index {
                None
            } else {
                Some(old - usize::from(old > index))
            }
        });
    }

    fn rearrange_steps(
        &mut self,
        from: usize,
        to: Option<usize>,
        remap: impl Fn(usize) -> Option<usize>,
    ) {
        let target = self.take_step_variable_target();
        let old_fields: Vec<_> = self
            .fields
            .keys()
            .filter_map(|key| {
                let (index, suffix) = key.strip_prefix("step-")?.split_once('-')?;
                Some((key.clone(), index.parse::<usize>().ok()?, suffix.to_owned()))
            })
            .collect();
        self.sync_automation();
        let Some(steps) = self.automation_draft["steps"].as_array_mut() else {
            return;
        };
        let step = steps.remove(from);
        if let Some(to) = to {
            steps.insert(to, step);
        }
        let mut moved = Vec::new();
        for (key, index, suffix) in old_fields {
            if let Some(editor) = self.fields.remove(&key)
                && let Some(index) = remap(index)
            {
                moved.push((step_key(index, &suffix), editor));
            }
        }
        self.fields.extend(moved);
        if let Some((index, field)) = target
            && let Some(new_index) = remap(index)
        {
            self.set_step_variable_target(new_index, field);
        } else {
            self.data.remove(TARGET);
        }
        self.store(
            "automation-step-announcement",
            json!(match to {
                Some(index) => numbered(self, "动作已移到第 {index} 步", index),
                None => self.tr("已删除动作"),
            }),
        );
    }

    fn append_editor_step(&mut self, step: Value) {
        let count = list(&self.automation_draft["steps"]).len();
        if count >= MAX_STEPS {
            return;
        }
        self.sync_automation();
        let Some(steps) = self.automation_draft["steps"].as_array_mut() else {
            return;
        };
        steps.push(step.clone());
        for key in [
            "script",
            "workingDirectory",
            "title",
            "body",
            "durationSeconds",
            "timeoutSeconds",
        ] {
            if let Some(value) = step[key].as_str() {
                self.field(&step_key(count, key), value);
            } else if let Some(value) = step[key].as_u64() {
                self.field(&step_key(count, key), value.to_string());
            }
        }
        self.store(
            "automation-step-announcement",
            json!(numbered(self, "已添加动作 {index}", count)),
        );
    }

    fn add_playback_step(&mut self) {
        if list(&self.automation_draft["steps"]).len() < MAX_STEPS {
            let step =
                self.template_action("暂停音乐", json!({"type":"Media","operation":"pause"}));
            self.append_editor_step(step);
        }
    }
}

fn numbered(s: &State, label: &str, index: usize) -> String {
    s.tr(label).replace("{index}", &(index + 1).to_string())
}

fn variables(trigger: &Value) -> &'static [(&'static str, &'static str)] {
    match str_at(trigger, "type") {
        "bluetooth" => &[
            ("蓝牙设备", "event.bluetooth.deviceName"),
            ("蓝牙设备标识", "event.bluetooth.deviceId"),
            ("信号强度", "event.bluetooth.rssi"),
            ("触发原因", "event.bluetooth.reason"),
        ],
        "application" => &[
            ("应用名称", "event.app.name"),
            ("应用路径", "event.app.path"),
            ("应用 ID", "event.app.id"),
        ],
        "device" => &[
            ("设备名称", "event.device.name"),
            ("设备 ID", "event.device.id"),
        ],
        "transfer" if flag(trigger, "received") => &[
            ("发送设备名称", "event.device.name"),
            ("接收目录", "event.file.directory"),
            ("文件数量", "event.file.count"),
            ("第一个文件路径", "event.file.firstPath"),
        ],
        "transfer" => &[
            ("接收设备名称", "event.device.name"),
            ("文件数量", "event.file.count"),
        ],
        "schedule" => &[
            ("计划时间", "event.schedule.plannedAt"),
            ("实际触发时间", "event.schedule.actualAt"),
        ],
        "presence" => &[
            ("在场状态", "event.presence.state"),
            ("人脸数量", "event.presence.faceCount"),
            ("本人相似度", "event.presence.ownerSimilarity"),
        ],
        _ => &[],
    }
}

fn action_subtitle(s: &State, action: &Value) -> String {
    let action = &action["action_type"];
    match str_at(action, "type") {
        "LaunchApp" => action["app_path"]
            .as_str()
            .filter(|path| !path.is_empty())
            .unwrap_or_else(|| str_at(action, "app_name"))
            .to_owned(),
        "OpenPath" => str_at(action, "path").to_owned(),
        "OpenUrl" => str_at(action, "url").to_owned(),
        "ShellCommand" => str_at(action, "command").to_owned(),
        "ToggleShellCommand" => str_at(action, "start_command").to_owned(),
        "AppleScript" => str_at(action, "script").to_owned(),
        "Hotkey" => list(&action["modifiers"])
            .iter()
            .filter_map(Value::as_str)
            .chain(std::iter::once(str_at(action, "key")))
            .collect::<Vec<_>>()
            .join(" + "),
        "SetSystemVolume" => format!("{}%", num(action, "volume")),
        "SetSystemMuted" => s.tr(if flag(action, "muted") {
            "静音"
        } else {
            "取消静音"
        }),
        "SetMicrophone" => s.tr(if flag(action, "active") {
            "开启麦克风"
        } else {
            "静音麦克风"
        }),
        _ => s.tr(str_at(action, "operation")),
    }
}

fn action_matches(s: &State, action: &Value, group: Option<&str>, query: &str) -> bool {
    group.is_none_or(|group| str_at(action, "group") == group)
        && [str_at(action, "name"), action_subtitle(s, action).as_str()]
            .iter()
            .any(|text| text.to_lowercase().contains(query))
}

fn action_visual(t: Theme, action: Option<&Value>, fallback: &str, size: f32) -> El {
    let color = action
        .and_then(|action| rune::hex(str_at(action, "color")))
        .unwrap_or(t.accent);
    let custom = action.and_then(|action| svg_icon(str_at(action, "icon_svg"), color, size * 0.60));
    row()
        .size(size, size)
        .center_y()
        .justify_center()
        .radius(8.0)
        .fill(color.alpha(0.12))
        .child(custom.unwrap_or_else(|| icon(fallback, size * 0.63, color, false)))
}

fn labeled_editor_field(
    s: &State,
    t: Theme,
    index: usize,
    key: &'static str,
    label: &str,
    multiline: bool,
) -> El {
    let editable = matches!(key, "script" | "title" | "body");
    let input = keyed_field(s, t, step_key(index, key), s.tr(label), multiline);
    let input = if editable {
        input.on_focus_change(move |s: &mut State, focused, _| {
            if focused {
                s.set_step_variable_target(index, key);
            }
        })
    } else {
        input
    };
    col()
        .w_full()
        .gap(5.0)
        .child(label_text(s.tr(label), 12.0, 570.0, t.secondary))
        .child(input)
}

fn variables_button(s: &State, t: Theme, index: usize, field: &'static str) -> El {
    button_icon(
        t,
        s.tr("插入事件变量"),
        Button::Quiet,
        "Code",
        move |s| {
            if s.take_step_variable_target()
                .is_none_or(|(current, _)| current != index)
            {
                s.set_step_variable_target(index, field);
            }
            s.open_step_tool_panel("variables");
        },
    )
    .h(32.0)
}

fn shell_fields(s: &State, t: Theme, index: usize, step: &Value) -> El {
    let capabilities = list(s.datum("automation_capabilities"));
    let shells = row()
        .w_full()
        .gap(3.0)
        .center_y()
        .children(SHELLS.into_iter().map(|shell| {
            let available = capabilities.iter().any(|capability| {
                capability["id"].as_str() == Some(&format!("shell.{shell}"))
                    && flag(capability, "available")
            });
            let label = if shell == "system" {
                s.tr("系统默认")
            } else {
                shell.to_owned()
            };
            segment(t, label, step["shell"] == shell, move |s| {
                s.automation_draft["steps"][index]["shell"] = json!(shell);
            })
            .px(7.0)
            .py(7.0)
            .disabled(!available)
            .help(if available {
                String::new()
            } else {
                s.tr("不可用")
            })
        }));
    col()
        .w_full()
        .gap(10.0)
        .child(
            row()
                .gap(8.0)
                .w_full()
                .center_y()
                .child(
                    col()
                        .grow(1.0)
                        .min_w(0.0)
                        .gap(5.0)
                        .child(label_text("Shell", 12.0, 570.0, t.secondary))
                        .child(shells),
                )
                .child(
                    labeled_editor_field(s, t, index, "timeoutSeconds", "超时（秒）", false)
                        .w(94.0),
                ),
        )
        .child(labeled_editor_field(s, t, index, "script", "脚本", true))
        .child(row().child(variables_button(s, t, index, "script")))
        .child(
            row()
                .w_full()
                .gap(8.0)
                .items_end()
                .child(
                    labeled_editor_field(
                        s,
                        t,
                        index,
                        "workingDirectory",
                        "工作目录（可选）",
                        false,
                    )
                    .grow(1.0),
                )
                .child(button(t, s.tr("选择…"), Button::Secondary, move |s| {
                    s.call(
                        format!("automation-path:{}", step_key(index, "workingDirectory")),
                        "pick_automation_path",
                        json!({"directory":true}),
                    );
                })),
        )
        .child(
            row()
                .gap(7.0)
                .child(icon("Info", 16.0, t.muted, false))
                .child(
                    copy(
                        t,
                        s.tr("事件变量通过环境变量安全传入；不要把它们再次作为代码执行。"),
                    )
                    .min_w(0.0)
                    .grow(1.0),
                ),
        )
}

fn notification_fields(s: &State, t: Theme, index: usize, step: &Value) -> El {
    let connected = flag(step, "sendToConnectedDevices");
    col()
        .w_full()
        .gap(10.0)
        .child(labeled_editor_field(
            s,
            t,
            index,
            "title",
            "通知标题",
            false,
        ))
        .child(labeled_editor_field(s, t, index, "body", "通知内容", true))
        .child(
            row()
                .w_full()
                .gap(6.0)
                .center_y()
                .child(variables_button(s, t, index, "body"))
                .child(el().grow(1.0))
                .child(
                    row()
                        .gap(7.0)
                        .center_y()
                        .h(32.0)
                        .px(6.0)
                        .radius(7.0)
                        .hover(t.hover)
                        .role("checkbox")
                        .label(s.tr("同时通知已连接设备"))
                        .on_press(move |s: &mut State| {
                            s.automation_draft["steps"][index]["sendToConnectedDevices"] =
                                json!(!connected);
                        })
                        .child(
                            row()
                                .size(15.0, 15.0)
                                .radius(3.0)
                                .center_y()
                                .justify_center()
                                .border(1.0, if connected { t.accent } else { t.strong_border })
                                .fill(if connected { t.accent } else { t.raised })
                                .child(if connected {
                                    icon("Check", 11.0, rune::Color::WHITE, false)
                                } else {
                                    el()
                                }),
                        )
                        .child(copy(t, s.tr("同时通知已连接设备"))),
                ),
        )
}

fn step_card(s: &State, t: Theme, step: &Value, index: usize, count: usize) -> El {
    let kind = str_at(step, "type");
    let action_id = str_at(step, "actionId");
    let action = s.actions.iter().find(|action| action["id"] == action_id);
    let builtin = PRIVACY.iter().any(|(id, _)| *id == action_id);
    let title = if kind == "notification" {
        s.tr("显示通知")
    } else {
        step_label(s, step)
    };
    let label = numbered(s, "拖动动作 {index}，也可使用上移和下移按钮", index);
    let drag_label = title.clone();
    let width = 20.0;
    let drag_handle = row()
        .size(width, 34.0)
        .center_y()
        .justify_center()
        .radius(6.0)
        .focusable(true)
        .role("button")
        .key(format!("automation-step-drag-{index}"))
        .hover(t.hover)
        .label(label.clone())
        .help(label)
        .on_drag_payload(move |s: &State| {
            (index < list(&s.automation_draft["steps"]).len()).then(|| {
                rune::DragPayload::new(StepDrag {
                    definition_id: id(&s.automation_draft),
                    index,
                    count,
                })
            })
        })
        .drag_preview_label(drag_label)
        .on_payload_drag_start(|s: &mut State, _, _| s.store(DRAGGING, Value::Bool(true)))
        .on_payload_drag_end(|s: &mut State, _, _| {
            s.data.remove(DRAGGING);
        })
        .on_key(move |s: &mut State, key, tx| {
            let target = match key.key {
                Key::Up if index > 0 => index - 1,
                Key::Down if index + 1 < count => index + 1,
                _ => return false,
            };
            s.move_editor_step(index, target);
            tx.focus(format!("automation-step-drag-{target}"), false);
            true
        })
        .child(col().gap(3.0).children((0..3).map(|_| {
            row()
                .gap(3.0)
                .child(dot(t.muted).size(3.0, 3.0))
                .child(dot(t.muted).size(3.0, 3.0))
        })));
    let visual = match kind {
        "notification" => "Bell",
        "delay" => "Clock",
        "shell" => "Code",
        _ if builtin => "ShieldCheck",
        _ => "Lightning",
    };
    let title_block = if kind == "delay" {
        col()
            .min_w(0.0)
            .gap(3.0)
            .child(
                row()
                    .gap(6.0)
                    .center_y()
                    .child(strong(t, s.tr("等待")))
                    .child(
                        keyed_field(
                            s,
                            t,
                            step_key(index, "durationSeconds"),
                            s.tr("等待时长"),
                            false,
                        )
                        .w(56.0)
                        .h(28.0),
                    )
                    .child(copy(t, s.tr("秒"))),
            )
            .child(label_text(s.tr("最长 24 小时"), 11.0, 400.0, t.muted))
    } else {
        col()
            .min_w(0.0)
            .gap(3.0)
            .child(strong(t, title).max_lines(1).min_w(0.0))
            .child(if kind == "quickAction" {
                label_text(
                    s.tr(if builtin {
                        "ArcRelay 内置操作"
                    } else {
                        "来自快捷动作"
                    }),
                    11.0,
                    435.0,
                    t.muted,
                )
            } else {
                el()
            })
    };
    let can_edit = kind == "quickAction" && action.is_some() && !builtin;
    let mut controls = row().gap(2.0).center_y();
    if can_edit
        && [HOVERED, FOCUSED]
            .iter()
            .any(|key| s.datum(key).as_u64() == Some(index as u64))
    {
        let action_id = action_id.to_owned();
        controls = controls.child(
            icon_button(t, s.tr("编辑快捷动作"), "PencilSimple", move |s| {
                s.edit_automation_action(&action_id)
            })
            .size(28.0, 30.0)
            .px(0.0),
        );
    }
    let controls = controls
        .child(
            icon_button(
                t,
                numbered(s, "上移动作 {index}", index),
                "ArrowUp",
                move |s| s.move_editor_step(index, index.saturating_sub(1)),
            )
            .size(28.0, 30.0)
            .px(0.0)
            .disabled(index == 0),
        )
        .child(
            icon_button(
                t,
                numbered(s, "下移动作 {index}", index),
                "ArrowDown",
                move |s| s.move_editor_step(index, index + 1),
            )
            .size(28.0, 30.0)
            .px(0.0)
            .disabled(index + 1 == count),
        )
        .child(
            icon_button(
                t,
                numbered(s, "测试动作 {index}", index),
                "Play",
                move |s| s.begin_trial(Some(index), true),
            )
            .size(28.0, 30.0)
            .px(0.0),
        )
        .child(
            row()
                .size(28.0, 30.0)
                .center_y()
                .justify_center()
                .radius(6.0)
                .hover(t.danger.alpha(0.12))
                .jelly()
                .label(numbered(s, "删除动作 {index}", index))
                .role("button")
                .on_press(move |s: &mut State| s.delete_editor_step(index))
                .child(icon("Trash", 16.0, t.danger, false)),
        );
    let heading = row()
        .w_full()
        .gap(7.0)
        .center_y()
        .child(drag_handle)
        .child(
            row()
                .size(20.0, 23.0)
                .center_y()
                .justify_center()
                .child(label_text(
                    (index + 1).to_string(),
                    12.0,
                    620.0,
                    t.secondary,
                )),
        )
        .child(action_visual(t, action, visual, 34.0))
        .child(title_block.grow(1.0))
        .child(controls);
    let mut card = card(t)
        .key(format!("automation-step-card-{index}"))
        .w_full()
        .min_h(64.0)
        .justify_center()
        .padding(11.0)
        .gap(8.0)
        .on_payload_drop_as(move |s: &mut State, drag: &StepDrag, _, _| {
            if s.automation_draft["id"].as_str() == Some(drag.definition_id.as_str())
                && list(&s.automation_draft["steps"]).len() == drag.count
            {
                s.move_editor_step(drag.index, index);
            }
        })
        .child(heading);
    if can_edit {
        card = card
            .on_hover_change(move |s: &mut State, over, _| {
                if over {
                    s.store(HOVERED, json!(index));
                } else if s.datum(HOVERED).as_u64() == Some(index as u64) {
                    s.data.remove(HOVERED);
                }
            })
            .on_focus_within_change(move |s: &mut State, focused, _| {
                if focused {
                    s.store(FOCUSED, json!(index));
                } else if s.datum(FOCUSED).as_u64() == Some(index as u64) {
                    s.data.remove(FOCUSED);
                }
            });
    }
    let fields = match kind {
        "notification" => Some(notification_fields(s, t, index, step)),
        "shell" => Some(shell_fields(s, t, index, step)),
        _ => None,
    };
    if let Some(fields) = fields {
        card = card.child(col().w_full().pl(42.0).pr(4.0).pb(3.0).child(fields));
    }
    if s.datum(DRAGGING).as_bool().unwrap_or(false) {
        card = card.child(
            col()
                .absolute(0.0, 0.0)
                .w_full()
                .h_full()
                .justify_end()
                .child(
                    row()
                        .w_full()
                        .h(18.0)
                        .px(7.0)
                        .center_y()
                        .justify_center()
                        .radius(5.0)
                        .fill(t.accent_soft)
                        .child(label_text(s.tr("拖到这里排序"), 11.0, 510.0, t.accent_text)),
                ),
        );
    }
    card
}

pub(super) fn steps(s: &State, t: Theme) -> El {
    let draft = list(&s.automation_draft["steps"]);
    col()
        .w_full()
        .gap(13.0)
        .child(
            el().absolute(0.0, 0.0).size(1.0, 1.0).role("status").label(
                s.datum("automation-step-announcement")
                    .as_str()
                    .unwrap_or("")
                    .to_owned(),
            ),
        )
        .child(copy(
            t,
            s.tr("从上到下依次执行，某一步失败就停止。最多 64 个动作。"),
        ))
        .child(if draft.is_empty() {
            empty(
                t,
                "Play",
                s.tr("接下来，让它做什么？"),
                s.tr("使用已有快捷动作，或添加等待、通知和脚本。"),
            )
            .min_h(100.0)
        } else {
            col().w_full().gap(11.0).children(
                draft
                    .iter()
                    .enumerate()
                    .map(|(index, step)| step_card(s, t, step, index, draft.len())),
            )
        })
        .child(
            button_icon(t, s.tr("添加动作"), Button::Outline, "Plus", |_| {})
                .on_press(|s: &mut State, tx: &mut Tx| {
                    s.open_step_tool_panel("actions");
                    tx.focus(SEARCH, false);
                })
                .w_full()
                .h(40.0)
                .disabled(draft.len() >= MAX_STEPS),
        )
}

fn picker_row(
    s: &State,
    t: Theme,
    title: impl Into<String>,
    subtitle: impl Into<String>,
    visual: El,
    add: impl Fn(&mut State) + 'static,
) -> El {
    let title = title.into();
    let subtitle = subtitle.into();
    row()
        .w_full()
        .min_h(48.0)
        .px(7.0)
        .gap(8.0)
        .center_y()
        .radius(8.0)
        .hover(t.hover)
        .label(title.clone())
        .role("button")
        .on_press(add)
        .disabled(list(&s.automation_draft["steps"]).len() >= MAX_STEPS)
        .child(visual)
        .child(
            col()
                .min_w(0.0)
                .grow(1.0)
                .gap(2.0)
                .child(label_text(title, 13.0, 630.0, t.text).max_lines(1))
                .child(if subtitle.is_empty() {
                    el()
                } else {
                    label_text(subtitle, 11.0, 410.0, t.muted).max_lines(1)
                }),
        )
        .child(icon("Plus", 17.0, t.accent, false))
}

fn picker_actions(s: &State, t: Theme, panel: &Value) -> El {
    let common = panel["tab"] == "common";
    let query = s.field_text(SEARCH).trim().to_lowercase();
    let group = panel["group"].as_str();
    let mut content = col()
        .w_full()
        .gap(8.0)
        .child(search(s, t, SEARCH, "搜索动作"))
        .child(
            row()
                .gap(5.0)
                .child(segment(t, s.tr("我的快捷动作"), !common, |s| {
                    s.set_step_panel_option("tab", json!("mine"))
                }))
                .child(segment(t, s.tr("常用操作"), common, |s| {
                    s.set_step_panel_option("tab", json!("common"))
                })),
        );
    if common {
        let mut suggestions = col().w_full();
        if s.tr("暂停音乐").to_lowercase().contains(&query) || "暂停音乐".contains(&query) {
            suggestions = suggestions.child(picker_row(
                s,
                t,
                s.tr("暂停音乐"),
                "",
                action_visual(t, None, "Play", 34.0),
                State::add_playback_step,
            ));
        }
        for (id, name) in PRIVACY {
            let translated = s.tr(name);
            if translated.to_lowercase().contains(&query) || name.contains(&query) {
                suggestions = suggestions.child(picker_row(
                    s,
                    t,
                    translated,
                    "",
                    action_visual(t, None, "ShieldCheck", 34.0),
                    move |s| s.append_editor_step(json!({"type":"quickAction","actionId":id})),
                ));
            }
        }
        content = content.child(suggestions);
    } else {
        let groups = s
            .actions
            .iter()
            .map(|action| str_at(action, "group"))
            .collect::<BTreeSet<_>>();
        let groups_open = flag(panel, "groupsOpen");
        let group_title = group.map_or_else(
            || s.tr("全部分组"),
            |group| {
                if group.is_empty() {
                    s.tr("未分组")
                } else {
                    group.to_owned()
                }
            },
        );
        content = content.child(
            button_icon(t, group_title, Button::Secondary, "CaretDown", move |s| {
                s.set_step_panel_option("groupsOpen", json!(!groups_open));
            })
            .label(s.tr("动作分组")),
        );
        if groups_open {
            let choices = col()
                .w_full()
                .child(segment(t, s.tr("全部分组"), group.is_none(), |s| {
                    s.set_step_panel_option("group", Value::Null);
                    s.set_step_panel_option("groupsOpen", Value::Bool(false));
                }))
                .children(groups.iter().map(|&choice| {
                    let name = if choice.is_empty() {
                        s.tr("未分组")
                    } else {
                        choice.to_owned()
                    };
                    let choice = choice.to_owned();
                    segment(t, name, group == Some(choice.as_str()), move |s| {
                        s.set_step_panel_option("group", json!(choice));
                        s.set_step_panel_option("groupsOpen", Value::Bool(false));
                    })
                }));
            content = content.child(card(t).child(scroller(choices).max_h(128.0)));
        }
        let mut matches = s
            .actions
            .iter()
            .filter(|action| action_matches(s, action, group, &query))
            .peekable();
        if matches.peek().is_none() {
            content = content.child(copy(
                t,
                s.tr(if query.is_empty() {
                    "还没有快捷动作，可以在下方新建。"
                } else {
                    "没有匹配的动作，试试其他关键词。"
                }),
            ));
        } else {
            content = content.child(col().w_full().children(matches.map(|action| {
                let id = id(action);
                let group = str_at(action, "group");
                let subtitle = if group.is_empty() {
                    action_subtitle(s, action)
                } else {
                    group.to_owned()
                };
                picker_row(
                    s,
                    t,
                    str_at(action, "name"),
                    subtitle,
                    action_visual(t, Some(action), "Lightning", 34.0),
                    move |s| s.append_editor_step(json!({"type":"quickAction","actionId":id})),
                )
            })));
        }
    }
    let advanced = flag(panel, "advanced");
    content.child(line(t)).child(label_text(s.tr("流程辅助"),12.0,600.0,t.muted))
        .child(picker_row(s,t,s.tr("等待"),"",action_visual(t,None,"Clock",34.0),
            |s|s.append_editor_step(json!({"type":"delay","durationSeconds":2}))))
        .child(picker_row(s,t,s.tr("显示通知"),"",action_visual(t,None,"Bell",34.0),
            |s|s.append_editor_step(json!({"type":"notification","title":"","body":"","sendToConnectedDevices":false}))))
        .child(segment(t,s.tr("高级"),advanced,move|s|s.set_step_panel_option("advanced",Value::Bool(!advanced))))
        .child(if advanced {
            picker_row(s,t,s.tr("运行 Shell 脚本"),"",action_visual(t,None,"Code",34.0),|s|{
                s.append_editor_step(json!({"type":"shell","shell":"system","script":"","workingDirectory":null,"timeoutSeconds":300}));
            })
        } else {el()})
        .child(line(t))
        .child(button_icon(t,s.tr("新建快捷动作"),Button::Quiet,"Plus",|s|s.create_automation_action())
            .disabled(list(&s.automation_draft["steps"]).len()>=MAX_STEPS))
}

fn picker_variables(s: &State, t: Theme) -> El {
    let target = s.take_step_variable_target();
    let keys = variables(&s.automation_draft["trigger"]);
    let mut body = col()
        .w_full()
        .gap(9.0)
        .child(copy(t, s.tr("先将光标放在通知或脚本中，再点击变量插入。")));
    if let Some((index, field)) = target {
        let field = s.tr(match field {
            "script" => "脚本",
            "title" => "标题",
            _ => "正文",
        });
        body = body.child(
            row()
                .gap(7.0)
                .center_y()
                .child(icon("CheckCircle", 16.0, t.success, false))
                .child(copy(
                    t,
                    format!("{} {} · {field}", s.tr("插入到动作"), index + 1),
                )),
        );
    }
    if keys.is_empty() {
        body = body.child(copy(t, s.tr("当前触发类型没有可用事件变量。")));
    } else {
        body = body.child(col().w_full().children(keys.iter().map(|&(label, key)| {
            let label = s.tr(label);
            row()
                .w_full()
                .min_h(48.0)
                .px(6.0)
                .gap(6.0)
                .center_y()
                .radius(7.0)
                .hover(t.hover)
                .label(label.clone())
                .role("button")
                .disabled(target.is_none())
                .on_press(move |s: &mut State, tx: &mut Tx| {
                    if let Some((field, _)) = s.insert_step_variable(key) {
                        tx.focus(field, false);
                    }
                })
                .child(
                    col()
                        .min_w(0.0)
                        .grow(1.0)
                        .gap(2.0)
                        .child(strong(t, label))
                        .child(label_text(key, 11.0, 410.0, t.muted).wrap()),
                )
                .child(icon("Plus", 16.0, t.accent, false))
        })));
    }
    body.child(
        row()
            .gap(7.0)
            .px(8.0)
            .py(8.0)
            .radius(8.0)
            .fill(t.accent_soft)
            .child(icon("Info", 17.0, t.accent, false))
            .child(
                copy(
                    t,
                    s.tr("变量来自真实触发事件。切换触发类型后，保存时会校验已有引用。"),
                )
                .grow(1.0)
                .min_w(0.0),
            ),
    )
}

pub(super) fn tool_panel(s: &State, t: Theme) -> Option<El> {
    let panel = s.datum(PANEL);
    if panel["owner"] != s.automation_draft["id"] {
        return None;
    }
    let mode = str_at(panel, "mode");
    let (title, contents) = match mode {
        "actions" => ("添加动作", picker_actions(s, t, panel)),
        "variables" => ("事件变量", picker_variables(s, t)),
        _ => return None,
    };
    Some(
        col()
            .key("automation-step-tools")
            .w_full()
            .h_full()
            .min_h(0.0)
            .fill(t.raised)
            .child(
                row()
                    .w_full()
                    .px(13.0)
                    .h(55.0)
                    .gap(8.0)
                    .center_y()
                    .child(heading(t, s.tr(title), 17.0).grow(1.0))
                    .child(icon_button(t, s.tr("关闭动作侧栏"), "X", |s| {
                        s.close_step_tool_panel();
                    })),
            )
            .child(line(t))
            .child(
                scroller(col().w_full().padding(13.0).child(contents))
                    .key(format!("automation-step-tools-{mode}"))
                    .fold_in()
                    .grow(1.0),
            ),
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    fn fixture(entries: Value) -> State {
        let mut s = State {
            page: Page::Automations,
            ..Default::default()
        };
        s.store("settings", json!({"language":"zhCn","theme":"light"}));
        s.edit_automation(json!({
            "id":"editor-test","name":"Editor draft","revision":0,
            "trigger":{"type":"transfer","received":true,"deviceIds":[],"fileKinds":[]},
            "conditions":[],"steps":entries,
        }));
        s
    }

    fn surface(s: &State, _: &mut Cx<State>) -> El {
        let t = Theme::new(false, 900.0, 760.0);
        row()
            .w_full()
            .h_full()
            .gap(12.0)
            .padding(10.0)
            .child(scroller(steps(s, t)).grow(1.0))
            .child(tool_panel(s, t).unwrap_or_else(el).w(285.0))
    }

    fn runtime(s: State) -> rune::Runtime<State> {
        let mut rt = rune::Runtime::new(
            s,
            surface,
            (900.0, 760.0),
            rune::Env {
                scale: 1.0,
                system_dark: false,
            },
        );
        rt.frame(0.0);
        rt
    }

    #[test]
    fn variable_replaces_selection_and_reordering_preserves_uncommitted_fields() {
        let mut s = fixture(json!([
            {"type":"delay","durationSeconds":2},
            {"type":"notification","title":"你好 foo。","body":"Body","sendToConnectedDevices":false},
            {"type":"shell","shell":"system","script":"printf hello","timeoutSeconds":17,"workingDirectory":null}
        ]));
        let key = step_key(1, "title");
        s.fields.get_mut(&key).unwrap().set_selection(7, 10);
        s.set_step_variable_target(1, "title");
        let (field, caret) = s.insert_step_variable("event.device.name").unwrap();
        assert_eq!(field, key);
        assert_eq!(s.field_text(&key), "你好 {{ event.device.name }}。");
        assert_eq!(caret, "你好 {{ event.device.name }}".len());
        s.field(&step_key(2, "script"), "printf draft");
        s.move_editor_step(1, 0);
        assert_eq!(s.take_step_variable_target(), Some((0, "title")));
        assert_eq!(
            s.field_text(&step_key(0, "title")),
            "你好 {{ event.device.name }}。"
        );
        assert_eq!(s.field_text(&step_key(2, "script")), "printf draft");
        s.delete_editor_step(1);
        assert_eq!(s.field_text(&step_key(1, "script")), "printf draft");
        s.automation_draft["trigger"] = json!({"type":"manual"});
        assert!(s.insert_step_variable("event.device.name").is_none());
    }

    #[test]
    fn native_drag_reorders_steps_from_first_to_last() {
        let mut rt = runtime(fixture(json!([
            {"type":"delay","durationSeconds":2},
            {"type":"delay","durationSeconds":3},
            {"type":"delay","durationSeconds":4}
        ])));
        let (x, y) = rt.find("automation-step-drag-0").unwrap();
        let (tx, ty) = rt.find("automation-step-card-2").unwrap();
        rt.pointer_move(x, y);
        rt.pointer_down(x, y);
        rt.frame(0.016);
        rt.pointer_move(x + 8.0, y + 9.0);
        rt.frame(0.032);
        rt.pointer_move(tx, ty);
        rt.frame(0.048);
        rt.pointer_up(tx, ty);
        rt.frame(0.064);
        let order = list(&rt.state.automation_draft["steps"])
            .iter()
            .map(|step| num(step, "durationSeconds"))
            .collect::<Vec<_>>();
        assert_eq!(order, [3, 4, 2]);
    }

    #[test]
    fn picker_filters_quick_actions_and_opens_single_step_test() {
        let mut s = fixture(json!([]));
        s.actions = vec![
            json!({"id":"work","name":"Open notes","group":"Work","action_type":{"type":"OpenPath","path":"/tmp/meeting"}}),
            json!({"id":"other","name":"Open photos","group":"Personal","action_type":{"type":"OpenPath","path":"/tmp/photos"}}),
        ];
        let mut rt = runtime(s);
        rt.click_by_role("button", "添加动作");
        rt.key(KeyEvent {
            key: Key::Text("meeting".into()),
            mods: rune::Mods::default(),
        });
        rt.frame(0.05);
        assert!(rt.find_by_role("button", "Open photos").is_err());
        rt.click_by_role("button", "Open notes");
        assert_eq!(rt.state.automation_draft["steps"][0]["actionId"], "work");
        rt.click_by_role("button", "测试动作 1");
        assert_eq!(rt.state.modal, "automation-trial");
        assert_eq!(
            rt.state.datum("automation-trial")["definition"]["steps"][0]["actionId"],
            "work"
        );
    }
}
