use super::*;

const INITIAL: &str = "automation-editor-initial";
const SECTION: &str = "automation-section";
const ACTION: &str = "automation-action-editor";

impl State {
    fn editor_dirty(&self) -> bool {
        self.datum(INITIAL).is_null() || *self.datum(INITIAL) != self.editor_snapshot()
    }
    pub(super) fn init_editor(&mut self, existing: bool, section: u64) {
        self.close_step_tool_panel();
        self.data.remove(ACTION);
        self.data.remove("automation-preflight");
        self.data.remove("automation-issues");
        self.store(
            INITIAL,
            if existing {
                self.editor_snapshot()
            } else {
                Value::Null
            },
        );
        self.store(SECTION, json!(section));
    }
    pub(super) fn create_automation_action(&mut self) {
        self.edit_action(None);
        self.store(ACTION, json!({"id":self.action_draft["id"],"create":true}));
    }
    pub(super) fn edit_automation_action(&mut self, action_id: &str) {
        if let Some(action) = self.actions.iter().find(|v| v["id"] == action_id) {
            self.edit_action(Some(action.clone()));
            self.store(ACTION, json!({"id":action_id,"create":false}));
        }
    }
    pub(in crate::main_window) fn return_to_automation(&mut self, saved: bool) -> bool {
        let Some(action) = self.data.remove(ACTION) else {
            return false;
        };
        if self.page != Page::Automations {
            return false;
        }
        self.modal = "automation-editor";
        if saved && flag(&action, "create") {
            self.add_step(json!({"type":"quickAction","actionId":action["id"]}));
            self.close_step_tool_panel();
        }
        true
    }

    pub(super) fn saved_editor(&mut self, candidate: &Value, response: &Value) {
        self.selected_automation = id(candidate);
        let mut current = self.editor_snapshot();
        current["enabled"] = candidate["enabled"].clone();
        if current == *candidate {
            self.discard_editor(Page::Automations);
        } else {
            // An edit made during the IPC round trip belongs to the next revision.
            let mut saved = candidate.clone();
            for key in ["revision", "createdAt", "updatedAt"] {
                if let Some(value) = response.get(key) {
                    self.automation_draft[key] = value.clone();
                    saved[key] = value.clone();
                }
            }
            self.automation_draft["enabled"] = candidate["enabled"].clone();
            self.store(INITIAL, saved);
            self.modal = "automation-editor";
        }
    }

    fn discard_editor(&mut self, page: Page) {
        criteria::leave(self);
        self.complete_trial();
        self.close_step_tool_panel();
        for key in [
            ACTION,
            INITIAL,
            "automation-preflight",
            "automation-issues",
            "meeting-discovery",
        ] {
            self.data.remove(key);
        }
        self.automation_draft = Value::Null;
        self.dialog_value = Value::Null;
        self.modal = "";
        if page != Page::Automations {
            self.navigate(page);
        }
    }
    pub(in crate::main_window) fn request_automation_leave(&mut self, page: Page) {
        if !self.datum("automation-pending").is_null()
            || flag(self.datum("automation-trial"), "submitting")
        {
            self.inform(self.tr("正在处理，请稍候。"));
            return;
        }
        if self.editor_dirty() {
            self.ask(
                self.tr("放弃未保存的修改？"),
                self.tr("已经保存的自动化不受影响；测试不会保存你的编辑。"),
                move |s| s.discard_editor(page),
            );
        } else {
            self.discard_editor(page);
        }
    }
    pub(in crate::main_window) fn automation_back(&mut self) -> bool {
        if self.page != Page::Automations {
            return false;
        }
        if self.modal == "action-editor" && self.return_to_automation(false) {
            self.data.remove("action-pending");
            return true;
        }
        match self.modal {
            "automation-editor" => {
                if !criteria::escape(self) && !self.close_step_tool_panel() {
                    self.request_automation_leave(Page::Automations);
                }
            }
            "automation-check" => self.modal = "automation-editor",
            "automation-templates" => self.modal = "",
            "" if self.dialog_value["automationsPage"] == "activity" => history::go_back(self),
            _ => return false,
        }
        true
    }

    fn toggle_editor_section(&mut self, next: u64) {
        let previous = self.datum(SECTION).as_u64().unwrap_or(0);
        if previous == 1 {
            criteria::leave(self);
        }
        if previous == 3 {
            self.close_step_tool_panel();
        }
        self.sync_automation();
        self.store(SECTION, json!(if previous == next { 0 } else { next }));
    }

    #[cfg(all(test, feature = "headless"))]
    pub(crate) fn capture_rule_editor(&mut self, scene: &str) {
        let definition = self.datum("automations")[0].clone();
        assert!(definition.is_object());
        self.edit_automation(definition);
        match scene {
            "trigger" => self.toggle_editor_section(1),
            "conditions" => self.toggle_editor_section(2),
            "check" => self.check_automation(),
            _ => {}
        }
    }
}

fn back(s: &State, t: Theme, tail: &str) -> El {
    row()
        .center_y()
        .gap(9.0)
        .h(25.0)
        .role("button")
        .jelly()
        .label(s.tr("返回"))
        .on_press(|s: &mut State| {
            s.automation_back();
        })
        .child(icon("ArrowLeft", 17.0, t.secondary, false))
        .child(label_text(s.tr("自动化"), 14.0, 480.0, t.secondary))
        .child(label_text(tail, 14.0, 470.0, t.secondary).max_lines(1))
}

fn name_input(s: &State, t: Theme) -> El {
    let empty = TextEdit::new("");
    rune::text_input(
        s.fields.get("automation-name").unwrap_or(&empty),
        rune::tok::TextStyle::new(28.0, 650.0),
    )
    .key("automation-name")
    .label(s.tr("自动化名称"))
    .placeholder(s.tr("给自动化起个名字"), t.muted)
    .color(t.text)
    .h(45.0)
    .min_w(0.0)
    .grow(1.0)
    .single_line()
    .radius(7.0)
    .focus_border(t.accent)
    .on_edit(rune::edit_access(|s: &mut State| {
        s.fields
            .entry("automation-name".into())
            .or_insert_with(|| TextEdit::new(""))
    }))
}

fn conditions_label(s: &State, definition: &Value) -> String {
    list(&definition["conditions"])
        .iter()
        .map(|c| condition_label(s, c))
        .collect::<Vec<_>>()
        .join(" · ")
}
fn save_label(s: &State) -> String {
    s.tr(
        if list(s.datum("automations"))
            .iter()
            .any(|a| a["id"] == s.automation_draft["id"] && flag(a, "enabled"))
        {
            "保存"
        } else {
            "保存并启用"
        },
    )
}

fn footer(s: &State, t: Theme, check: bool) -> El {
    let busy = !s.datum("automation-pending").is_null();
    let disabled = busy
        || (check
            && !s
                .datum("automation-issues")
                .as_array()
                .is_some_and(Vec::is_empty));
    let left = if check {
        button_icon(
            t,
            s.tr("返回编辑"),
            Button::Secondary,
            "ArrowLeft",
            |s| s.modal = "automation-editor",
        )
        .h(44.0)
        .disabled(busy)
    } else {
        row()
            .gap(12.0)
            .center_y()
            .child(
                button_icon(t, s.tr("测试动作"), Button::Secondary, "Play", |s| {
                    s.begin_trial(None, true)
                })
                .h(44.0)
                .px(16.0)
                .disabled(busy || list(&s.automation_draft["steps"]).is_empty()),
            )
            .child(if t.narrow {
                el()
            } else {
                copy(t, s.tr("将实际执行动作"))
            })
    };
    col().w_full().shrink_by(0.0).child(line(t)).child(
        row()
            .w_full()
            .px(if t.narrow { 18.0 } else { 32.0 })
            .py(18.0)
            .center_y()
            .gap(12.0)
            .child(left)
            .child(el().grow(1.0))
            .child(
                button(t, s.tr("保存为停用"), Button::Secondary, |s| {
                    criteria::leave(s);
                    if s.modal == "automation-editor" {
                        s.sync_automation();
                    }
                    s.save_automation(false);
                })
                .h(44.0)
                .px(16.0)
                .disabled(busy),
            )
            .child(
                button(t, save_label(s), Button::Primary, move |s| {
                    if check {
                        s.save_automation(true);
                    } else {
                        criteria::leave(s);
                        s.check_automation();
                    }
                })
                .h(44.0)
                .px(16.0)
                .disabled(disabled),
            ),
    )
}

fn panel(s: &State, t: Theme, n: u64, title: &str, detail: String, expanded: bool) -> El {
    let header = row()
        .w_full()
        .min_h(75.0)
        .center_y()
        .px(18.0)
        .py(12.0)
        .gap(14.0)
        .role("button")
        .expanded(expanded)
        .label(s.tr(title))
        .hover(t.hover)
        .on_press(move |s: &mut State| s.toggle_editor_section(n))
        .child(
            row()
                .size(34.0, 34.0)
                .radius(17.0)
                .center()
                .fill(t.accent_soft)
                .child(label_text(n.to_string(), 18.0, 500.0, t.accent_text)),
        )
        .child(
            col()
                .min_w(0.0)
                .grow(1.0)
                .gap(4.0)
                .child(
                    row()
                        .center_y()
                        .gap(9.0)
                        .child(label_text(s.tr(title), 16.0, 620.0, t.text))
                        .child(if n == 2 {
                            label_text(s.tr("可选"), 11.0, 420.0, t.muted)
                        } else {
                            el()
                        }),
                )
                .child(label_text(detail, 14.0, 400.0, t.secondary).wrap()),
        )
        .child(if n == 3 {
            el()
        } else {
            label_text(
                s.tr(if n == 1 { "更改" } else { "编辑" }),
                12.,
                400.,
                t.secondary,
            )
        })
        .child(
            icon("CaretDown", 18.0, t.secondary, false)
                .rotate(if expanded { std::f32::consts::PI } else { 0. })
                .rotate_motion(rune::Curve::tween(0.16, rune::Easing::EASE_OUT)),
        );
    let mut group = card(t).w_full().radius(10.0).child(header);
    if expanded {
        let inner = match n {
            1 => criteria::trigger(s, t),
            2 => criteria::conditions(s, t),
            _ => steps::steps(s, t).pt(11.0),
        };
        let mut content = col().w_full().px(18.0).pb(18.0).gap(17.0).child(inner);
        if n != 3 {
            content = content.child(
                row().child(
                    button_icon(
                        t,
                        s.tr(if n == 1 {
                            "继续：附加条件"
                        } else {
                            "继续：添加动作"
                        }),
                        Button::Primary,
                        "CaretRight",
                        move |s| s.toggle_editor_section(n + 1),
                    )
                    .h(44.0),
                ),
            );
        }
        group = group.child(content.key(format!("automation-section-{n}")).fold_in());
    }
    group
}

pub(super) fn edit(s: &State, t: Theme) -> El {
    let current = s.datum(SECTION).as_u64().unwrap_or(3);
    let draft = s.editor_snapshot();
    let conditions = conditions_label(s, &draft);
    let n = list(&draft["steps"]).len();
    let steps_summary = if n == 0 {
        s.tr("添加你常用的快捷动作")
    } else {
        s.tr("{count} 个动作，按顺序执行")
            .replace("{count}", &n.to_string())
    };
    let body = col()
        .w_full()
        .gap(16.0)
        .pb(24.0)
        .child(row().child(back(s, t, &s.tr("/ 编辑"))))
        .child(
            row()
                .gap(14.0)
                .w_full()
                .center_y()
                .child(name_input(s, t))
                .pb(5.0)
                .child(
                    row()
                        .px(8.)
                        .py(3.)
                        .radius(4.)
                        .fill(t.sunken)
                        .child(label_text(
                            s.tr(if *s.datum(INITIAL) != draft {
                                "未保存"
                            } else {
                                "已保存"
                            }),
                            11.,
                            400.,
                            t.secondary,
                        )),
                ),
        )
        .child(panel(
            s,
            t,
            1,
            "当……时",
            trigger_label(s, &draft["trigger"]),
            current == 1,
        ))
        .child(panel(
            s,
            t,
            2,
            "仅当……",
            if conditions.is_empty() {
                s.tr("没有附加条件，触发后即可运行")
            } else {
                conditions
            },
            current == 2,
        ))
        .child(panel(s, t, 3, "执行以下操作", steps_summary, current == 3))
        .child(
            row()
                .gap(8.0)
                .center_y()
                .child(icon("ShieldCheck", 17.0, t.secondary, false))
                .child(
                    copy(
                        t,
                        s.tr("本机运行。保存不会执行动作；危险动作始终需要确认。"),
                    )
                    .grow(1.0),
                ),
        );
    let tool = (current == 3).then(|| steps::tool_panel(s, t)).flatten();
    let mut main = row()
        .min_h(0.0)
        .grow(1.0)
        .gap(16.0)
        .px(if t.narrow { 18.0 } else { 34.0 })
        .pt(30.0)
        .child(
            scroller(body)
                .key("automation-editor-scroll")
                .grow(1.0)
                .min_w(0.0),
        );
    if let Some(tool) = tool {
        main = main.child(
            col()
                .w(if t.narrow { 242.0 } else { 300.0 })
                .h_full()
                .child(tool),
        );
    }
    col()
        .key("automation-editor")
        .fold_in()
        .min_h(0.0)
        .child(main)
        .child(footer(s, t, false))
}

pub(super) fn templates(s: &State, t: Theme) -> El {
    scroller(
        col()
            .w_full()
            .padding(32.0)
            .gap(24.0)
            .child(row().child(back(s, t, "")))
            .child(header(
                t,
                s.tr("从一个小场景开始"),
                s.tr("模板只是起点，每一个步骤都可以修改。"),
                button_icon(t, s.tr("从空白创建"), Button::Primary, "Plus", |s| {
                    s.new_automation("application", "")
                })
                .h(44.0),
            ))
            .child(template_tiles(s, t)),
    )
}
fn repair(s: &mut State, remedy: &str, step: bool) {
    match remedy {
        "inputPermission" => s.retrieve("open_input_permission_settings"),
        "screenPermission" => s.retrieve("open_automation_screen_permission"),
        "devices" => {
            s.settings_tab = "connection";
            s.request_automation_leave(Page::Settings);
        }
        _ => {
            s.modal = "automation-editor";
            s.store(
                SECTION,
                json!(if step || remedy == "actions" { 3 } else { 1 }),
            );
            if remedy == "actions" {
                s.open_step_tool_panel("actions");
            }
        }
    }
}

pub(super) fn check(s: &State, t: Theme) -> El {
    let draft = &s.automation_draft;
    let issues = s.datum("automation-issues");
    let ready = issues.is_array() && list(issues).is_empty();
    let busy = !s.datum("automation-pending").is_null();
    let title = str_at(draft, "name");
    let breadcrumb = format!("/ {title} {}", s.tr("/ 启用检查"));
    let mut plan = card(t)
        .radius(10.)
        .fill(t.surface)
        .border(1.0, t.accent.alpha(0.3))
        .gap(23.)
        .padding(24.);
    for (symbol, text, value) in [
        ("Lightning", "触发器", trigger_label(s, &draft["trigger"])),
        ("Funnel", "仅当", conditions_label(s, draft)),
        ("Play", "执行", dashboard::summary(s, draft)),
    ] {
        if !value.is_empty() {
            plan = plan.child(
                row()
                    .w_full()
                    .gap(8.0)
                    .child(icon(symbol, 18.0, t.accent, false))
                    .child(label_text(s.tr(text), 14., 400., t.secondary))
                    .child(
                        label_text(value, 15.0, 590.0, t.text)
                            .grow(1.0)
                            .min_w(0.0)
                            .wrap(),
                    ),
            );
        }
    }
    let summary = card(t)
        .radius(10.)
        .padding(24.)
        .gap(18.)
        .child(
            row()
                .center_y()
                .child(heading(t, title, 20.).grow(1.).min_w(0.).wrap())
                .child(
                    row()
                        .h(42.)
                        .center_y()
                        .role("button")
                        .label(s.tr("编辑"))
                        .on_press(|s: &mut State| s.modal = "automation-editor")
                        .child(label_text(s.tr("编辑"), 15., 450., t.accent_text))
                        .disabled(busy),
                ),
        )
        .child(plan);
    let mut modes = card(t).radius(10.);
    for (key, label, help) in [
        ("automatic", "自动运行", "满足条件时，自动执行动作。"),
        ("askBeforeRun", "运行前询问", "满足条件时，先询问是否执行。"),
    ] {
        let selected = draft["runMode"] == key;
        if key == "askBeforeRun" {
            modes = modes.child(line(t));
        }
        if key == "askBeforeRun" {
            modes = modes.child(line(t));
        }
        modes = modes.child(
            row()
                .w_full()
                .padding(20.0)
                .gap(12.0)
                .hover(t.hover)
                .role("radio")
                .label(s.tr(label))
                .checked(selected)
                .disabled(busy)
                .on_press(move |s: &mut State| s.automation_draft["runMode"] = json!(key))
                .child(
                    el().size(17.0, 17.0)
                        .radius(8.5)
                        .center()
                        .border(1.0, if selected { t.accent } else { t.strong_border })
                        .child(if selected {
                            dot(t.accent)
                                .key("automation-run-mode")
                                .matched("automation-run-mode")
                                .matched_in_place()
                                .matched_motion(rune::Spring::new(0.22, 0.10))
                        } else {
                            el()
                        }),
                )
                .child(
                    col()
                        .grow(1.0)
                        .min_w(0.0)
                        .gap(5.0)
                        .child(strong(t, s.tr(label)))
                        .child(copy(t, s.tr(help))),
                ),
        );
    }
    let left = col()
        .w(0.)
        .min_w(0.)
        .grow(1.24)
        .gap(20.)
        .child(summary)
        .child(col().pt(13.).child(strong(t, s.tr("运行方式"))))
        .child(modes)
        .child(copy(t, s.tr("危险动作始终需要确认，自动运行也不能跳过。")));
    let mut right = card(t)
        .radius(10.)
        .w(0.)
        .min_w(0.)
        .grow(1.)
        .padding(24.)
        .gap(20.)
        .child(heading(t, s.tr("启用检查"), 20.));
    if ready {
        right = right
            .child(line(t))
            .child(
                row()
                    .center_y()
                    .pb(10.)
                    .gap(12.)
                    .child(crate::motion::sparkle(
                        icon("CheckCircle", 22., t.success, true),
                        22.,
                        t.success,
                    ))
                    .child(
                        label_text(s.tr("当前配置与所需能力检查通过"), 15., 550., t.success)
                            .grow(1.)
                            .wrap(),
                    ),
            )
            .child(copy(
                t,
                s.tr("全局快捷键将在保存时进行最终占用检查。环境或权限变化会在运行前再次验证。"),
            ));
    }
    for issue in list(issues) {
        let remedy = str_at(issue, "remedy").to_owned();
        let index = issue["stepIndex"].as_u64();
        let caption = match remedy.as_str() {
            "inputPermission" | "screenPermission" => "打开系统设置",
            "devices" => "设备与连接",
            _ => "修改配置",
        };
        right = right.child(
            row()
                .gap(8.)
                .child(icon("WarningCircle", 20., t.danger, false))
                .child(strong(t, str_at(issue, "message")).grow(1.).wrap()),
        );
        if let Some(i) = index
            && let Some(step) = list(&draft["steps"]).get(i as usize)
        {
            right = right.child(copy(
                t,
                format!("{} {} · {}", s.tr("动作"), i + 1, step_label(s, step)),
            ));
        }
        right = right.child(
            row().child(
                button(t, s.tr(caption), Button::Secondary, move |s| {
                    repair(s, &remedy, index.is_some())
                })
                .disabled(busy),
            ),
        );
    }
    right = right.child(
        row().child(
            row()
                .h(40.)
                .center_y()
                .role("button")
                .label(s.tr("重新检查"))
                .on_press(State::check_automation)
                .disabled(busy)
                .child(label_text(s.tr("重新检查"), 15., 450., t.accent_text)),
        ),
    );
    let heading = if ready {
        "准备好了，让它自动完成"
    } else if issues.is_array() {
        "启用前，还有一些事项需要处理"
    } else {
        "检查中…"
    };
    let caption = if ready {
        "核对规则和运行方式，确认后保存并启用。"
    } else {
        "你的配置仍保留在这里，修复后再检查一次。"
    };
    let content = col()
        .w_full()
        .padding(32.0)
        .gap(26.0)
        .child(row().child(back(s, t, &breadcrumb)))
        .child(
            col()
                .gap(10.)
                .pb(6.)
                .child(super::heading(t, s.tr(heading), 28.))
                .child(label_text(s.tr(caption), 15., 400., t.secondary).wrap()),
        )
        .child(
            row()
                .w_full()
                .items_start()
                .gap(30.0)
                .child(left)
                .child(right),
        );
    col()
        .min_h(0.)
        .child(scroller(content).grow(1.))
        .child(footer(s, t, true))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::protocol::Request;
    use std::sync::mpsc::{Receiver, channel};

    fn setup() -> (State, Receiver<Request>) {
        let (tx, rx) = channel();
        let mut s = State {
            page: Page::Automations,
            open: true,
            host: Host {
                requests: Some(tx),
                label: "main".to_owned(),
                ..Default::default()
            },
            ..Default::default()
        };
        let rule = json!({"id":"rule","name":"At work","enabled":true,"revision":3,"trigger":{"type":"manual"},"runMode":"automatic",
            "conditions":[],"steps":[{"type":"notification","title":"hello","body":"initial","sendToConnectedDevices":false}]});
        s.store("automations", json!([rule]));
        s.edit_automation(rule);
        (s, rx)
    }

    #[test]
    fn closing_an_unchanged_rule_is_immediate_but_edits_need_confirmation() {
        let (mut s, _rx) = setup();
        assert!(!s.editor_dirty());
        assert!(s.automation_back());
        assert!(s.modal.is_empty() && s.confirm.is_none());
        let (mut s, _rx) = setup();
        s.field(&step_key(0, "body"), "updated");
        assert!(s.editor_dirty());
        s.navigate(Page::Files);
        assert_eq!(s.page, Page::Automations);
        assert!(s.confirm.take().is_some());
        assert_eq!(s.field_text(&step_key(0, "body")), "updated");
        s.navigate(Page::Settings);
        let discard = s.confirm.take().unwrap();
        (discard.action)(&mut s);
        assert_eq!(s.page, Page::Settings);
        assert!(s.automation_draft.is_null());
    }

    #[test]
    fn leaving_a_trial_discards_its_origin_before_navigating() {
        let (mut s, _rx) = setup();
        s.begin_trial(None, true);
        s.navigate(Page::Settings);
        assert_eq!(s.page, Page::Settings);
        assert!(s.datum("automation-trial").is_null());
    }

    #[test]
    fn nested_action_editor_inserts_a_new_reference_only_on_success() {
        let (mut s, _rx) = setup();
        s.field(&step_key(0, "body"), "in progress");
        s.create_automation_action();
        assert_eq!(s.modal, "action-editor");
        assert!(s.automation_back());
        assert_eq!(s.modal, "automation-editor");
        assert_eq!(list(&s.automation_draft["steps"]).len(), 1);
        s.create_automation_action();
        let id = id(&s.action_draft);
        s.reply(
            "refresh-actions".into(),
            Ok(json!({"revision":5,"actions":[s.action_draft]})),
        );
        assert_eq!(s.modal, "automation-editor");
        assert_eq!(s.automation_draft["steps"][0]["body"], "in progress");
        assert_eq!(
            s.automation_draft["steps"][1],
            json!({"type":"quickAction","actionId":id})
        );
        s.edit_automation_action(&id);
        assert!(s.return_to_automation(true));
        assert_eq!(list(&s.automation_draft["steps"]).len(), 2);
    }

    #[test]
    fn save_response_keeps_edits_made_while_the_host_was_busy() {
        let (mut s, rx) = setup();
        s.save_automation(false);
        let Request::Call { tag, .. } = rx.try_recv().unwrap() else {
            panic!("missing save")
        };
        s.field("automation-name", "Next change");
        s.reply(tag, Ok(json!({"revision":4})));
        assert_eq!(s.modal, "automation-editor");
        assert_eq!(s.automation_draft["revision"], 4);
        assert_eq!(s.field_text("automation-name"), "Next change");
        assert!(s.editor_dirty());
    }

    #[test]
    fn pending_navigation_opens_only_the_confirmed_file_peer() {
        let (mut s, _rx) = setup();
        s.field("automation-name", "Draft");
        s.destination(&json!("files:ignored"));
        assert!(s.file_peer.is_empty());
        s.confirm = None;
        s.destination(&json!({"page":"files","peerId":"chosen"}));
        let discard = s.confirm.take().unwrap();
        (discard.action)(&mut s);
        assert_eq!(s.page, Page::Files);
        assert_eq!(s.file_peer, "chosen");
    }

    #[test]
    fn save_paused_retains_new_field_contents_and_never_runs_a_rule() {
        let (mut s, rx) = setup();
        s.field("automation-name", "Updated");
        s.sync_automation();
        s.save_automation(false);
        let Request::Call {
            command, tag, args, ..
        } = rx.try_recv().unwrap()
        else {
            panic!("missing save")
        };
        assert_eq!(command, "save_automation");
        assert_eq!(args["definition"]["name"], "Updated");
        assert_eq!(args["definition"]["enabled"], false);
        assert!(rx.try_recv().is_err());
        s.reply(tag, Ok(args["definition"].clone()));
        assert!(s.modal.is_empty());
        assert_eq!(s.selected_automation, "rule");
    }
}
