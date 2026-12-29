use super::*;
use chrono::{DateTime, Local, Utc};
use rune::{Color, PopupMenu, ScrollSpec};

const QUERY: &str = "automation-history-search";
const PENDING: &str = "automation-history-pending";
const ACKNOWLEDGED: &str = "automation-history-acknowledged";
const DETAILS: &str = "automation-history-disclosures";
const STATUSES: [(&str, &str); 8] = [
    ("awaitingConfirmation", "等待确认"),
    ("skipped", "未运行"),
    ("queued", "排队中"),
    ("running", "运行中"),
    ("succeeded", "成功"),
    ("failed", "失败"),
    ("canceled", "已取消"),
    ("interrupted", "已中断"),
];

fn status_label(s: &State, value: &str) -> String {
    match STATUSES.iter().find(|(key, _)| *key == value) {
        Some((_, name)) => s.tr(name),
        None => value.to_owned(),
    }
}

fn active(status: &str) -> bool {
    matches!(status, "awaitingConfirmation" | "queued" | "running")
}

fn filter_entries<'a>(
    entries: &'a [Value],
    automation: &str,
    status: &str,
    query: &str,
) -> Vec<&'a Value> {
    let query = query.to_lowercase();
    entries
        .iter()
        .filter(|entry| {
            (automation.is_empty() || entry["automationId"] == automation)
                && (status.is_empty() || status == "all" || entry["status"] == status)
                && format!(
                    "{} {}",
                    str_at(&entry["definition"], "name"),
                    str_at(entry, "reason")
                )
                .to_lowercase()
                .contains(&query)
        })
        .collect()
}

fn pending_step(entry: &Value) -> Option<&Value> {
    list(&entry["steps"])
        .iter()
        .find(|step| step["status"] == "awaitingConfirmation")
}

fn approval(entry: &Value) -> Option<Value> {
    if entry["status"] != "awaitingConfirmation" {
        return None;
    }
    let run = entry["definition"]["runMode"] == "askBeforeRun" && !flag(entry, "runConfirmed");
    let step = pending_step(entry);
    if !run && step.and_then(|item| item["index"].as_u64()).is_none() {
        return None;
    }
    Some(json!({
        "run": run, "confirmed": entry["confirmedSteps"], "step": step.map(|item| &item["index"]),
    }))
}

fn busy(s: &State) -> bool {
    s.datum(PENDING).is_object()
}

fn acknowledged(s: &State, activity: &str, kind: &str, approval: &Value) -> bool {
    let ack = &s.datum(ACKNOWLEDGED)[activity];
    match kind {
        "cancel" => flag(ack, "cancel"),
        "confirm" => list(&ack["approvals"]).contains(approval),
        _ => false,
    }
}

fn refresh(s: &mut State) {
    if busy(s) {
        return;
    }
    s.store(PENDING, json!({"kind":"refresh"}));
    s.refresh_activities(true);
    s.refresh_rules();
}

fn command(s: &mut State, kind: &str, activity: &str, expected: Value) {
    if busy(s) {
        return;
    }
    let wire = match kind {
        "clear" => "clear_automation_activities",
        "confirm" | "cancel" => {
            let Some(entry) = list(s.datum("activities"))
                .iter()
                .find(|entry| entry["id"] == activity)
            else {
                return;
            };
            if activity.is_empty()
                || !active(str_at(entry, "status"))
                || acknowledged(s, activity, "cancel", &Value::Null)
                || acknowledged(s, activity, kind, &expected)
            {
                return;
            }
            if kind == "confirm" {
                if approval(entry).as_ref() != Some(&expected) {
                    return;
                }
                "confirm_automation_activity"
            } else {
                "cancel_automation_activity"
            }
        }
        _ => return,
    };
    s.store(
        PENDING,
        json!({"kind":kind,"activityId":activity,"approval":expected}),
    );
    s.call(
        "automation-history:command",
        wire,
        if kind == "clear" {
            Value::Null
        } else {
            json!({"activityId":activity})
        },
    );
}

pub(crate) fn reply(s: &mut State, tag: &str, result: Result<Value, String>) {
    let request = s.data.remove(PENDING).unwrap_or_default();
    match (tag, result) {
        (_, Err(error)) => s.feedback(error, true),
        ("automation-history:refresh", Ok(entries)) => {
            if entries.is_array() {
                let mut ack = s.datum(ACKNOWLEDGED).clone();
                if let Some(ack) = ack.as_object_mut() {
                    ack.retain(|id, _| {
                        list(&entries).iter().any(|activity| {
                            activity["id"] == *id && active(str_at(activity, "status"))
                        })
                    });
                }
                s.store(ACKNOWLEDGED, ack);
                s.store("activities", entries);
            }
        }
        ("automation-history:command", Ok(_)) => {
            if let Some(id) = request["activityId"].as_str().filter(|id| !id.is_empty()) {
                let mut ack = s.datum(ACKNOWLEDGED).clone();
                if request["kind"] == "confirm" {
                    let mut approvals = list(&ack[id]["approvals"]).to_vec();
                    approvals.push(request["approval"].clone());
                    ack[id]["approvals"] = json!(approvals);
                } else {
                    ack[id]["cancel"] = json!(true);
                }
                s.store(ACKNOWLEDGED, ack);
                if s.dialog_value["automationsPage"] == "activity" {
                    s.selected_activity = id.into();
                    s.dialog_value["status"] = json!("all");
                }
            }
            refresh(s);
        }
        _ => {}
    }
}

fn date(s: &State, value: &str) -> String {
    let Ok(value) = DateTime::parse_from_rfc3339(value) else {
        return if value.is_empty() {
            s.tr("尚未运行")
        } else {
            value.into()
        };
    };
    let pattern = match str_at(s.datum("settings"), "language") {
        "zhCn" => "%-m月%-d日 %H:%M",
        "jaJp" => "%-m/%-d %H:%M",
        "enUs" => "%-m/%-d, %-I:%M %p",
        "deDe" => "%-d.%-m., %H:%M",
        "koKr" => "%-m. %-d. %H:%M",
        _ => "%d/%m %H:%M",
    };
    value.with_timezone(&Local).format(pattern).to_string()
}

fn elapsed(step: &Value) -> Option<f64> {
    let start = DateTime::parse_from_rfc3339(str_at(step, "startedAt"))
        .ok()?
        .with_timezone(&Utc);
    let end = DateTime::parse_from_rfc3339(str_at(step, "finishedAt"))
        .ok()
        .map_or_else(Utc::now, |date| date.with_timezone(&Utc));
    Some(((end - start).num_milliseconds() as f64 / 1000.0).max(0.0))
}

fn trigger_label(s: &State, trigger: &Value) -> String {
    let localized = |pattern: &str, value: &str| s.tr(pattern).replace("{event}", value);
    match str_at(trigger, "type") {
        "application" => {
            let mut apps = list(&trigger["apps"])
                .iter()
                .map(|app| str_at(app, "name"))
                .filter(|name| !name.is_empty())
                .collect::<Vec<_>>()
                .join(&format!(" {} ", s.tr("或")));
            if apps.is_empty() {
                apps = s.tr("所选应用");
            }
            let event = s.tr(match str_at(trigger, "event") {
                "started" => "启动",
                "exited" => "退出",
                "background" => "离开前台",
                _ => "成为前台",
            });
            localized("当 {apps} {event}时", &event).replace("{apps}", &apps)
        }
        "system" => localized(
            "当{event}时",
            &s.tr(match str_at(trigger, "event") {
                "locked" => "系统锁定",
                "sleeping" => "进入睡眠",
                "resumed" => "从睡眠恢复",
                "started" => "ArcRelay 启动",
                _ => "系统解锁",
            }),
        ),
        "schedule" => format!("{} {}", s.tr("定时"), str_at(trigger, "time")),
        "hotkey" => s
            .tr("当按下 {shortcut} 时")
            .replace("{shortcut}", str_at(trigger, "shortcut")),
        "transfer" => localized(
            "当文件{event}完成时",
            &s.tr(if flag(trigger, "received") {
                "接收"
            } else {
                "发送"
            }),
        ),
        kind => s.tr(TRIGGERS
            .iter()
            .find(|(key, _)| *key == kind)
            .map_or("手动运行", |(_, label)| label)),
    }
}

fn picker(
    t: Theme,
    key: &'static str,
    title: String,
    selected: &str,
    entries: Vec<(String, String)>,
) -> El {
    let label = entries
        .iter()
        .find(|(id, _)| id == selected)
        .or_else(|| entries.first())
        .map_or_else(String::new, |(_, label)| label.clone());
    let selected = selected.to_owned();
    row()
        .key(key)
        .w(if t.compact { 125.0 } else { 166.0 })
        .h(44.0)
        .px(11.0)
        .center_y()
        .gap(7.0)
        .radius(8.0)
        .fill(t.raised)
        .border(1.0, t.strong_border)
        .focus_border(t.accent)
        .jelly()
        .role("combobox")
        .label(title)
        .child(
            label_text(label, 13.0, 500.0, t.text)
                .grow(1.0)
                .min_w(0.0)
                .max_lines(1),
        )
        .child(icon("CaretDown", 14.0, t.muted, false))
        .on_press(move |_: &mut State, tx: &mut Tx| {
            tx.popup_menu(
                PopupMenu::picker(entries.clone(), &selected),
                key,
                move |s: &mut State, value, _| {
                    if let Some(value) = value {
                        let field = if key == "activity-automation" {
                            "automationId"
                        } else {
                            "status"
                        };
                        s.dialog_value[field] = json!(value);
                    }
                },
            );
        })
}

fn clear_filters(s: &mut State) {
    s.dialog_value["automationId"] = json!("");
    s.dialog_value["status"] = json!("all");
    s.field(QUERY, "");
}

pub(super) fn go_back(s: &mut State) {
    let editor = flag(&s.dialog_value, "fromEditor");
    s.dialog_value = Value::Null;
    s.selected_activity.clear();
    s.data.remove(DETAILS);
    s.fields.remove(QUERY);
    s.host.input_timer(None);
    if editor {
        s.modal = "automation-editor";
    }
}

fn visual_status(t: Theme, kind: &str, detail: bool) -> (&'static str, Color) {
    let warning = rune::hex(if t.surface == rune::hex("#ffffff").unwrap() {
        "#a86312"
    } else {
        "#f1ad56"
    })
    .unwrap();
    match kind {
        "succeeded" => ("CheckCircle", t.success),
        "failed" | "interrupted" => ("WarningCircle", t.danger),
        "awaitingConfirmation" => (if detail { "ShieldCheck" } else { "Clock" }, warning),
        "skipped" if detail => ("Clock", warning),
        _ => ("Clock", t.muted),
    }
}

fn activity_row(s: &State, t: Theme, activity: &Value, selected: bool) -> El {
    let key = id(activity);
    let name = str_at(&activity["definition"], "name");
    let status = str_at(activity, "status");
    let (glyph, color) = visual_status(t, status, false);
    let mut info = col()
        .grow(1.0)
        .min_w(0.0)
        .gap(4.0)
        .child(strong(t, name).max_lines(1))
        .child(
            label_text(
                format!(
                    "{} · {}",
                    date(s, str_at(activity, "createdAt")),
                    status_label(s, status)
                ),
                12.0,
                400.0,
                t.secondary,
            )
            .max_lines(1),
        );
    if let Some(reason) = activity["reason"]
        .as_str()
        .filter(|value| !value.is_empty())
    {
        info = info.child(label_text(reason, 12.0, 400.0, t.secondary).max_lines(1));
    }
    row()
        .key(format!("automation-activity-{key}"))
        .w_full()
        .min_h(82.0)
        .px(12.0)
        .py(18.0)
        .center_y()
        .gap(14.0)
        .radius(if selected { 8.0 } else { 0.0 })
        .fill(if selected { t.accent_soft } else { t.surface })
        .hover(if selected { t.accent_soft } else { t.hover })
        .border(
            1.0,
            if selected {
                t.accent.alpha(0.30)
            } else {
                t.surface
            },
        )
        .role("button")
        .label(name)
        .child(icon(glyph, 23.0, color, false))
        .child(info)
        .child(icon("CaretRight", 16.0, t.secondary, false))
        .on_press(move |s: &mut State| s.selected_activity.clone_from(&key))
}

pub(super) fn activities(s: &State, t: Theme) -> El {
    let entries = list(s.datum("activities"));
    let selected_automation = str_at(&s.dialog_value, "automationId");
    let selected_status = str_at(&s.dialog_value, "status");
    let from_editor = flag(&s.dialog_value, "fromEditor");
    let filtered = filter_entries(
        entries,
        selected_automation,
        selected_status,
        s.field_text(QUERY),
    );
    let selected = filtered
        .iter()
        .copied()
        .find(|entry| entry["id"] == s.selected_activity)
        .or_else(|| filtered.first().copied());
    let mut automation = vec![(String::new(), s.tr("全部自动化"))];
    for entry in entries {
        let id = str_at(entry, "automationId");
        let name = str_at(&entry["definition"], "name");
        if !id.is_empty() && !automation.iter().any(|(value, _)| value == id) {
            automation.push((id.into(), name.into()));
        }
    }
    if !selected_automation.is_empty()
        && !automation
            .iter()
            .any(|(value, _)| value == selected_automation)
        && let Some(definition) = list(s.datum("automations"))
            .iter()
            .find(|definition| definition["id"] == selected_automation)
    {
        automation.push((
            selected_automation.into(),
            str_at(definition, "name").into(),
        ));
    }
    let mut statuses = vec![("all".into(), s.tr("全部状态"))];
    statuses.extend(STATUSES.map(|(value, label)| (value.into(), s.tr(label))));
    let padding = if t.narrow { 18.0 } else { 32.0 };
    let width = (t.width - t.sidebar_width - padding * 2.0).max(0.0);
    let narrow = width < 583.0;
    let search_input = row()
        .center_y()
        .px(12.0)
        .gap(9.0)
        .h(44.0)
        .radius(8.0)
        .border(1.0, t.strong_border)
        .child(icon("MagnifyingGlass", 16.0, t.secondary, false))
        .child(
            field(s, t, QUERY, s.tr("搜索自动化或失败原因"), false)
                .grow(1.0)
                .px(0.0)
                .border(0.0, t.surface),
        )
        .grow(1.0)
        .min_w(0.0);
    let filters = row()
        .gap(14.0)
        .child(picker(
            t,
            "activity-automation",
            s.tr("按自动化筛选活动"),
            selected_automation,
            automation,
        ))
        .child(picker(
            t,
            "activity-status",
            s.tr("按运行状态筛选"),
            selected_status,
            statuses,
        ));
    let toolbar = if narrow {
        col().w_full().gap(9.0).child(search_input).child(filters)
    } else {
        row()
            .w_full()
            .gap(14.0)
            .center_y()
            .child(search_input)
            .child(filters)
    };
    let mut gallery = col().w_full().min_w(0.0).label(s.tr("活动列表"));
    if filtered.is_empty() {
        gallery = gallery
            .child(empty(
                t,
                "ClockCounterClockwise",
                s.tr("暂无匹配的活动"),
                s.tr("触发或测试自动化后，可在这里查看结果。"),
            ))
            .child(button(t, s.tr("清除筛选"), Button::Quiet, clear_filters));
    }
    for entry in filtered {
        let current = selected.is_some_and(|selected| selected["id"] == entry["id"]);
        gallery = gallery.child(activity_row(s, t, entry, current));
        if !current {
            gallery = gallery.child(line(t));
        }
    }
    let detail = selected.map(|entry| details(s, t, entry));
    let body = if narrow {
        col()
            .w_full()
            .gap(17.0)
            .child(
                col()
                    .w_full()
                    .max_h(260.0)
                    .scroll(ScrollSpec::default())
                    .child(gallery),
            )
            .children(detail)
    } else {
        row()
            .w_full()
            .gap(28.0)
            .child(gallery.w((width * 0.36).max(204.0)))
            .children(detail.map(|detail| {
                row()
                    .min_w(0.0)
                    .grow(1.0)
                    .gap(22.0)
                    .child(el().w(1.0).h_full().fill(t.border))
                    .child(detail.grow(1.0).min_w(0.0))
            }))
    };
    let controls = row()
        .gap(8.0)
        .child(
            button_icon(
                t,
                s.tr("刷新"),
                Button::Secondary,
                "ClockCounterClockwise",
                refresh,
            )
            .disabled(busy(s)),
        )
        .child(
            button_icon(t, s.tr("清理"), Button::Secondary, "Trash", |s| {
                s.ask(
                    s.tr("清理已完成的活动？"),
                    s.tr("等待确认、排队和运行中的活动不会被删除。此操作无法撤销。"),
                    |s| command(s, "clear", "", Value::Null),
                );
            })
            .disabled(busy(s)),
        );
    scroller(
        col()
            .w_full()
            .gap(21.0)
            .px(padding)
            .pt(22.0)
            .pb(40.0)
            .child(
                row().child(
                    button_icon(
                        t,
                        s.tr(if from_editor {
                            "返回编辑（内容已保留）"
                        } else {
                            "自动化"
                        }),
                        Button::Quiet,
                        "ArrowLeft",
                        go_back,
                    )
                    .px(0.0),
                ),
            )
            .child(
                header(
                    t,
                    s.tr(if from_editor {
                        "测试与运行结果"
                    } else {
                        "活动记录"
                    }),
                    s.tr("最近 30 天，最多 100 条已完成记录。待处理的活动会保留。"),
                    controls,
                )
                .min_h(76.0)
                .pb(12.0),
            )
            .child(toolbar)
            .child(body),
    )
}

fn box_notice(t: Theme, content: El, danger: bool) -> El {
    let color = if danger {
        t.danger
    } else {
        rune::hex("#b67221").unwrap()
    };
    col()
        .w_full()
        .gap(8.0)
        .padding(12.0)
        .radius(8.0)
        .fill(color.alpha(0.09))
        .border(1.0, color.alpha(0.26))
        .child(content)
}

fn code_block(t: Theme, value: impl Into<String>) -> El {
    label_text(value, 12.0, 400.0, t.text)
        .selectable(true)
        .wrap()
        .w_full()
        .padding(10.0)
        .radius(7.0)
        .fill(t.sunken)
}

fn disclosure(
    s: &State,
    t: Theme,
    key: String,
    title: String,
    default: bool,
    body: impl FnOnce() -> El,
) -> El {
    let open = s.datum(DETAILS)[&key].as_bool().unwrap_or(default);
    let label = title.clone();
    let mut section = col().w_full().gap(6.0).child(
        row()
            .w_full()
            .h(30.0)
            .center_y()
            .gap(6.0)
            .role("button")
            .expanded(open)
            .label(label)
            .hover(t.hover)
            .child(
                icon("CaretRight", 13.0, t.secondary, false)
                    .rotate(if open {
                        std::f32::consts::FRAC_PI_2
                    } else {
                        0.0
                    })
                    .rotate_motion(rune::Curve::tween(0.16, rune::Easing::EASE_OUT)),
            )
            .child(label_text(title, 13.0, 550.0, t.text))
            .on_press(move |s: &mut State| {
                let mut shown = s.datum(DETAILS).clone();
                shown[&key] = json!(!open);
                s.store(DETAILS, shown);
            }),
    );
    if open {
        section = section.child(body().fold_in());
    }
    section
}

fn display_step(s: &State, step: &Value) -> String {
    let name = str_at(&step["action"], "name");
    if !name.is_empty() {
        return name.to_owned();
    }
    let definition = &step["step"];
    match str_at(definition, "type") {
        "delay" => s
            .tr("等待 {seconds} 秒")
            .replace("{seconds}", &num(definition, "durationSeconds").to_string()),
        "notification" if !str_at(definition, "title").is_empty() => {
            str_at(definition, "title").into()
        }
        _ => step_label(s, definition),
    }
}

fn detail_step(s: &State, t: Theme, base: &str, index: usize, step: &Value) -> El {
    let status = str_at(step, "status");
    let duration = elapsed(step).map_or_else(
        || s.tr("尚未开始"),
        |elapsed| format!("{elapsed:.1} {}", s.tr("秒")),
    );
    let status_line = format!("{} · {duration}", status_label(s, status));
    let stroke = match status {
        "failed" => t.danger.alpha(0.45),
        "running" | "awaitingConfirmation" => t.accent,
        _ => t.border,
    };
    let mut step_view = col()
        .w_full()
        .gap(7.0)
        .padding(14.0)
        .radius(8.0)
        .border(1.0, stroke)
        .fill(if matches!(status, "running" | "awaitingConfirmation") {
            t.accent_soft
        } else {
            t.raised
        })
        .child(
            row()
                .w_full()
                .center_y()
                .gap(12.0)
                .child(
                    row()
                        .size(24.0, 24.0)
                        .radius(6.0)
                        .items_center()
                        .justify_center()
                        .fill(t.sunken)
                        .child(label_text(
                            (step["index"].as_u64().unwrap_or(index as u64) + 1).to_string(),
                            12.0,
                            650.0,
                            t.secondary,
                        )),
                )
                .child(
                    col()
                        .grow(1.0)
                        .min_w(0.0)
                        .gap(4.0)
                        .child(strong(t, display_step(s, step)).wrap())
                        .child(label_text(status_line, 11.0, 400.0, t.secondary)),
                )
                .child(if status == "succeeded" {
                    icon("CheckCircle", 22.0, t.success, false)
                } else {
                    el()
                }),
        );
    if status == "running" {
        let delay = step["step"]["type"] == "delay";
        let fraction = if delay {
            (elapsed(step).unwrap_or_default()
                / num(&step["step"], "durationSeconds").max(1) as f64)
                .clamp(0.0, 1.0) as f32
        } else {
            0.35
        };
        step_view = step_view.child(
            row()
                .w_full()
                .h(5.0)
                .radius(3.0)
                .fill(t.strong_border)
                .role("progressbar")
                .label(s.tr(if delay {
                    "等待进度"
                } else {
                    "动作正在执行"
                }))
                .child(el().grow(fraction).h_full().radius(3.0).fill(t.accent))
                .child(el().grow(1.0 - fraction)),
        );
    }
    let result = &step["result"];
    if let Some(error) = result["error"].as_str().filter(|error| !error.is_empty()) {
        step_view = step_view.child(box_notice(t, copy(t, error), true));
    }
    if let Some(code) = result["exitCode"].as_i64() {
        step_view = step_view.child(copy(t, format!("{} {code}", s.tr("退出码："))));
    }
    let out = str_at(result, "stdout");
    let err = str_at(result, "stderr");
    if !out.is_empty() || !err.is_empty() {
        step_view = step_view.child(disclosure(
            s,
            t,
            format!("{base}/{index}/output"),
            s.tr("查看执行输出"),
            status == "failed",
            || {
                let mut body = col().gap(6.0);
                if !out.is_empty() {
                    body = body
                        .child(strong(t, s.tr("标准输出")))
                        .child(code_block(t, out));
                }
                if !err.is_empty() {
                    body = body
                        .child(strong(t, s.tr("错误输出")))
                        .child(code_block(t, err));
                }
                body
            },
        ));
    }
    if !step["action"]["definition"].is_null() {
        step_view = step_view.child(disclosure(
            s,
            t,
            format!("{base}/{index}/snapshot"),
            s.tr("查看本次动作快照"),
            false,
            || {
                code_block(
                    t,
                    serde_json::to_string_pretty(&step["action"]["definition"]).unwrap_or_default(),
                )
            },
        ));
    } else if step["step"]["type"] == "shell" {
        step_view = step_view.child(disclosure(
            s,
            t,
            format!("{base}/{index}/script"),
            s.tr("查看本次脚本"),
            false,
            || code_block(t, str_at(&step["step"], "script")),
        ));
    }
    step_view
}

fn review(s: &State, t: Theme, entry: &Value, key: &str) -> El {
    let pending = pending_step(entry);
    let action = pending
        .and_then(|step| step["action"]["name"].as_str())
        .unwrap_or("");
    let approve = approval(entry);
    let mut review = col()
        .w_full()
        .gap(9.0)
        .child(strong(
            t,
            if action.is_empty() {
                s.tr("运行前确认")
            } else {
                action.into()
            },
        ))
        .child(copy(
            t,
            s.tr("请核对下面的本次动作快照。只允许在已解锁的这台电脑上确认，手机不能代为授权。"),
        ));
    if let Some(step) = pending {
        let snapshot = if step["action"]["definition"].is_null() {
            &step["step"]
        } else {
            &step["action"]["definition"]
        };
        let index = step["index"].as_u64().unwrap_or_default();
        review = review.child(disclosure(
            s,
            t,
            format!("{key}/{index}/review"),
            s.tr("需要确认的动作与参数"),
            true,
            || {
                code_block(
                    t,
                    serde_json::to_string_pretty(snapshot).unwrap_or_default(),
                )
            },
        ));
    } else if approve
        .as_ref()
        .is_some_and(|approval| flag(approval, "run"))
    {
        let snapshots: Vec<_> = list(&entry["steps"])
            .iter()
            .map(|step| {
                if step["action"]["definition"].is_null() {
                    &step["step"]
                } else {
                    &step["action"]["definition"]
                }
            })
            .collect();
        review = review.child(disclosure(
            s,
            t,
            format!("{key}/run-review"),
            s.tr("需要确认的动作与参数"),
            true,
            || {
                code_block(
                    t,
                    serde_json::to_string_pretty(&snapshots).unwrap_or_default(),
                )
            },
        ));
    }
    review = review.child(copy(
        t,
        s.tr("执行后可能改变系统、应用或隐私状态；关机或重启可能丢失未保存的内容。"),
    ));
    let confirm = if action.is_empty() {
        s.tr("运行本次自动化")
    } else {
        s.tr("执行「{name}」").replace("{name}", action)
    };
    let confirm_id = key.to_owned();
    let cancel_id = confirm_id.clone();
    let stopping = acknowledged(s, key, "cancel", &Value::Null);
    let confirm_disabled = busy(s)
        || stopping
        || approve
            .as_ref()
            .is_none_or(|stamp| acknowledged(s, key, "confirm", stamp));
    col()
        .w_full()
        .gap(10.0)
        .child(box_notice(t, review, false))
        .child(
            row()
                .w_full()
                .gap(8.0)
                .child(
                    button(
                        t,
                        format!("{}{}", s.tr("确认"), confirm),
                        Button::Danger,
                        move |s| {
                            if let Some(stamp) = &approve {
                                command(s, "confirm", &confirm_id, stamp.clone());
                            }
                        },
                    )
                    .key("automation-history-confirm")
                    .disabled(confirm_disabled),
                )
                .child(
                    button(t, s.tr("跳过这一次"), Button::Secondary, move |s| {
                        command(s, "cancel", &cancel_id, Value::Null)
                    })
                    .key("automation-history-skip")
                    .disabled(busy(s) || stopping),
                ),
        )
}

fn details(s: &State, t: Theme, entry: &Value) -> El {
    let key = id(entry);
    let status = str_at(entry, "status");
    let (glyph, color) = visual_status(t, status, true);
    let event = &entry["event"];
    let mut panel = col()
        .w_full()
        .min_w(0.0)
        .gap(11.0)
        .pt(14.0)
        .label(s.tr("运行详情"))
        .child(
            row()
                .center_y()
                .gap(7.0)
                .child(icon(glyph, 20.0, color, status == "succeeded"))
                .child(label_text(status_label(s, status), 13.0, 650.0, color)),
        )
        .child(heading(t, str_at(&entry["definition"], "name"), 24.0).wrap())
        .child(copy(
            t,
            format!(
                "{} · {}",
                date(s, str_at(entry, "createdAt")),
                trigger_label(s, &entry["definition"]["trigger"])
            ),
        ))
        .child(copy(
            t,
            format!(
                "{}{} {}",
                s.tr("事件："),
                str_at(event, "kind"),
                s.tr("· 本机执行")
            ),
        ));
    if let Some(reason) = entry["reason"].as_str().filter(|reason| !reason.is_empty()) {
        panel = panel.child(box_notice(t, copy(t, reason), status == "failed"));
    }
    if status == "awaitingConfirmation" {
        panel = panel.child(review(s, t, entry, &key));
    } else if status == "interrupted" {
        panel = panel.child(box_notice(t,row().gap(8.0)
            .child(icon("Info",19.0,t.secondary,false))
            .child(copy(t,s.tr("上次运行被中断，不会自动重放。已经完成的动作可能仍有影响，请先检查设置与结果。")).grow(1.0).min_w(0.0)),false));
    } else if status == "canceled" {
        panel = panel.child(copy(t, s.tr("已停止后续步骤。已完成的动作不会撤销。")));
    }
    let editing = flag(&s.dialog_value, "fromEditor");
    let automation_id = str_at(entry, "automationId");
    if !active(status)
        && (editing
            || list(s.datum("automations"))
                .iter()
                .any(|definition| definition["id"] == automation_id))
    {
        let automation_id = automation_id.to_owned();
        panel = panel.child(row().child(button_icon(
            t,
            s.tr("检查自动化设置"),
            Button::Secondary,
            "ArrowSquareOut",
            move |s| {
                if editing {
                    go_back(s);
                } else if let Some(definition) = list(s.datum("automations"))
                    .iter()
                    .find(|definition| definition["id"] == automation_id)
                    .cloned()
                {
                    s.dialog_value = Value::Null;
                    s.fields.remove(QUERY);
                    s.edit_automation(definition);
                }
            },
        )));
    }
    let steps = list(&entry["steps"]);
    if steps.is_empty() {
        panel = panel.child(copy(t, s.tr("此次没有执行动作。")));
    } else {
        let complete = steps
            .iter()
            .filter(|step| step["status"] == "succeeded")
            .count();
        panel = panel.child(
            row()
                .w_full()
                .pt(6.0)
                .center_y()
                .justify_between()
                .child(heading(t, s.tr("本次执行步骤"), 16.0))
                .child(copy(
                    t,
                    format!("{complete} / {} {}", steps.len(), s.tr("已完成")),
                )),
        );
        for (position, step) in steps.iter().enumerate() {
            panel = panel.child(detail_step(s, t, &key, position, step));
        }
    }
    if matches!(status, "queued" | "running") {
        let waiting = acknowledged(s, &key, "cancel", &Value::Null);
        let run = key.clone();
        panel = panel
            .child(
                row().child(
                    button_icon(
                        t,
                        s.tr(if waiting {
                            "正在停止…"
                        } else {
                            "停止运行"
                        }),
                        Button::Danger,
                        "Stop",
                        move |s| command(s, "cancel", &run, Value::Null),
                    )
                    .key("automation-history-stop")
                    .disabled(busy(s) || waiting),
                ),
            )
            .child(copy(
                t,
                s.tr("会停止后续动作；当前系统操作可能需要执行结束，已经完成的动作不会撤销。"),
            ));
    }
    if status == "running" {
        panel = panel.child(
            el().key("automation-activity-live-timer")
                .size(0.0, 0.0)
                .on_mount(|s: &mut State, _| s.host.input_timer(Some(500)))
                .on_unmount(|s: &mut State, _| {
                    if s.page == Page::Automations {
                        s.host.input_timer(None);
                    }
                }),
        );
    }
    panel.child(disclosure(
        s,
        t,
        format!("{key}/event"),
        s.tr("触发事件与变量"),
        false,
        || {
            let mut body = col().w_full().gap(6.0).child(copy(
                t,
                format!(
                    "{} · {}",
                    str_at(event, "id"),
                    date(s, str_at(event, "occurredAt"))
                ),
            ));
            if let Some(variables) = event["variables"]
                .as_object()
                .filter(|values| !values.is_empty())
            {
                for (key, value) in variables {
                    body = body
                        .child(strong(t, key))
                        .child(code_block(t, value.as_str().unwrap_or_default()));
                }
            } else {
                body = body.child(copy(t, s.tr("该事件没有附加变量。")));
            }
            body
        },
    ))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::protocol::Request;
    use std::sync::mpsc::{self, Receiver};

    fn setup(entries: Value) -> (State, Receiver<Request>) {
        let (tx, rx) = mpsc::channel();
        let mut state = State {
            host: Host {
                requests: Some(tx),
                ..Host::default()
            },
            dialog_value: json!({"automationsPage":"activity"}),
            ..State::default()
        };
        state.store("activities", entries);
        (state, rx)
    }

    fn awaiting(step: u64, confirmed: &[u64]) -> Value {
        json!({"id":"run","automationId":"rule","definition":{"name":"Meeting","runMode":"automatic"},
            "status":"awaitingConfirmation","runConfirmed":false,"confirmedSteps":confirmed,
            "steps":[{"index":step,"status":"awaitingConfirmation","step":{"type":"quickAction"},
                "action":{"name":"Example action","definition":{"type":"Example"}}}]})
    }

    fn has_call(rx: &Receiver<Request>, name: &str, args: Value) -> bool {
        rx.try_iter().any(|request| matches!(request, Request::Call { command,args: actual,.. } if command == name && actual == args))
    }

    #[test]
    fn filters_combine_rule_status_name_and_failure_reason() {
        let entries = json!([
            {"id":"1","automationId":"home","status":"failed","definition":{"name":"Wake"},"reason":"ACCESS denied"},
            {"id":"2","automationId":"work","status":"failed","definition":{"name":"Wake"},"reason":"access denied"},
            {"id":"3","automationId":"home","status":"succeeded","definition":{"name":"Access"}},
        ]);
        let filtered = filter_entries(list(&entries), "home", "failed", "access");
        assert_eq!(filtered.len(), 1);
        assert_eq!(filtered[0]["id"], "1");
        assert_eq!(filter_entries(list(&entries), "", "all", "wake").len(), 2);
    }

    #[test]
    fn manual_history_refresh_joins_pending_activity_updates_and_releases_controls() {
        let (mut s, rx) = setup(json!([]));
        s.refresh_activities(false);
        refresh(&mut s);
        s.refresh_activities(false);
        assert!(busy(&s));
        let queries = || {
            rx.try_iter()
                .filter_map(|req| match req {
                    Request::Call { command, tag, .. }
                        if command == "list_automation_activities" =>
                    {
                        Some(tag)
                    }
                    _ => None,
                })
                .collect::<Vec<_>>()
        };
        assert_eq!(queries(), ["activities"]);
        s.reply("activities".into(), Ok(json!([])));
        assert!(busy(&s));
        assert_eq!(queries(), ["automation-history:refresh"]);
        s.reply(
            "automation-history:refresh".into(),
            Ok(json!([{"id":"latest"}])),
        );
        assert!(!busy(&s));
        assert_eq!(s.datum("activities")[0]["id"], "latest");
        assert!(queries().is_empty());
    }

    #[test]
    fn approval_requires_the_current_snapshot_and_cannot_repeat() {
        let first = awaiting(1, &[]);
        let second = awaiting(2, &[1]);
        let old = approval(&first).unwrap();
        let new = approval(&second).unwrap();
        let (mut state, rx) = setup(json!([first]));
        command(&mut state, "confirm", "run", old.clone());
        command(&mut state, "confirm", "run", old.clone());
        let mut issued = rx.try_iter();
        assert!(
            matches!(issued.next(),Some(Request::Call { command,args,.. }) if command == "confirm_automation_activity" && args == json!({"activityId":"run"}))
        );
        assert!(issued.next().is_none());
        reply(&mut state, "automation-history:command", Ok(Value::Null));
        assert!(has_call(
            &rx,
            "list_automation_activities",
            json!({"automationId":null,"limit":100})
        ));
        state.reply("automation-history:refresh".into(), Ok(json!([first])));
        rx.try_iter().for_each(drop);
        command(&mut state, "confirm", "run", old.clone());
        assert!(rx.try_recv().is_err());
        state.store("activities", json!([second]));
        command(&mut state, "confirm", "run", old);
        assert!(rx.try_recv().is_err());
        command(&mut state, "confirm", "run", new);
        assert!(has_call(
            &rx,
            "confirm_automation_activity",
            json!({"activityId":"run"})
        ));
    }

    #[test]
    fn skipped_run_does_not_dispatch_confirmation_after_source_refresh() {
        let entry = awaiting(1, &[]);
        let (mut state, rx) = setup(json!([entry]));
        command(&mut state, "cancel", "run", Value::Null);
        assert!(has_call(
            &rx,
            "cancel_automation_activity",
            json!({"activityId":"run"})
        ));
        reply(&mut state, "automation-history:command", Ok(Value::Null));
        rx.try_iter().for_each(drop);
        state.reply("automation-history:refresh".into(), Ok(json!([entry])));
        command(&mut state, "confirm", "run", approval(&entry).unwrap());
        command(&mut state, "cancel", "run", Value::Null);
        assert!(rx.try_recv().is_err());
    }

    #[cfg(feature = "headless")]
    #[test]
    fn opening_history_shows_review_and_requires_an_explicit_confirmation_click() {
        let (mut state, rx) = setup(json!([awaiting(0, &[])]));
        state.page = Page::Automations;
        let mut runtime = rune::Runtime::new(
            state,
            crate::main_window::view,
            (1180.0, 820.0),
            rune::Env::new(false, 1.0),
        );
        runtime.frame(0.0);
        assert!(rx.try_recv().is_err());
        let (x, y) = runtime
            .find("automation-history-confirm")
            .expect("review confirmation button");
        runtime.pointer_down(x, y);
        runtime.pointer_up(x, y);
        runtime.frame(0.02);
        assert!(has_call(
            &rx,
            "confirm_automation_activity",
            json!({"activityId":"run"})
        ));
    }
}
