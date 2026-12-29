use super::*;

pub(super) fn summary(s: &State, rule: &Value) -> String {
    list(&rule["steps"])
        .iter()
        .map(|step| step_label(s, step))
        .collect::<Vec<_>>()
        .join(" → ")
}

fn needs_attention(s: &State, index: usize, rule: &Value) -> bool {
    !list(&s.datum("automation-list-issues")[index]).is_empty()
        || list(s.datum("activities"))
            .iter()
            .any(|a| a["automationId"] == rule["id"] && a["status"] == "awaitingConfirmation")
}

fn visible(s: &State, index: usize, rule: &Value, query: &str) -> bool {
    let included = match s.datum("automation-filter").as_str() {
        Some("enabled") => flag(rule, "enabled"),
        Some("paused") => !flag(rule, "enabled"),
        Some("attention") => needs_attention(s, index, rule),
        _ => true,
    };
    included
        && (query.is_empty()
            || [
                str_at(rule, "name").to_owned(),
                trigger_label(s, &rule["trigger"]),
                summary(s, rule),
            ]
            .iter()
            .any(|text| text.to_lowercase().contains(query)))
}

fn filters(s: &State, t: Theme) -> El {
    let source = list(s.datum("automations"));
    let enabled = source.iter().filter(|r| flag(r, "enabled")).count();
    let current = s.datum("automation-filter").as_str().unwrap_or("all");
    let mut bar = row()
        .center_y()
        .gap(if t.narrow { 6.0 } else { 14.0 })
        .child(
            row()
                .grow(1.0)
                .min_w(0.0)
                .gap(9.0)
                .center_y()
                .h(42.0)
                .px(12.0)
                .radius(8.0)
                .border(1.0, t.strong_border)
                .child(icon("MagnifyingGlass", 17.0, t.secondary, false))
                .child(
                    field(s, t, "automation-search", s.tr("搜索名称或动作"), false)
                        .grow(1.0)
                        .px(0.0)
                        .border(0.0, t.surface),
                ),
        );
    for (key, label, n) in [
        ("all", "全部", source.len()),
        ("enabled", "已启用", enabled),
        ("paused", "已停用", source.len() - enabled),
    ] {
        let selected = current == key;
        let title = format!("{} {n}", s.tr(label));
        bar = bar.child(
            col()
                .role("button")
                .label(title.clone())
                .h(48.0)
                .justify_end()
                .gap(14.0)
                .on_press(move |s: &mut State| s.store("automation-filter", json!(key)))
                .child(label_text(
                    title,
                    13.0,
                    490.0,
                    if selected { t.accent_text } else { t.secondary },
                ))
                .child(
                    el().h(2.0)
                        .w_full()
                        .fill(if selected { t.accent } else { t.surface }),
                ),
        );
    }
    bar.child(
        icon_button(t, s.tr("需要处理"), "WarningCircle", move |s| {
            let value = if s.datum("automation-filter") == "attention" {
                "all"
            } else {
                "attention"
            };
            s.store("automation-filter", json!(value))
        })
        .px(2.0)
        .fill(if current == "attention" {
            t.accent_soft
        } else {
            t.surface
        }),
    )
}

fn row_menu(s: &State, t: Theme, rule: &Value) -> El {
    let edit = rule.clone();
    let key = id(rule);
    let remove = rule.clone();
    row()
        .w_full()
        .justify_end()
        .gap(6.0)
        .pb(8.0)
        .child(button_icon(
            t,
            s.tr("编辑"),
            Button::Quiet,
            "PencilSimple",
            move |s| {
                s.data.remove("automation-menu");
                s.edit_automation(edit.clone());
            },
        ))
        .child(button_icon(
            t,
            s.tr("查看活动"),
            Button::Quiet,
            "ClockCounterClockwise",
            move |s| s.open_history(&key, ""),
        ))
        .child(button_icon(
            t,
            s.tr("删除…"),
            Button::Danger,
            "Trash",
            move |s| {
                s.data.remove("automation-menu");
                let key = id(&remove);
                s.ask(
                    s.tr("删除“{name}”？")
                        .replace("{name}", str_at(&remove, "name")),
                    s.tr("已开始的运行与活动记录会保留，删除不会停止正在运行的动作。"),
                    move |s| {
                        s.call(
                            "refresh-automations",
                            "delete_automation",
                            json!({"automationId":key}),
                        )
                    },
                )
            },
        ))
}

fn rule_row(s: &State, t: Theme, rule: &Value, current: bool, index: usize) -> El {
    let enabled = flag(rule, "enabled");
    let select = id(rule);
    let menu = select.clone();
    let open = s.datum("automation-menu") == select.as_str();
    let toggle = rule.clone();
    let title = str_at(rule, "name").to_owned();
    let trigger = &rule["trigger"];
    let (symbol, hue) = match str_at(trigger, "type") {
        "application" => ("VideoCamera", t.accent),
        "schedule" => ("Briefcase", t.success),
        "transfer" => ("FileArrowDown", rune::hex("#d67800").unwrap()),
        _ => ("Lightning", t.accent),
    };
    let label = format!("{} → {}", trigger_label(s, trigger), summary(s, rule));
    let mut item = col()
        .key(format!("automation-rule-{select}"))
        .w_full()
        .radius(10.0)
        .fill(if current { t.selected_row } else { t.surface })
        .tint_motion()
        .border(
            1.0,
            if current {
                t.accent.alpha(0.35)
            } else {
                t.surface
            },
        )
        .child(
            row()
                .center_y()
                .min_h(92.0)
                .px(9.0)
                .gap(8.0)
                .child(
                    row()
                        .grow(1.0)
                        .min_w(0.0)
                        .center_y()
                        .gap(12.0)
                        .py(12.0)
                        .role("button")
                        .label(title.clone())
                        .on_press(move |s: &mut State| {
                            s.selected_automation.clone_from(&select);
                            s.data.remove("automation-menu");
                        })
                        .child(
                            row()
                                .size(46.0, 46.0)
                                .shrink_by(0.0)
                                .radius(11.0)
                                .center_y()
                                .justify_center()
                                .fill(hue.alpha(0.10))
                                .child(icon(symbol, 24.0, hue, false)),
                        )
                        .child(
                            col()
                                .min_w(0.0)
                                .grow(1.0)
                                .gap(8.0)
                                .child(label_text(title, 18.0, 650.0, t.text).wrap())
                                .child(label_text(label, 14.0, 410.0, t.secondary).wrap()),
                        ),
                )
                .child(
                    switch(t, s.tr("启用"), enabled, move |s| {
                        s.toggle_automation(&toggle)
                    })
                    .disabled(!s.datum("automation-pending").is_null()),
                )
                .child(label_text(
                    s.tr(if enabled { "启用" } else { "停用" }),
                    12.0,
                    500.0,
                    t.text,
                ))
                .child(
                    icon_button(t, s.tr("更多"), "DotsThree", move |s| {
                        if open {
                            s.data.remove("automation-menu");
                        } else {
                            s.store("automation-menu", json!(menu));
                        }
                    })
                    .px(3.0),
                ),
        );
    if open {
        item = item.child(row_menu(s, t, rule).key("automation-rule-menu").fold_in());
    }
    if let Some(issue) = list(&s.datum("automation-list-issues")[index]).first() {
        let rule = rule.clone();
        let issues = s.datum("automation-list-issues")[index].clone();
        item = item.child(button_icon(
            t,
            format!("{} {}", s.tr("需要处理 ·"), str_at(issue, "message")),
            Button::Danger,
            "WarningCircle",
            move |s| {
                s.edit_automation(rule.clone());
                s.store("automation-issues", issues.clone());
                s.modal = "automation-check";
            },
        ));
    }
    item
}

fn details(s: &State, t: Theme, rule: &Value) -> El {
    let trigger = &rule["trigger"];
    let enabled = flag(rule, "enabled");
    let tone = if enabled { t.success } else { t.secondary };
    let mut plan = card(t)
        .fill(t.selected_row)
        .border(1.0, t.accent.alpha(0.35))
        .padding(16.0)
        .gap(19.0);
    let conditions = list(&rule["conditions"])
        .iter()
        .map(|v| condition_label(s, v))
        .collect::<Vec<_>>()
        .join(" · ");
    for (name, label, detail) in [
        ("Lightning", "触发器", trigger_label(s, trigger)),
        ("Funnel", "仅当", conditions),
        ("Play", "执行", summary(s, rule)),
    ] {
        if !detail.is_empty() {
            plan = plan.child(
                row()
                    .w_full()
                    .gap(8.0)
                    .child(icon(name, 18.0, t.accent, false))
                    .child(label_text(s.tr(label), 14.0, 440.0, t.secondary))
                    .child(
                        label_text(detail, 15.0, 510.0, t.accent_text)
                            .min_w(0.0)
                            .grow(1.0)
                            .wrap(),
                    ),
            );
        }
    }
    let edit = rule.clone();
    let trial = rule.clone();
    let mut buttons = row()
        .gap(10.0)
        .child(
            button_icon(
                t,
                s.tr("编辑"),
                Button::Secondary,
                "PencilSimple",
                move |s| s.edit_automation(edit.clone()),
            )
            .h(44.0),
        )
        .child(
            button_icon(
                t,
                s.tr("测试动作"),
                Button::Secondary,
                "Play",
                move |s| {
                    s.edit_automation(trial.clone());
                    s.begin_trial(None, false);
                },
            )
            .h(44.0),
        );
    let mut body = col()
        .w_full()
        .gap(19.0)
        .pt(32.0)
        .pb(20.0)
        .child(heading(t, str_at(rule, "name"), 20.0).wrap())
        .child(row().center_y().gap(7.0).child(dot(tone)).child(label_text(
            s.tr(if enabled {
                "已启用 · 等待触发"
            } else {
                "已停用"
            }),
            13.0,
            520.0,
            tone,
        )))
        .child(plan);
    if matches!(str_at(trigger, "type"), "manual" | "hotkey") {
        let key = id(rule);
        body = body.child(buttons);
        buttons = row().child(button_icon(
            t,
            s.tr("立即运行"),
            Button::Primary,
            "Play",
            move |s| {
                s.call(
                    "automation-run",
                    "run_automation",
                    json!({"automationId":key}),
                );
            },
        ));
    }
    body = body
        .child(buttons)
        .child(col().pt(14.0).child(strong(t, s.tr("最近运行"))));
    if let Some(latest) = list(s.datum("activities"))
        .iter()
        .find(|a| a["automationId"] == rule["id"])
    {
        let status = s.tr(match str_at(latest, "status") {
            "awaitingConfirmation" => "等待确认",
            "succeeded" => "成功",
            "failed" => "失败",
            "canceled" => "已取消",
            "interrupted" => "已中断",
            "running" => "运行中",
            "queued" => "排队中",
            "skipped" => "已跳过",
            other => other,
        });
        let stamp = chrono::DateTime::parse_from_rfc3339(str_at(latest, "createdAt"))
            .map(|v| {
                v.with_timezone(&chrono::Local)
                    .format("%m/%d %H:%M")
                    .to_string()
            })
            .unwrap_or_default();
        let key = id(rule);
        let activity = id(latest);
        body = body.child(
            row()
                .role("button")
                .label(s.tr("查看活动"))
                .center_y()
                .gap(8.0)
                .on_press(move |s: &mut State| s.open_history(&key, &activity))
                .child(copy(t, format!("{stamp} · {status}")))
                .child(icon("CaretRight", 16.0, t.secondary, false)),
        );
        if let Some(reason) = latest["reason"].as_str() {
            body = body.child(copy(t, reason));
        }
    } else {
        body = body.child(copy(t, s.tr("暂无活动记录")));
    }
    body.child(copy(
        t,
        s.tr("停用不等于停止运行。同一条自动化同时只运行一个实例。"),
    ))
}

pub(super) fn dashboard(s: &State, t: Theme) -> El {
    let query = s.field_text("automation-search").trim().to_lowercase();
    let source = list(s.datum("automations"));
    let shown = source
        .iter()
        .enumerate()
        .filter(|(i, rule)| visible(s, *i, rule, &query))
        .collect::<Vec<_>>();
    let selected = shown
        .iter()
        .find(|(_, r)| r["id"] == s.selected_automation)
        .or_else(|| shown.first())
        .map(|(_, r)| *r);
    let mut rows = col().w_full().pb(24.0);
    for (index, rule) in shown {
        let current = selected.is_some_and(|v| v["id"] == rule["id"]);
        rows = rows
            .child(rule_row(s, t, rule, current, index))
            .child(line(t));
    }
    if selected.is_none() {
        rows = rows
            .child(empty(
                t,
                "MagnifyingGlass",
                s.tr("没有找到匹配的自动化"),
                s.tr("试试其他关键词或筛选条件。"),
            ))
            .child(button(t, s.tr("清除筛选"), Button::Secondary, |s| {
                s.data.remove("automation-filter");
                s.field("automation-search", "");
            }));
    }
    let mut layout = row().min_h(0.0).grow(1.0).gap(16.0).child(
        col()
            .grow(1.0)
            .min_w(0.0)
            .gap(14.0)
            .child(filters(s, t))
            .child(scroller(rows).grow(1.0)),
    );
    if let Some(rule) = selected {
        layout = layout.child(el().w(1.0).h_full().fill(t.border)).child(
            col().w(if t.narrow { 225.0 } else { 252.0 }).child(
                scroller(details(s, t, rule))
                    .key(format!("automation-rule-details-{}", str_at(rule, "id")))
                    .fold_in()
                    .grow(1.0),
            ),
        );
    }
    layout
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::protocol::Request;
    use std::sync::mpsc::{Receiver, channel};

    fn setup() -> (State, Receiver<Request>, Value) {
        let (tx, rx) = channel();
        let mut state = State {
            page: Page::Automations,
            open: true,
            host: Host {
                requests: Some(tx),
                label: "main".into(),
                ..Default::default()
            },
            ..Default::default()
        };
        let rule = json!({"id":"alpha","name":"Desk","enabled":false,"revision":1,"trigger":{"type":"manual"},"steps":[{"type":"notification","title":"Welcome"}],"conditions":[]});
        state.store("automations", json!([rule]));
        (state, rx, rule)
    }
    fn read(rx: &Receiver<Request>, expected: &str) -> (String, Value) {
        let Request::Call {
            command, tag, args, ..
        } = rx.try_recv().unwrap()
        else {
            panic!("not a command")
        };
        assert_eq!(command, expected);
        (tag, args)
    }

    #[test]
    fn enabling_an_automation_requires_a_current_successful_preflight() {
        let (mut s, rx, rule) = setup();
        s.toggle_automation(&rule);
        s.toggle_automation(&rule);
        let (tag, args) = read(&rx, "check_automation");
        assert_eq!(args["definition"]["enabled"], true);
        assert!(rx.try_recv().is_err());
        s.reply(tag, Ok(json!([{"message":"permission missing"}])));
        assert_eq!(s.modal, "automation-check");
        assert!(rx.try_recv().is_err());
        s.modal = "";
        s.toggle_automation(&rule);
        let (tag, _) = read(&rx, "check_automation");
        s.store("automations", json!([]));
        s.reply(tag, Ok(json!([])));
        assert!(rx.try_recv().is_err());
        s.store("automations", json!([rule]));
        s.toggle_automation(&rule);
        let (tag, _) = read(&rx, "check_automation");
        s.reply(tag, Ok(json!([])));
        let (_, args) = read(&rx, "set_automation_enabled");
        assert_eq!(args, json!({"automationId":"alpha","enabled":true}));
    }

    #[test]
    fn late_preflight_cannot_save_after_leaving_or_overwrite_newer_issues() {
        let (mut s, rx, rule) = setup();
        s.edit_automation(rule);
        s.check_automation();
        let (first, _) = read(&rx, "check_automation");
        s.check_automation();
        let (second, _) = read(&rx, "check_automation");
        s.reply(second, Ok(json!([{"message":"missing"}])));
        s.reply(first, Ok(json!([])));
        assert_eq!(s.datum("automation-issues")[0]["message"], "missing");
        s.save_automation(true);
        let (tag, _) = read(&rx, "check_automation");
        s.hidden();
        s.reply(tag, Ok(json!([])));
        assert!(rx.try_recv().is_err());
    }

    #[test]
    fn search_includes_action_text_and_pending_confirmation_filter() {
        let (mut s, _, rule) = setup();
        assert!(visible(&s, 0, &rule, "welcome"));
        s.store("automation-filter", json!("enabled"));
        assert!(!visible(&s, 0, &rule, "welcome"));
        s.store("automation-filter", json!("attention"));
        assert!(!visible(&s, 0, &rule, ""));
        s.store(
            "activities",
            json!([{"automationId":"alpha","status":"awaitingConfirmation"}]),
        );
        assert!(visible(&s, 0, &rule, ""));
    }

    #[test]
    fn meeting_template_accepts_delayed_discovery_without_overwriting_manual_selection() {
        let (mut s, _, _) = setup();
        s.use_template("meeting-end");
        let apps = json!([{"identifier":"zoom","name":"Zoom","path":"/Applications/Zoom.app"},{"identifier":"editor","name":"Notes"}]);
        s.reply("installed-apps".into(), Ok(apps.clone()));
        assert_eq!(s.automation_draft["trigger"]["apps"][0]["id"], "zoom");
        s.data.remove("installed-apps");
        s.use_template("meeting-end");
        s.automation_draft["trigger"]["apps"] = json!([{"id":"manual"}]);
        s.reply("installed-apps".into(), Ok(apps));
        assert_eq!(
            s.automation_draft["trigger"]["apps"],
            json!([{"id":"manual"}])
        );
    }
}
