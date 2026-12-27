use super::*;
use rune::{PopupItem, PopupMenu};

const PREFIX: &str = "automation-criteria:";
const ACTIVE: &str = "criteria-active";
const SCHEDULE: &str = "criteria-schedule";
const BLE: &str = "criteria-ble";
const CAL: &str = "criteria-calibration";
const EXTENSIONS: &str = "criteria-file-kinds";

const APPS: [(&str, &str); 4] = [
    ("foreground", "成为前台"),
    ("started", "启动"),
    ("exited", "退出"),
    ("background", "离开前台"),
];
const SYSTEM: [(&str, &str); 5] = [
    ("locked", "系统锁定"),
    ("unlocked", "系统解锁"),
    ("sleeping", "进入睡眠"),
    ("resumed", "从睡眠恢复"),
    ("started", "ArcRelay 启动"),
];
const PRESENCE: [(&str, &str); 5] = [
    ("ownerPresent", "本人在场"),
    ("absent", "无人"),
    ("unknownPresent", "陌生人在场"),
    ("multiplePeople", "多人在场"),
    ("uncertain", "无法确认身份"),
];
const NETWORK: [(&str, &str); 4] = [
    ("device.connected", "设备连接"),
    ("device.disconnected", "设备断开"),
    ("transfer.received", "文件接收完成"),
    ("transfer.sent", "文件发送完成"),
];
const CATEGORIES: [(&str, &str, &str); 7] = [
    ("application", "应用", "AppWindow"),
    ("system", "系统", "Desktop"),
    ("schedule", "时间", "Clock"),
    ("presence", "在场", "Eye"),
    ("bluetooth", "蓝牙", "Bluetooth"),
    ("network", "ArcRelay", "Devices"),
    ("manual", "手动", "Keyboard"),
];
const CONDITIONS: [(&str, &str); 4] = [
    ("timeRange", "星期和时间范围"),
    ("applicationRunning", "应用运行状态"),
    ("deviceConnected", "设备连接状态"),
    ("presence", "本机用户在场状态"),
];

fn options(s: &State, entries: &[(&str, &str)]) -> Vec<(String, String, bool)> {
    entries
        .iter()
        .map(|(key, label)| (key.to_string(), s.tr(label), true))
        .collect()
}

fn capability(s: &State, id: &str) -> bool {
    list(s.datum("automation_capabilities"))
        .iter()
        .any(|cap| cap["id"] == id && flag(cap, "available"))
}

fn trigger_value(s: &State) -> &Value {
    &s.automation_draft["trigger"]
}
fn config(s: &State) -> &Value {
    &trigger_value(s)["config"]
}
fn now_ms() -> i64 {
    chrono::Utc::now().timestamp_millis()
}

fn picker(
    t: Theme,
    key: String,
    label: String,
    selected: &str,
    entries: Vec<(String, String, bool)>,
    choose: impl Fn(&mut State, &str) + Clone + 'static,
) -> El {
    let value = entries
        .iter()
        .find(|(id, _, _)| id == selected)
        .or_else(|| entries.first())
        .map_or_else(String::new, |(_, name, _)| name.clone());
    let selected = selected.to_owned();
    row()
        .key(key.clone())
        .min_w(0.0)
        .h(44.0)
        .px(11.0)
        .center_y()
        .gap(8.0)
        .radius(8.0)
        .border(1.0, t.strong_border)
        .fill(t.surface)
        .hover(t.hover)
        .focus_border(t.accent)
        .jelly()
        .role("combobox")
        .label(label)
        .child(
            label_text(value, 13.0, 400.0, t.text)
                .grow(1.0)
                .min_w(0.0)
                .max_lines(1),
        )
        .child(icon("CaretDown", 15.0, t.secondary, false))
        .on_press(move |_: &mut State, tx: &mut Tx| {
            let menu = entries
                .iter()
                .fold(PopupMenu::new(), |menu, (id, name, enabled)| {
                    menu.item(PopupItem::new(id.clone(), name.clone()).enabled(*enabled))
                })
                .selected(selected.clone());
            let choose = choose.clone();
            tx.popup_menu(menu, key.clone(), move |s: &mut State, picked, _| {
                if let Some(picked) = picked {
                    choose(s, picked);
                }
            });
        })
}

fn labeled(t: Theme, label: String, child: El) -> El {
    col()
        .w_full()
        .min_w(0.0)
        .gap(7.0)
        .child(strong(t, label))
        .child(child.w_full())
}

fn search_box(s: &State, t: Theme, key: &'static str, label: String) -> El {
    let empty = TextEdit::new("");
    let edit = s.fields.get(key).unwrap_or(&empty);
    row()
        .w_full()
        .h(42.0)
        .px(12.0)
        .gap(9.0)
        .center_y()
        .radius(8.0)
        .border(1.0, t.strong_border)
        .fill(t.surface)
        .child(icon("MagnifyingGlass", 17.0, t.muted, false))
        .child(
            rune::text_input(edit, rune::tok::TextStyle::new(13.0, 400.0))
                .key(key)
                .label(label.clone())
                .placeholder(label, t.muted)
                .color(t.text)
                .min_w(0.0)
                .grow(1.0)
                .h(34.0)
                .single_line()
                .align_y(rune::Align::Center)
                .on_edit(rune::edit_access(move |s: &mut State| {
                    s.fields.entry(key.into()).or_default()
                })),
        )
}

fn time_field(s: &State, t: Theme, key: String, placeholder: &str) -> El {
    row()
        .w_full()
        .h(44.0)
        .radius(8.0)
        .border(1.0, t.strong_border)
        .fill(t.surface)
        .center_y()
        .pr(12.0)
        .gap(8.0)
        .child(
            keyed_field(s, t, key, placeholder.into(), false)
                .h(40.0)
                .border(0.0, t.surface)
                .grow(1.0)
                .align_y(rune::Align::Center),
        )
        .child(icon("Clock", 15.0, t.secondary, false))
}

fn columns(left: El, right: El) -> El {
    row()
        .w_full()
        .gap(16.0)
        .child(left.grow(1.0).min_w(0.0))
        .child(right.grow(1.0).min_w(0.0))
}

fn note(s: &State, t: Theme, source: &str) -> El {
    row()
        .w_full()
        .gap(7.0)
        .child(icon("Info", 16.0, t.muted, false))
        .child(copy(t, s.tr(source)).grow(1.0).min_w(0.0))
}

fn choice_card(
    t: Theme,
    title: String,
    subtitle: String,
    glyph: &str,
    chosen: bool,
    enabled: bool,
    set: impl Fn(&mut State) + 'static,
) -> El {
    let mut labels = col()
        .grow(1.0)
        .min_w(0.0)
        .gap(4.0)
        .child(label_text(&title, 13.0, 550.0, t.text).wrap());
    if !subtitle.is_empty() {
        labels = labels.child(label_text(subtitle, 11.0, 400.0, t.secondary).wrap());
    }
    row()
        .w_full()
        .min_h(58.0)
        .px(13.0)
        .py(9.0)
        .center_y()
        .gap(10.0)
        .radius(8.0)
        .border(
            1.0,
            if chosen {
                t.accent.alpha(0.40)
            } else {
                t.border
            },
        )
        .fill(if chosen { t.accent_soft } else { t.surface })
        .tint_motion()
        .hover(if chosen { t.accent_soft } else { t.hover })
        .role("button")
        .label(title)
        .disabled(!enabled)
        .opacity(if enabled { 1.0 } else { 0.52 })
        .child(icon(
            glyph,
            21.0,
            if chosen { t.accent_text } else { t.secondary },
            false,
        ))
        .child(labels)
        .on_press(move |s: &mut State| {
            if enabled {
                set(s)
            }
        })
}

fn choice_grid(entries: Vec<El>) -> El {
    let mut result = col().w_full().gap(8.0);
    let mut entries = entries.into_iter();
    while let Some(left) = entries.next() {
        result = result.child(columns(left, entries.next().unwrap_or_else(el)));
    }
    result
}

fn first_choice(s: &State, kind: &str, choices: &[(&'static str, &str)]) -> Option<&'static str> {
    choices
        .iter()
        .find(|(key, _)| capability(s, &format!("{kind}.{key}")))
        .map(|(key, _)| *key)
}

fn select_network(s: &mut State, value: &str) {
    let Some((kind, event)) = value.split_once('.') else {
        return;
    };
    if !matches!(kind, "device" | "transfer") {
        return;
    }
    s.update_trigger_type(kind);
    if kind == "device" {
        s.automation_draft["trigger"]["connected"] = json!(event == "connected");
    } else {
        s.automation_draft["trigger"]["received"] = json!(event == "received");
    }
    s.field(EXTENSIONS, "");
}

fn change_category(s: &mut State, category: &str) {
    let choice = match category {
        "application" => {
            first_choice(s, "application", &APPS).map(|event| ("application", "event", event))
        }
        "system" => first_choice(s, "system", &SYSTEM).map(|event| ("system", "event", event)),
        "presence" => {
            first_choice(s, "presence", &PRESENCE).map(|event| ("presence", "state", event))
        }
        "network" => {
            if let Some((key, _)) = NETWORK.iter().find(|(cap, _)| capability(s, cap)) {
                select_network(s, key);
            }
            return;
        }
        "manual" => ["hotkey", "manual"]
            .into_iter()
            .find(|key| capability(s, key))
            .map(|key| (key, "", "")),
        "schedule" if capability(s, "schedule") => Some(("schedule", "", "")),
        "bluetooth" if capability(s, "bluetooth.far") => Some(("bluetooth", "", "")),
        _ => None,
    };
    if let Some((kind, field, value)) = choice {
        s.update_trigger_type(kind);
        if !field.is_empty() {
            s.automation_draft["trigger"][field] = json!(value);
        }
        if kind == "bluetooth" {
            set_ble_number(s, "durationSeconds", 15);
        }
    }
}

fn choose_category(s: &State, t: Theme, current: &str) -> El {
    let selected = match current {
        "device" | "transfer" => "network",
        "hotkey" => "manual",
        kind => kind,
    };
    let mut container = col().w_full().gap(10.0).label(s.tr("触发类型"));
    let columns = if t.width - t.sidebar_width < 645.0 {
        5
    } else {
        7
    };
    for group in CATEGORIES.chunks(columns) {
        container = container.child(row().w_full().gap(10.0).children(group.iter().map(
            |&(kind, title, glyph)| {
                let active = selected == kind;
                let color = if active { t.accent_text } else { t.secondary };
                col()
                    .size(90.0, 83.0)
                    .grow(1.0)
                    .min_w(65.0)
                    .items_center()
                    .justify_center()
                    .gap(6.0)
                    .radius(8.0)
                    .fill(if active { t.accent_soft } else { t.surface })
                    .tint_motion()
                    .hover(if active { t.accent_soft } else { t.hover })
                    .jelly()
                    .border(
                        1.0,
                        if active {
                            t.accent.alpha(0.40)
                        } else {
                            t.border
                        },
                    )
                    .role("button")
                    .label(s.tr(title))
                    .child(icon(glyph, 22.0, color, false))
                    .child(label_text(s.tr(title), 13.0, 500.0, color))
                    .on_press(move |s: &mut State| change_category(s, kind))
            },
        )));
    }
    container
}

pub(super) fn trigger(s: &State, t: Theme) -> El {
    let current = str_at(trigger_value(s), "type");
    let editor = match current {
        "application" => application(s, t),
        "schedule" => schedule(s, t),
        "system" => event_choices(s, t, "system", "event", &SYSTEM, "Desktop"),
        "presence" => event_choices(s, t, "presence", "state", &PRESENCE, "Eye").child(note(
            s,
            t,
            "需要先在眼动设置中录入本机用户。",
        )),
        "device" | "transfer" => network(s, t),
        "bluetooth" => bluetooth(s, t),
        _ => manual(s, t),
    };
    let kind = current.to_owned();
    col()
        .w_full()
        .min_w(0.0)
        .gap(22.0)
        .child(choose_category(s, t, current))
        .child(editor.key(format!("criteria-editor-{current}")).fold_in())
        .child(
            el().key(format!("criteria-mounted-{current}"))
                .size(0.0, 0.0)
                .on_mount(|s: &mut State, _| enter(s))
                .on_unmount(move |s: &mut State, _| {
                    if s.page == Page::Automations
                        && s.datum(ACTIVE).as_str() == Some(kind.as_str())
                    {
                        leave(s);
                    }
                }),
        )
}

fn event_choices(
    s: &State,
    t: Theme,
    kind: &'static str,
    field: &'static str,
    choices: &[(&'static str, &str)],
    icon: &str,
) -> El {
    choice_grid(
        choices
            .iter()
            .map(|&(key, title)| {
                let id = format!("{kind}.{key}");
                let enabled = capability(s, &id);
                let detail = if kind == "presence" {
                    s.tr("状态稳定后触发；原始人脸特征不会写入自动化。")
                } else if !enabled {
                    list(s.datum("automation_capabilities"))
                        .iter()
                        .find(|item| item["id"] == id)
                        .and_then(|item| item["reason"].as_str())
                        .map_or_else(|| s.tr("当前系统不支持"), |reason| s.tr(reason))
                } else {
                    String::new()
                };
                choice_card(
                    t,
                    s.tr(title),
                    detail,
                    icon,
                    trigger_value(s)[field] == key,
                    enabled,
                    move |s| s.automation_draft["trigger"][field] = json!(key),
                )
            })
            .collect(),
    )
}

fn toggle_value(list: &mut Value, value: Value) {
    if let Some(items) = list.as_array_mut() {
        if items.contains(&value) {
            items.retain(|item| *item != value);
        } else {
            items.push(value);
        }
    }
}

fn trigger_app_identity(app: &Value) -> Value {
    let mut identity = app_identity(app);
    if str_at(app, "identifier").is_empty() {
        identity["id"] = json!(str_at(app, "path").replace('\\', "/").to_lowercase());
    }
    identity
}

fn application(s: &State, t: Theme) -> El {
    let entries = APPS
        .iter()
        .map(|(key, title)| {
            let enabled = capability(s, &format!("application.{key}"));
            (
                key.to_string(),
                s.tr(title)
                    + &if enabled {
                        String::new()
                    } else {
                        s.tr(" · 当前环境不支持")
                    },
                enabled,
            )
        })
        .collect();
    let selected = list(&trigger_value(s)["apps"]);
    let query = s.field_text("automation-app-search").to_lowercase();
    let mut list_el = col().w_full();
    let mut count = 0;
    for app in list(s.datum("installed-apps")).iter().filter(|app| {
        format!("{} {}", str_at(app, "name"), str_at(app, "path"))
            .to_lowercase()
            .contains(&query)
    }) {
        let identity = trigger_app_identity(app);
        let app_id = str_at(&identity, "id").to_owned();
        if app_id.is_empty() {
            continue;
        }
        let name = str_at(app, "name");
        let path = str_at(app, "path").to_owned();
        let active = selected.iter().any(|item| item["id"] == app_id);
        let key = format!("app-icon:{path}");
        let visual = s
            .datum(&key)
            .as_str()
            .and_then(|value| data_image(value, [28.0, 28.0]))
            .unwrap_or_else(|| icon("AppWindow", 26.0, t.secondary, false));
        let mut item = option_row(t, name, &path, visual, active, true, move |s| {
            let apps = &mut s.automation_draft["trigger"]["apps"];
            if let Some(apps) = apps.as_array_mut() {
                if apps.iter().any(|value| value["id"] == app_id) {
                    apps.retain(|item| item["id"] != app_id);
                } else {
                    apps.push(identity.clone());
                }
            }
        })
        .key(format!("criteria-installed-{path}"));
        if count < 16 && !path.is_empty() && !s.data.contains_key(&key) {
            item = item.on_mount(move |s: &mut State, _| {
                s.store(&key, Value::Null);
                s.call(&key, "get_installed_app_icon", json!({"path":path}));
            });
        }
        count += 1;
        list_el = list_el.child(item).child(line(t));
    }
    if count == 0 {
        list_el = list_el.child(
            copy(
                t,
                s.tr(if query.is_empty() {
                    "没有可选应用。请确认应用已安装后重新加载页面。"
                } else {
                    "没有找到匹配的应用"
                }),
            )
            .padding(14.0),
        );
    }
    let mut body = col()
        .w_full()
        .gap(15.0)
        .child(labeled(
            t,
            s.tr("何时触发"),
            picker(
                t,
                "criteria-application-event".into(),
                s.tr("何时触发"),
                str_at(trigger_value(s), "event"),
                entries,
                |s, value| s.automation_draft["trigger"]["event"] = json!(value),
            ),
        ))
        .child(
            row()
                .justify_between()
                .center_y()
                .child(strong(t, s.tr("选择应用")))
                .child(copy(t, s.tr("任意一个匹配即可"))),
        )
        .child(search_box(
            s,
            t,
            "automation-app-search",
            s.tr("搜索已安装应用"),
        ))
        .child(
            col()
                .w_full()
                .border(1.0, t.border)
                .radius(8.0)
                .child(scroller(list_el).max_h(260.0)),
        );
    for apps in selected.chunks(3) {
        body = body.child(row().gap(6.0).children(apps.iter().map(|app| {
            let id = str_at(app, "id").to_owned();
            segment(t, format!("{} ×", str_at(app, "name")), true, move |s| {
                if let Some(apps) = s.automation_draft["trigger"]["apps"].as_array_mut() {
                    apps.retain(|app| app["id"] != id);
                }
            })
        })));
    }
    body.child(note(
        s,
        t,
        "按应用身份识别，不读取窗口标题。切换同一应用的窗口不会重复触发。",
    ))
}

fn option_row(
    t: Theme,
    title: &str,
    subtitle: &str,
    symbol: El,
    chosen: bool,
    enabled: bool,
    set: impl Fn(&mut State) + 'static,
) -> El {
    row()
        .w_full()
        .min_h(62.0)
        .px(12.0)
        .py(8.0)
        .gap(11.0)
        .center_y()
        .fill(if chosen { t.accent_soft } else { t.surface })
        .hover(t.hover)
        .role("button")
        .label(title)
        .disabled(!enabled)
        .opacity(if enabled { 1.0 } else { 0.50 })
        .child(symbol)
        .child(
            col()
                .grow(1.0)
                .min_w(0.0)
                .gap(3.0)
                .child(
                    label_text(
                        title,
                        13.0,
                        500.0,
                        if chosen { t.accent_text } else { t.text },
                    )
                    .max_lines(1),
                )
                .child(label_text(subtitle, 11.0, 400.0, t.muted).max_lines(1)),
        )
        .child(if chosen {
            icon("CheckCircle", 21.0, t.accent, true)
        } else {
            el()
        })
        .on_press(move |s: &mut State| {
            if enabled {
                set(s)
            }
        })
}

fn weekdays(
    s: &State,
    t: Theme,
    value: &Value,
    change: impl Fn(&mut State, Value) + Copy + 'static,
) -> El {
    let labels = ["周一", "周二", "周三", "周四", "周五", "周六", "周日"];
    row()
        .w_full()
        .gap(8.0)
        .children(labels.into_iter().enumerate().map(|(index, name)| {
            let day = json!(index + 1);
            let selected = list(value).contains(&day);
            let mut days = value.clone();
            toggle_value(&mut days, day);
            if let Some(days) = days.as_array_mut() {
                days.sort_by_key(Value::as_u64);
            }
            row()
                .size(43.0, 38.0)
                .center_y()
                .justify_center()
                .radius(7.0)
                .border(
                    1.0,
                    if selected {
                        t.accent.alpha(0.45)
                    } else {
                        t.border
                    },
                )
                .fill(if selected { t.accent_soft } else { t.surface })
                .hover(t.hover)
                .role("button")
                .label(s.tr(name))
                .child(label_text(
                    s.tr(name),
                    12.0,
                    500.0,
                    if selected { t.accent_text } else { t.text },
                ))
                .on_press(move |s: &mut State| change(s, days.clone()))
        }))
}

fn schedule(s: &State, t: Theme) -> El {
    let trigger = trigger_value(s);
    let data = s.datum(SCHEDULE);
    let display = if let Some(value) = data["next"].as_str() {
        let zone = s.field_text("automation-timezone");
        let formatted = chrono::DateTime::parse_from_rfc3339(value)
            .ok()
            .zip(zone.parse::<chrono_tz::Tz>().ok())
            .map_or_else(
                || value.to_owned(),
                |(date, zone)| date.with_timezone(&zone).format("%m/%d %H:%M").to_string(),
            );
        format!("{formatted} · {zone}")
    } else {
        data["error"]
            .as_str()
            .map_or_else(|| s.tr("请填写有效时间、日期和时区"), |error| s.tr(error))
    };
    let mut radios = col()
        .w_full()
        .gap(5.0)
        .padding(12.0)
        .radius(8.0)
        .border(1.0, t.border)
        .child(strong(t, s.tr("电脑休眠或 ArcRelay 未运行，错过时间时")));
    for (value, title, tip) in [
        (false, "跳过这一次", "等到下一个计划时间再运行。"),
        (
            true,
            "恢复后补跑一次",
            "错过多次也只补一次，仍检查附加条件。",
        ),
    ] {
        radios = radios.child(choice_card(
            t,
            s.tr(title),
            s.tr(tip),
            if flag(trigger, "catchUp") == value {
                "CheckCircle"
            } else {
                "Clock"
            },
            flag(trigger, "catchUp") == value,
            true,
            move |s| s.automation_draft["trigger"]["catchUp"] = json!(value),
        ));
    }
    col()
        .w_full()
        .gap(12.0)
        .child(columns(
            labeled(
                t,
                s.tr("运行时间"),
                field(s, t, "automation-time", "09:00", false)
                    .on_input_change(|s: &mut State, _| schedule_changed(s)),
            ),
            labeled(
                t,
                s.tr("固定时区"),
                field(s, t, "automation-timezone", "Asia/Shanghai", false)
                    .on_input_change(|s: &mut State, _| schedule_changed(s)),
            ),
        ))
        .child(
            row()
                .w_full()
                .justify_between()
                .center_y()
                .child(strong(t, s.tr("重复日期")))
                .child(selection(
                    s,
                    t,
                    &Value::Null,
                    &[("work", "工作日"), ("all", "每天")],
                    |s, value| {
                        s.automation_draft["trigger"]["weekdays"] = if value == "work" {
                            json!([1, 2, 3, 4, 5])
                        } else {
                            json!([1, 2, 3, 4, 5, 6, 7])
                        };
                        schedule_changed(s);
                    },
                )),
        )
        .child(weekdays(s, t, &trigger["weekdays"], |s, days| {
            s.automation_draft["trigger"]["weekdays"] = days;
            schedule_changed(s);
        }))
        .child(
            col()
                .padding(11.0)
                .gap(4.0)
                .radius(8.0)
                .fill(t.accent_soft)
                .child(strong(t, s.tr("下一次运行")))
                .child(copy(t, display)),
        )
        .child(radios)
        .child(note(
            s,
            t,
            "时间跟随固定时区，不随电脑切换时区改变。夏令时由调度服务处理。",
        ))
}

fn paired(s: &State) -> &[Value] {
    list(&s.desktop["pairedDevices"])
}

fn parse_extensions(value: &str) -> Vec<String> {
    value
        .split([',', '，'])
        .map(|word| word.trim().trim_start_matches('.').to_lowercase())
        .filter(|word| !word.is_empty())
        .collect()
}

fn network(s: &State, t: Theme) -> El {
    let trigger = trigger_value(s);
    let transfer = trigger["type"] == "transfer";
    let event = if transfer {
        if flag(trigger, "received") {
            "transfer.received"
        } else {
            "transfer.sent"
        }
    } else if flag(trigger, "connected") {
        "device.connected"
    } else {
        "device.disconnected"
    };
    let devices = list(&trigger["deviceIds"]);
    let mut body = col()
        .w_full()
        .gap(10.0)
        .child(labeled(
            t,
            s.tr("何时触发"),
            picker(
                t,
                "criteria-network-event".into(),
                s.tr("何时触发"),
                event,
                options(s, &NETWORK),
                select_network,
            ),
        ))
        .child(
            row()
                .justify_between()
                .center_y()
                .child(strong(t, s.tr("设备范围")))
                .child(button(
                    t,
                    s.tr("任意已配对设备"),
                    Button::Quiet,
                    |s| s.automation_draft["trigger"]["deviceIds"] = json!([]),
                )),
        )
        .child(copy(
            t,
            s.tr(if devices.is_empty() {
                "未限定设备：匹配任意已配对设备。"
            } else {
                "仅以下设备，任意一个匹配即可。"
            }),
        ));
    if paired(s).is_empty() {
        body = body.child(note(
            s,
            t,
            "尚无已配对设备。可先保存，配对设备后再指定范围。",
        ));
    }
    let rows = paired(s)
        .iter()
        .map(|device| {
            let id = device["id"].clone();
            choice_card(
                t,
                str_at(device, "name").into(),
                String::new(),
                "Devices",
                devices.contains(&id),
                true,
                move |s| toggle_value(&mut s.automation_draft["trigger"]["deviceIds"], id.clone()),
            )
        })
        .collect();
    body = body.child(choice_grid(rows));
    for id in devices
        .iter()
        .filter(|id| !paired(s).iter().any(|device| device["id"] == **id))
    {
        let remove = id.clone();
        body = body.child(
            row()
                .gap(8.0)
                .center_y()
                .child(copy(
                    t,
                    format!(
                        "{} {}",
                        s.tr("设备已解除配对："),
                        id.as_str().unwrap_or_default()
                    ),
                ))
                .child(button(t, s.tr("移除"), Button::Quiet, move |s| {
                    toggle_value(
                        &mut s.automation_draft["trigger"]["deviceIds"],
                        remove.clone(),
                    )
                })),
        );
    }
    if transfer {
        body = body
            .child(labeled(
                t,
                s.tr("文件类型"),
                field(
                    s,
                    t,
                    EXTENSIONS,
                    s.tr("全部类型；例如 pdf, png, docx"),
                    false,
                )
                .on_input_change(|s: &mut State, _| {
                    s.automation_draft["trigger"]["fileKinds"] =
                        json!(parse_extensions(s.field_text(EXTENSIONS)));
                }),
            ))
            .child(copy(t, s.tr("可选，以逗号分隔扩展名")));
    }
    body
}

fn capture_hotkey(s: &mut State, event: &KeyEvent, tx: &mut Tx) -> bool {
    let mods = event.mods;
    let modified = mods.ctrl || mods.cmd || mods.alt;
    if !modified && (event.key == Key::Tab || (event.key == Key::Escape && !mods.shift)) {
        return false;
    }
    if tx.key_repeat() {
        return true;
    }
    if !modified && !mods.shift && matches!(event.key, Key::Backspace | Key::Delete) {
        s.field("automation-shortcut", "");
        s.data.remove("criteria-shortcut-error");
        return true;
    }
    if !modified {
        s.store(
            "criteria-shortcut-error",
            json!(s.tr("请同时按下 Ctrl、Alt 或 Command / Super 与另一个按键。")),
        );
        return true;
    }
    let key = tx
        .physical_key()
        .map(|key| format!("{key:?}"))
        .or_else(|| match &event.key {
            Key::Text(value) if value == " " => Some("Space".into()),
            Key::Text(value) if value.chars().count() == 1 => Some(value.to_ascii_uppercase()),
            Key::Command(value) => Some(value.to_ascii_uppercase().to_string()),
            Key::Function(n) => Some(format!("F{n}")),
            _ => None,
        });
    if let Some(key) = key {
        if matches!(
            key.as_str(),
            "ControlLeft"
                | "ControlRight"
                | "SuperLeft"
                | "SuperRight"
                | "MetaLeft"
                | "MetaRight"
                | "AltLeft"
                | "AltRight"
                | "ShiftLeft"
                | "ShiftRight"
        ) {
            return true;
        }
        let mut parts = Vec::new();
        if mods.ctrl {
            parts.push("Ctrl");
        }
        if mods.cmd {
            parts.push("Super");
        }
        if mods.alt {
            parts.push("Alt");
        }
        if mods.shift {
            parts.push("Shift");
        }
        parts.push(&key);
        s.field("automation-shortcut", parts.join("+"));
        s.data.remove("criteria-shortcut-error");
    } else {
        s.store(
            "criteria-shortcut-error",
            json!(s.tr("无法识别此按键，请尝试其他组合键。")),
        );
    }
    true
}

fn manual(s: &State, t: Theme) -> El {
    let active = trigger_value(s)["type"] == "hotkey";
    let mut body = col().w_full().gap(11.0).child(columns(
        choice_card(
            t,
            s.tr("全局快捷键"),
            String::new(),
            "Keyboard",
            active,
            true,
            |s| s.update_trigger_type("hotkey"),
        ),
        choice_card(
            t,
            s.tr("手动运行"),
            String::new(),
            "Keyboard",
            !active,
            true,
            |s| s.update_trigger_type("manual"),
        ),
    ));
    if active {
        body=body.child(labeled(t,s.tr("录入快捷键"),
            field(s,t,"automation-shortcut",s.tr("点击后按下组合键"),false).read_only(true)
                .on_input_key(capture_hotkey)))
            .child(note(s,t,"使用 Command / Control / Option 等修饰键。Backspace 清除，Tab 移动焦点。保存时检查快捷键占用。"));
        if let Some(error) = s.datum("criteria-shortcut-error").as_str() {
            body = body.child(error_text(t, error));
        }
        body
    } else {
        body.child(note(
            s,
            t,
            "由你在 ArcRelay 中手动发起，不会在后台自动触发。",
        ))
    }
}

fn error_text(t: Theme, error: &str) -> El {
    label_text(error, 13.0, 500.0, t.danger).wrap()
}

fn add_condition(s: &mut State, kind: &str) {
    if list(&s.automation_draft["conditions"]).len() >= 16 {
        return;
    }
    let value = match kind {
        "timeRange" => {
            json!({"type":kind,"weekdays":[1,2,3,4,5],"start":"09:00","end":"18:00","timezone":local_timezone()})
        }
        "applicationRunning" => {
            if s.datum("installed-apps").is_null() {
                s.call(
                    "installed-apps",
                    "list_installed_apps",
                    json!({"refresh":false}),
                );
            }
            json!({"type":kind,"app":{"id":"","name":"","path":""},"running":true})
        }
        "deviceConnected" => json!({"type":kind,"deviceId":"","connected":true}),
        "presence" => json!({"type":kind,"state":"ownerPresent"}),
        _ => return,
    };
    s.add_condition(value);
}

fn remove_condition(s: &mut State, index: usize) {
    s.sync_automation();
    if let Some(values) = s.automation_draft["conditions"].as_array_mut()
        && index < values.len()
    {
        values.remove(index);
    }
    s.prepare_step_fields();
}

pub(super) fn conditions(s: &State, t: Theme) -> El {
    let entries = list(&s.automation_draft["conditions"]);
    let mut content = col().w_full().gap(16.0).pt(9.0).child(note(
        s,
        t,
        "可选。必须全部满足才运行；不满足会记录“未运行”。",
    ));
    for (index, condition) in entries.iter().enumerate() {
        let kind = str_at(condition, "type");
        if index > 0 {
            content = content.child(label_text(s.tr("并且"), 12.0, 600.0, t.secondary).px(8.0));
        }
        let title = CONDITIONS
            .iter()
            .find(|(key, _)| *key == kind)
            .map_or(kind, |(_, title)| title);
        let remove_label = format!("{} {}", s.tr("移除条件"), index + 1);
        let form = match kind {
            "timeRange" => condition_time(s, t, index, condition),
            "applicationRunning" => condition_app(s, t, index, condition),
            "deviceConnected" => condition_device(s, t, index, condition),
            "presence" => col()
                .gap(8.0)
                .child(labeled(
                    t,
                    s.tr("要求状态"),
                    picker(
                        t,
                        condition_key(index, "presence"),
                        s.tr("在场状态"),
                        str_at(condition, "state"),
                        options(s, &PRESENCE),
                        move |s, value| {
                            s.automation_draft["conditions"][index]["state"] = json!(value)
                        },
                    ),
                ))
                .child(note(
                    s,
                    t,
                    "状态由本机摄像头处理，只使用分类结果，不读取或同步人脸特征。",
                )),
            _ => el(),
        };
        content = content.child(
            col()
                .radius(8.0)
                .border(1.0, t.border)
                .fill(t.surface)
                .w_full()
                .padding(16.0)
                .gap(16.0)
                .child(
                    row()
                        .w_full()
                        .justify_between()
                        .center_y()
                        .child(strong(t, s.tr(title)))
                        .child(
                            row()
                                .size(28.0, 28.0)
                                .center_y()
                                .justify_center()
                                .radius(6.0)
                                .hover(t.hover)
                                .role("button")
                                .label(remove_label)
                                .child(icon("Trash", 18.0, t.danger, false))
                                .on_press(move |s: &mut State| remove_condition(s, index)),
                        ),
                )
                .child(form),
        );
    }
    let kind = s
        .datum("criteria-condition-kind")
        .as_str()
        .unwrap_or("timeRange");
    content.child(
        row()
            .w_full()
            .gap(10.0)
            .center_y()
            .child(
                picker(
                    t,
                    "criteria-condition-kind".into(),
                    s.tr("新增条件类型"),
                    kind,
                    options(s, &CONDITIONS),
                    |s, value| s.store("criteria-condition-kind", json!(value)),
                )
                .w(230.0),
            )
            .child(
                button_icon(t, s.tr("添加条件"), Button::Secondary, "Plus", |s| {
                    let kind = s
                        .datum("criteria-condition-kind")
                        .as_str()
                        .unwrap_or("timeRange")
                        .to_owned();
                    add_condition(s, &kind);
                })
                .disabled(entries.len() >= 16),
            ),
    )
}

fn condition_time(s: &State, t: Theme, index: usize, condition: &Value) -> El {
    let start = condition_key(index, "start");
    let end = condition_key(index, "end");
    let overnight = match (
        chrono::NaiveTime::parse_from_str(s.field_text(&start), "%H:%M"),
        chrono::NaiveTime::parse_from_str(s.field_text(&end), "%H:%M"),
    ) {
        (Ok(start), Ok(end)) => end <= start,
        _ => false,
    };
    let end_label = s.tr("结束时间")
        + &if overnight {
            s.tr("（次日）")
        } else {
            String::new()
        };
    col()
        .w_full()
        .gap(36.0)
        .child(weekdays(s, t, &condition["weekdays"], move |s, days| {
            s.automation_draft["conditions"][index]["weekdays"] = days
        }))
        .child(columns(
            labeled(t, s.tr("开始时间"), time_field(s, t, start, "09:00")),
            labeled(t, end_label, time_field(s, t, end, "18:00")),
        ))
        .child(labeled(
            t,
            s.tr("固定时区"),
            keyed_field(
                s,
                t,
                condition_key(index, "timezone"),
                "Asia/Shanghai".into(),
                false,
            )
            .h(44.0)
            .align_y(rune::Align::Center),
        ))
}

fn condition_app(s: &State, t: Theme, index: usize, condition: &Value) -> El {
    let selected = str_at(&condition["app"], "id");
    let mut apps = vec![(String::new(), s.tr("选择已安装应用"), true)];
    for app in list(s.datum("installed-apps")) {
        let identity = trigger_app_identity(app);
        let key = str_at(&identity, "id");
        if !key.is_empty() && !apps.iter().any(|(id, _, _)| id == key) {
            apps.push((key.into(), str_at(app, "name").into(), true));
        }
    }
    if !selected.is_empty() && !apps.iter().any(|(id, _, _)| id == selected) {
        apps.insert(
            1,
            (
                selected.into(),
                format!(
                    "{}{}",
                    str_at(&condition["app"], "name"),
                    s.tr("（需要重新选择）")
                ),
                false,
            ),
        );
    }
    columns(
        labeled(
            t,
            s.tr("应用"),
            picker(
                t,
                condition_key(index, "app"),
                s.tr("应用"),
                selected,
                apps,
                move |s, value| {
                    let selected = if value.is_empty() {
                        Some(json!({"id":"","name":"","path":""}))
                    } else {
                        list(s.datum("installed-apps"))
                            .iter()
                            .map(trigger_app_identity)
                            .find(|app| app["id"] == value)
                    };
                    if let Some(app) = selected {
                        s.automation_draft["conditions"][index]["app"] = app;
                    }
                },
            ),
        )
        .on_mount(|s: &mut State, _| {
            if s.datum("installed-apps").is_null() {
                s.call(
                    "installed-apps",
                    "list_installed_apps",
                    json!({"refresh":false}),
                );
            }
        }),
        labeled(
            t,
            s.tr("要求状态"),
            picker(
                t,
                condition_key(index, "running"),
                s.tr("要求状态"),
                if flag(condition, "running") {
                    "true"
                } else {
                    "false"
                },
                options(s, &[("true", "正在运行"), ("false", "未运行")]),
                move |s, value| {
                    s.automation_draft["conditions"][index]["running"] = json!(value == "true")
                },
            ),
        ),
    )
}

fn condition_device(s: &State, t: Theme, index: usize, condition: &Value) -> El {
    let current = str_at(condition, "deviceId");
    let mut devices = vec![(String::new(), s.tr("选择已配对设备"), true)];
    devices.extend(
        paired(s)
            .iter()
            .map(|device| (id(device), str_at(device, "name").to_owned(), true)),
    );
    if !current.is_empty() && !devices.iter().any(|(id, _, _)| id == current) {
        devices.insert(1, (current.into(), s.tr("设备已解除配对"), false));
    }
    col()
        .w_full()
        .gap(8.0)
        .child(columns(
            labeled(
                t,
                s.tr("设备"),
                picker(
                    t,
                    condition_key(index, "device"),
                    s.tr("设备"),
                    current,
                    devices,
                    move |s, value| {
                        s.automation_draft["conditions"][index]["deviceId"] = json!(value)
                    },
                ),
            ),
            labeled(
                t,
                s.tr("要求状态"),
                picker(
                    t,
                    condition_key(index, "connected"),
                    s.tr("要求状态"),
                    if flag(condition, "connected") {
                        "true"
                    } else {
                        "false"
                    },
                    options(s, &[("true", "已连接"), ("false", "未连接")]),
                    move |s, value| {
                        s.automation_draft["conditions"][index]["connected"] =
                            json!(value == "true")
                    },
                ),
            ),
        ))
        .child(note(s, t, "这是运行所需的条件，不是设备当前的实时状态。"))
}

fn set_ble_number(s: &mut State, key: &str, value: u64) {
    s.automation_draft["trigger"]["config"][key] = if value == 0 {
        Value::Null
    } else {
        json!(value)
    };
    let field = if key == "durationSeconds" {
        "automation-bluetooth-seconds"
    } else {
        "automation-bluetooth-loss"
    };
    s.field(
        field,
        if value == 0 {
            String::new()
        } else {
            value.to_string()
        },
    );
    stop_test(s);
}

fn choose_ble(s: &mut State, id: &str) {
    let selected = list(&s.datum(BLE)["snapshot"]["devices"])
        .iter()
        .find(|device| device["id"] == id && flag(device, "readable"))
        .map(|value| str_at(value, "name").to_owned());
    if let Some(name) = selected {
        if config(s)["deviceId"] == id {
            return;
        }
        let config = &mut s.automation_draft["trigger"]["config"];
        config["deviceId"] = json!(id);
        config["deviceName"] = json!(name);
        config["calibration"] = Value::Null;
        stop_test(s);
    }
}

fn bluetooth(s: &State, t: Theme) -> El {
    let config = config(s);
    let data = s.datum(BLE);
    let snapshot = &data["snapshot"];
    let query = s.field_text("criteria-bluetooth-search").to_lowercase();
    let mut rows = col().w_full();
    let selected_id = str_at(config, "deviceId");
    let mut count = 0;
    let devices = list(&snapshot["devices"]);
    for device in devices.iter().filter(|device| {
        format!("{} {}", str_at(device, "name"), str_at(device, "id"))
            .to_lowercase()
            .contains(&query)
    }) {
        let key = id(device);
        let readable = flag(device, "readable");
        let signal = device["rssi"]
            .as_i64()
            .map_or_else(String::new, |rssi| format!(" · {rssi} dBm"));
        let detail = format!(
            "{key} · {}{signal}",
            s.tr(if readable {
                "信号可读取"
            } else {
                "等待新信号"
            })
        );
        rows = rows
            .child(option_row(
                t,
                str_at(device, "name"),
                &detail,
                icon("Bluetooth", 24.0, t.secondary, false),
                selected_id == key,
                readable,
                move |s| choose_ble(s, &key),
            ))
            .child(line(t));
        count += 1;
    }
    if count == 0 {
        let text = match str_at(snapshot, "status") {
            "unavailable" => "蓝牙不可用，检测已暂停",
            _ if !query.is_empty() => "没有匹配的蓝牙设备",
            "scanning" => "暂未发现设备。请将设备靠近电脑并保持 BLE 广播。",
            _ => "正在准备蓝牙扫描…",
        };
        rows = rows.child(copy(t, s.tr(text)).padding(14.0));
    }
    let testing = data["session"].is_string();
    let mut body = col()
        .w_full()
        .gap(10.0)
        .child(labeled(
            t,
            s.tr("何时触发"),
            picker(
                t,
                "criteria-bluetooth-event".into(),
                s.tr("何时触发"),
                "far",
                options(s, &[("far", "设备持续远离")]),
                |_, _| {},
            ),
        ))
        .child(
            row()
                .justify_between()
                .center_y()
                .child(strong(t, s.tr("选择蓝牙设备")))
                .child(copy(t, s.tr("选择一台随身设备"))),
        )
        .child(search_box(
            s,
            t,
            "criteria-bluetooth-search",
            s.tr("搜索蓝牙设备"),
        ))
        .child(
            scroller(rows)
                .max_h(260.0)
                .border(1.0, t.border)
                .radius(8.0),
        )
        .child(note(
            s,
            t,
            "仅支持能持续读取信号的 BLE 设备。手机开启蓝牙不保证可被检测；锁屏或后台时请先测试。",
        ));
    if let Some(error) = snapshot["error"]
        .as_str()
        .or_else(|| data["error"].as_str())
    {
        body = body.child(error_text(t, error));
    }
    if !selected_id.is_empty() {
        let device = devices.iter().find(|device| device["id"] == selected_id);
        let signal = device
            .and_then(|device| device["rssi"].as_i64())
            .map_or_else(|| s.tr("暂无新信号"), |rssi| format!("{rssi} dBm"));
        let boundary = config["calibration"]["farRssi"]
            .as_i64()
            .map(|value| value + 3);
        body = body
            .child(
                row()
                    .justify_between()
                    .center_y()
                    .child(strong(t, str_at(config, "deviceName")))
                    .child(copy(t, format!("{}：{signal}", s.tr("当前信号")))),
            )
            .child(signal_plot(
                s,
                t,
                device.map_or(&[], |device| list(&device["history"])),
                boundary,
            ))
            .child(
                row()
                    .justify_between()
                    .center_y()
                    .child(copy(
                        t,
                        format!(
                            "{}：{}",
                            s.tr("离开边界"),
                            boundary.map_or_else(|| s.tr("尚未校准"), |rssi| format!("{rssi} dBm"))
                        ),
                    ))
                    .child(
                        button(
                            t,
                            s.tr(if boundary.is_some() {
                                "重新校准"
                            } else {
                                "开始校准"
                            }),
                            Button::Secondary,
                            open_calibration,
                        )
                        .disabled(
                            testing || !device.is_some_and(|device| flag(device, "readable")),
                        ),
                    ),
            );
    }
    let duration = [5, 10, 15, 30, 60, 120, 300]
        .map(|value| (value.to_string(), format!("{value} {}", s.tr("秒")), true))
        .to_vec();
    let mut loss = vec![("0".into(), s.tr("不触发，仅显示信号丢失"), true)];
    loss.extend([15, 30, 60, 120, 300].map(|value| {
        (
            value.to_string(),
            format!("{value} {}", s.tr("秒后触发")),
            true,
        )
    }));
    body = body
        .child(columns(
            labeled(
                t,
                s.tr("持续时间"),
                picker(
                    t,
                    "criteria-bluetooth-duration".into(),
                    s.tr("持续时间"),
                    &num(config, "durationSeconds").to_string(),
                    duration,
                    |s, value| {
                        if let Ok(value) = value.parse() {
                            set_ble_number(s, "durationSeconds", value);
                        }
                    },
                ),
            ),
            labeled(
                t,
                s.tr("设备信号消失时"),
                picker(
                    t,
                    "criteria-bluetooth-loss".into(),
                    s.tr("设备信号消失时"),
                    &num(config, "signalLossSeconds").to_string(),
                    loss,
                    |s, value| {
                        if let Ok(value) = value.parse() {
                            set_ble_number(s, "signalLossSeconds", value);
                        }
                    },
                ),
            ),
        ))
        .child(note(
            s,
            t,
            "信号恢复会取消远离计时。蓝牙关闭或权限失效时暂停检测，不触发动作。",
        ));
    if !config["signalLossSeconds"].is_null() {
        body = body.child(note(
            s,
            t,
            "手机省电、停止广播也可能造成信号丢失，请先检测效果。",
        ));
    }
    body = body.child(
        row()
            .center_y()
            .gap(10.0)
            .child(
                button_icon(
                    t,
                    s.tr(if testing {
                        "停止检测"
                    } else {
                        "检测触发条件"
                    }),
                    Button::Secondary,
                    if testing { "Stop" } else { "Play" },
                    toggle_test,
                )
                .disabled(selected_id.is_empty() || config["calibration"].is_null()),
            )
            .child(copy(t, s.tr("只检测，不执行动作"))),
    );
    if testing {
        let state = str_at(&data["detection"], "state");
        let status = match state {
            "near" => "设备在附近，等待离开",
            "leaving" => "持续远离计时中",
            "far" => "已满足触发条件，本次没有执行动作",
            "triggered" => "本次离开已检测到，返回附近后可再次检测",
            "signalLost" => "已满足信号丢失条件，本次没有执行动作",
            "noSignal" => "没有新信号，远离计时已取消",
            "unavailable" => "蓝牙不可用，检测已暂停",
            _ => "请将设备带到座位，稳定停留 3 秒",
        };
        let mut text = s.tr(status);
        if state == "leaving" {
            text.push_str(&format!(
                " · {} / {} {}",
                num(&data["detection"], "elapsedSeconds"),
                num(config, "durationSeconds"),
                s.tr("秒")
            ));
        }
        body = body.child(copy(t, text));
    }
    body.child(note(
        s,
        t,
        "校准和检测期间暂停本条自动化，结束后 15 秒内恢复。其他已启用规则仍会运行。",
    ))
}

fn signal_plot(s: &State, t: Theme, samples: &[Value], boundary: Option<i64>) -> El {
    let values: Vec<_> = samples.iter().filter_map(Value::as_i64).collect();
    let mut scene = rune::VectorScene::new(540.0, 100.0);
    let y = |rssi: i64| (8.0 + (-20 - rssi) as f32 / 90.0 * 84.0).clamp(1.0, 99.0);
    if let Some(boundary) = boundary {
        let y = y(boundary);
        let dashes = (0..540)
            .step_by(8)
            .map(|x| format!("M{x} {y}h4v1h-4Z"))
            .collect::<String>();
        scene =
            scene.shape(rune::VectorShape::svg(&dashes).fill_color(rune::hex("#b67221").unwrap()));
    }
    let count = values.len().saturating_sub(1).max(1) as f32;
    let mut path = String::new();
    for (index, pair) in values.windows(2).enumerate() {
        let x = index as f32 * 540.0 / count;
        let next = (index + 1) as f32 * 540.0 / count;
        let (y1, y2) = (y(pair[0]), y(pair[1]));
        path.push_str(&format!("M{x} {y1}L{next} {y2}v2L{x} {}Z", y1 + 2.0));
    }
    if !path.is_empty() {
        scene = scene.shape(rune::VectorShape::svg(&path).fill_color(t.accent));
    }
    el().w_full()
        .h(100.0)
        .label(s.tr("最近信号趋势；数值见上方实时读数"))
        .shape(scene.sample_shape_in([540.0, 100.0], 0.0, rune::VectorFit::Contain))
}

fn patch_data(s: &mut State, key: &str, fields: Value) {
    let mut value = s.datum(key).clone();
    if !value.is_object() {
        value = json!({});
    }
    if let (Some(data), Some(fields)) = (value.as_object_mut(), fields.as_object()) {
        data.extend(fields.clone());
    }
    s.store(key, value);
}

fn request(s: &mut State, lane: &str, key: &str, command: &str, args: Value) {
    let tag = format!("{PREFIX}{lane}:{}", uuid::Uuid::new_v4());
    patch_data(s, key, json!({lane:tag}));
    s.call(tag, command, args);
}

fn enter(s: &mut State) {
    let kind = str_at(trigger_value(s), "type").to_owned();
    if s.datum(ACTIVE).as_str() != Some(kind.as_str()) {
        leave(s);
    }
    s.store(ACTIVE, json!(kind));
    s.data.remove("criteria-shortcut-error");
    if kind == "transfer" {
        s.field(
            EXTENSIONS,
            list(&trigger_value(s)["fileKinds"])
                .iter()
                .filter_map(Value::as_str)
                .collect::<Vec<_>>()
                .join(", "),
        );
    }
    if kind == "schedule" {
        schedule_changed(s);
        s.host.input_timer(Some(250));
    } else if kind == "bluetooth" {
        poll_ble(s);
        s.host.input_timer(Some(250));
    } else {
        s.data.remove(CAL);
        stop_test(s);
        s.host.input_timer(None);
    }
}

pub(crate) fn resume(s: &mut State) {
    if s.datum(ACTIVE).is_null()
        && matches!(str_at(trigger_value(s), "type"), "schedule" | "bluetooth")
    {
        enter(s);
    }
}

pub(crate) fn leave(s: &mut State) {
    let active = s.data.remove(ACTIVE).is_some();
    for key in [SCHEDULE, BLE, CAL, "criteria-shortcut-error"] {
        s.data.remove(key);
    }
    if active {
        s.host.input_timer(None);
    }
}

fn schedule_changed(s: &mut State) {
    s.store(SCHEDULE, json!({"due":now_ms()+250}));
}

fn schedule_snapshot(s: &State) -> Value {
    let mut trigger = trigger_value(s).clone();
    trigger["time"] = json!(s.field_text("automation-time").trim());
    trigger["timezone"] = json!(s.field_text("automation-timezone").trim());
    trigger
}

fn paused_rule(s: &State) -> Value {
    let id = str_at(&s.automation_draft, "id");
    if (s.datum(BLE)["session"].is_string() || s.datum(CAL).is_object()) && !id.is_empty() {
        json!(id)
    } else {
        Value::Null
    }
}

fn poll_ble(s: &mut State) {
    if s.datum(BLE)["snapshot-request"].is_string() {
        return;
    }
    let pause = paused_rule(s);
    patch_data(s, BLE, json!({"nextPoll":now_ms()+1000,"pausedFor":pause}));
    request(
        s,
        "snapshot-request",
        BLE,
        "bluetooth_snapshot",
        json!({"pausedAutomationId":pause}),
    );
}

fn stop_test(s: &mut State) {
    if s.datum(BLE)["session"].is_string() {
        patch_data(
            s,
            BLE,
            json!({"session":null,"detection":null,"preview-request":null,"error":null}),
        );
    }
}

fn toggle_test(s: &mut State) {
    if s.datum(BLE)["session"].is_string() {
        stop_test(s);
        return;
    }
    if str_at(config(s), "deviceId").is_empty()
        || !config(s)["calibration"].is_object()
        || s.datum(CAL).is_object()
    {
        return;
    }
    patch_data(
        s,
        BLE,
        json!({"session":uuid::Uuid::new_v4().to_string(),"detection":null,"error":null}),
    );
    poll_ble(s);
}

pub(crate) fn tick(s: &mut State) {
    let now = now_ms();
    match s.datum(ACTIVE).as_str() {
        Some("schedule") => {
            if s.datum(SCHEDULE)["due"]
                .as_i64()
                .is_some_and(|due| now >= due)
            {
                patch_data(s, SCHEDULE, json!({"due":null}));
                request(
                    s,
                    "schedule-request",
                    SCHEDULE,
                    "preview_automation_schedule",
                    json!({"trigger":schedule_snapshot(s)}),
                );
            }
        }
        Some("bluetooth") => {
            if s.datum(BLE)["nextPoll"].as_i64().unwrap_or_default() <= now {
                poll_ble(s);
            }
            if s.datum(CAL)["phase"] == "walk"
                && s.datum(CAL)["until"]
                    .as_i64()
                    .is_some_and(|until| now >= until)
            {
                take_sample(s);
            }
        }
        _ => {}
    }
}

pub(crate) fn reply(s: &mut State, tag: &str, result: Result<Value, String>) {
    let Some((lane, _)) = tag.strip_prefix(PREFIX).and_then(|tag| tag.split_once(':')) else {
        return;
    };
    let key = match lane {
        "schedule-request" => SCHEDULE,
        "snapshot-request" | "preview-request" => BLE,
        "lease-request" | "sample-request" => CAL,
        _ => return,
    };
    if s.datum(key)[lane] != tag {
        return;
    }
    patch_data(s, key, json!({lane:null}));
    let value = match result {
        Ok(value) => value,
        Err(error) => {
            patch_data(s, key, json!({"error":error}));
            if key == CAL {
                patch_data(s, CAL, json!({"phase":"idle","until":null}));
            }
            return;
        }
    };
    match lane {
        "schedule-request" => patch_data(s, SCHEDULE, json!({"next":value,"error":null})),
        "snapshot-request" => {
            patch_data(s, BLE, json!({"snapshot":value,"error":null}));
            if s.datum(BLE)["pausedFor"] != paused_rule(s) {
                poll_ble(s);
                return;
            }
            if let Some(session) = s.datum(BLE)["session"].as_str().map(str::to_owned)
                && !s.datum(BLE)["preview-request"].is_string()
            {
                request(
                    s,
                    "preview-request",
                    BLE,
                    "preview_bluetooth_trigger",
                    json!({"sessionId":session,"config":config(s)}),
                );
            }
        }
        "preview-request" => patch_data(s, BLE, json!({"detection":value,"error":null})),
        "lease-request" => {
            if s.datum(CAL)["away"] == true {
                patch_data(s, CAL, json!({"phase":"walk","until":now_ms()+10000}));
            } else {
                take_sample(s);
            }
        }
        "sample-request" => {
            let data = s.datum(CAL);
            if value["deviceId"] != data["deviceId"] || data["deviceId"] != config(s)["deviceId"] {
                patch_data(s, CAL, json!({"phase":"idle","until":null}));
                return;
            }
            let Some(rssi) = value["rssi"].as_i64() else {
                patch_data(s, CAL, json!({"phase":"idle","until":null}));
                return;
            };
            let facts = if data["away"] == true {
                if data["near"]
                    .as_i64()
                    .is_some_and(|near| near.saturating_sub(rssi) >= 10)
                {
                    json!({"far":rssi})
                } else {
                    json!({"far":null,"error":s.tr("两个位置的信号差异不足，请走远一些重新采样")})
                }
            } else {
                json!({"near":rssi,"far":null})
            };
            patch_data(s, CAL, facts);
            patch_data(s, CAL, json!({"phase":"idle","until":null}));
        }
        _ => {}
    }
}

fn open_calibration(s: &mut State) {
    let id = str_at(config(s), "deviceId");
    if id.is_empty() || s.datum(BLE)["session"].is_string() {
        return;
    }
    s.store(CAL, json!({"deviceId":id,"phase":"idle"}));
    poll_ble(s);
}

fn start_sample(s: &mut State, away: bool) {
    let data = s.datum(CAL);
    if data["phase"] != "idle" || (away && !data["near"].is_number()) {
        return;
    }
    patch_data(s, CAL, json!({"away":away,"phase":"lease","error":null}));
    request(
        s,
        "lease-request",
        CAL,
        "bluetooth_snapshot",
        json!({"pausedAutomationId":paused_rule(s)}),
    );
}

fn take_sample(s: &mut State) {
    let device = s.datum(CAL)["deviceId"].clone();
    patch_data(s, CAL, json!({"phase":"sample","until":now_ms()+10000}));
    request(
        s,
        "sample-request",
        CAL,
        "calibrate_bluetooth",
        json!({"deviceId":device}),
    );
}

fn calibration_values(data: &Value) -> Option<(i64, i64)> {
    let near = data["near"].as_i64()?;
    let far = data["far"].as_i64()?;
    (near.saturating_sub(far) >= 10).then_some((near, far))
}

fn save_calibration(s: &mut State) {
    let data = s.datum(CAL);
    if data["phase"] == "idle"
        && data["deviceId"] == config(s)["deviceId"]
        && let Some((near, far)) = calibration_values(data)
    {
        s.automation_draft["trigger"]["config"]["calibration"] =
            json!({"nearRssi":near,"farRssi":far});
        escape(s);
    }
}

pub(crate) fn escape(s: &mut State) -> bool {
    s.data.remove(CAL).is_some()
}

pub(crate) fn calibration(s: &State, t: Theme) -> Option<El> {
    let data = s.datum(CAL);
    if !data.is_object() {
        return None;
    }
    let busy = data["phase"] != "idle";
    let near = data["near"].as_i64();
    let far = data["far"].as_i64();
    let mut body = col()
        .w_full()
        .gap(12.0)
        .child(note(
            s,
            t,
            "按平时方式携带设备，例如放入口袋。校准信号边界，不估算精确米数。",
        ))
        .child(heading(t, s.tr("1. 在座位记录信号"), 16.0))
        .child(copy(
            t,
            near.map_or_else(
                || s.tr("将设备带到电脑旁，保持稳定 10 秒。"),
                |near| format!("{}：{near} dBm", s.tr("座位信号")),
            ),
        ))
        .child(
            row().child(
                button(
                    t,
                    s.tr(if near.is_none() {
                        "记录座位信号"
                    } else {
                        "重新记录座位信号"
                    }),
                    Button::Secondary,
                    |s| start_sample(s, false),
                )
                .disabled(busy),
            ),
        )
        .child(heading(t, s.tr("2. 记录离开位置"), 16.0))
        .child(copy(t, s.tr("点击后有 10 秒走开，随后自动采样 10 秒。")))
        .child(
            row().child(
                button(
                    t,
                    s.tr("开始离开位置采样"),
                    Button::Secondary,
                    |s| start_sample(s, true),
                )
                .disabled(busy || near.is_none()),
            ),
        );
    if busy {
        let remaining = data["until"]
            .as_i64()
            .map_or(10, |until| (until - now_ms() + 999).max(0) / 1000);
        let title = if data["away"] == true {
            "请带设备走开并保持稳定"
        } else {
            "正在记录座位信号"
        };
        body = body.child(copy(
            t,
            format!("{} · {remaining} {}", s.tr(title), s.tr("秒")),
        ));
    }
    if let Some(far) = far {
        body = body.child(copy(t, format!("{}：{far} dBm", s.tr("离开位置信号"))));
    }
    if let Some(error) = data["error"].as_str() {
        body = body.child(error_text(t, error));
    }
    body = body.child(
        row()
            .w_full()
            .gap(8.0)
            .justify_end()
            .child(button(t, s.tr("取消"), Button::Secondary, |s| {
                escape(s);
            }))
            .child(
                button(t, s.tr("保存校准"), Button::Primary, save_calibration)
                    .disabled(busy || calibration_values(data).is_none()),
            ),
    );
    Some(modal(t, s.tr("校准离开边界"), body, |s| {
        escape(s);
    }))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::protocol::Request;
    use std::sync::mpsc::{self, Receiver};

    fn fixture(kind: &str) -> (State, Receiver<Request>) {
        let (tx, rx) = mpsc::channel();
        let mut s = State {
            host: Host {
                requests: Some(tx),
                ..Host::default()
            },
            modal: "automation-editor",
            page: Page::Automations,
            automation_draft: json!({"id":"rule","name":"Rule","trigger":trigger_default(kind),"conditions":[],"steps":[]}),
            ..State::default()
        };
        s.field("automation-name", "Rule");
        s.prepare_trigger_fields();
        (s, rx)
    }

    fn call(rx: &Receiver<Request>, want: &str) -> (String, Value) {
        rx.try_iter()
            .find_map(|request| match request {
                Request::Call {
                    tag, command, args, ..
                } if command == want => Some((tag, args)),
                _ => None,
            })
            .unwrap_or_else(|| panic!("missing {want}"))
    }

    #[test]
    fn transfer_suffixes_and_time_condition_reindexing_preserve_values() {
        assert_eq!(
            parse_extensions(".PDF， PNG, , DocX"),
            ["pdf", "png", "docx"]
        );
        let (mut s, _) = fixture("manual");
        add_condition(&mut s, "presence");
        add_condition(&mut s, "timeRange");
        s.field("condition-1-end", "02:15");
        remove_condition(&mut s, 0);
        s.sync_automation();
        let condition = &s.automation_draft["conditions"][0];
        assert_eq!(condition["end"], "02:15");
        assert_eq!(condition["start"], "09:00");
        assert_eq!(condition["weekdays"], json!([1, 2, 3, 4, 5]));
    }

    #[test]
    fn app_identity_matches_the_original_path_fallback() {
        let mut app = json!({"identifier":"", "path":"C:\\Test\\Meeting.EXE", "name":"Meeting"});
        assert_eq!(trigger_app_identity(&app)["id"], "c:/test/meeting.exe");
        app["identifier"] = json!("local.App.ID");
        assert_eq!(trigger_app_identity(&app)["id"], "local.App.ID");
    }

    #[test]
    fn schedule_preview_uses_latest_text_and_ignores_old_replies() {
        let (mut s, rx) = fixture("schedule");
        enter(&mut s);
        s.field("automation-time", "11:30");
        patch_data(&mut s, SCHEDULE, json!({"due":0}));
        tick(&mut s);
        let (old, args) = call(&rx, "preview_automation_schedule");
        assert_eq!(args["trigger"]["time"], "11:30");
        s.field("automation-time", "12:45");
        schedule_changed(&mut s);
        patch_data(&mut s, SCHEDULE, json!({"due":0}));
        tick(&mut s);
        let (new, args) = call(&rx, "preview_automation_schedule");
        assert_eq!(args["trigger"]["time"], "12:45");
        reply(&mut s, &old, Ok(json!("old")));
        assert!(s.datum(SCHEDULE)["next"].is_null());
        reply(&mut s, &new, Ok(json!("2026-12-28T12:45:00+00:00")));
        assert_eq!(s.datum(SCHEDULE)["next"], "2026-12-28T12:45:00+00:00");
    }

    #[test]
    fn far_sample_waits_for_rule_lease_and_walking_countdown() {
        let (mut s, rx) = fixture("bluetooth");
        s.automation_draft["trigger"]["config"]["deviceId"] = json!("peripheral");
        s.store(ACTIVE, json!("bluetooth"));
        s.store(BLE, json!({"nextPoll":now_ms()+60000}));
        s.store(
            CAL,
            json!({"phase":"idle","deviceId":"peripheral","near":-46}),
        );
        start_sample(&mut s, true);
        let (lease, args) = call(&rx, "bluetooth_snapshot");
        assert_eq!(args, json!({"pausedAutomationId":"rule"}));
        assert!(rx.try_recv().is_err());
        reply(
            &mut s,
            &lease,
            Ok(json!({"status":"scanning","devices":[]})),
        );
        tick(&mut s);
        assert!(rx.try_recv().is_err());
        patch_data(&mut s, CAL, json!({"until":0}));
        tick(&mut s);
        let (tag, args) = call(&rx, "calibrate_bluetooth");
        assert_eq!(args, json!({"deviceId":"peripheral"}));
        reply(
            &mut s,
            &tag,
            Ok(json!({"deviceId":"peripheral","rssi":-52})),
        );
        save_calibration(&mut s);
        assert!(config(&s)["calibration"].is_null());
        patch_data(&mut s, CAL, json!({"far":-65}));
        save_calibration(&mut s);
        assert_eq!(
            config(&s)["calibration"],
            json!({"nearRssi":-46,"farRssi":-65})
        );
        assert!(s.datum(CAL).is_null());
    }
}
