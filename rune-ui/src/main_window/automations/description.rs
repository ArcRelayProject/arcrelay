use super::*;

fn event(s: &State, name: &str) -> String {
    s.tr(match name {
        "foreground" => "成为前台",
        "background" => "离开前台",
        "started" => "启动",
        "exited" => "退出",
        "locked" => "系统锁定",
        "unlocked" => "系统解锁",
        "sleeping" => "进入睡眠",
        "resumed" => "从睡眠恢复",
        "ownerPresent" => "本人在场",
        "absent" => "无人",
        "unknownPresent" => "陌生人在场",
        "multiplePeople" => "多人在场",
        "uncertain" => "无法确认身份",
        other => other,
    })
}

fn days(s: &State, value: &Value) -> String {
    let mut days = list(&value["weekdays"])
        .iter()
        .filter_map(Value::as_u64)
        .collect::<Vec<_>>();
    days.sort_unstable();
    days.dedup();
    match days.as_slice() {
        [1, 2, 3, 4, 5] => s.tr("工作日"),
        [1, 2, 3, 4, 5, 6, 7] => s.tr("每天"),
        [6, 7] => s.tr("周末"),
        [] => s.tr("未选择日期"),
        _ => s.tr("每周{days}").replace(
            "{days}",
            &days
                .iter()
                .filter_map(|&day| {
                    ["", "一", "二", "三", "四", "五", "六", "日"]
                        .get(day as usize)
                        .map(|name| s.tr(name))
                })
                .collect::<Vec<_>>()
                .join("、"),
        ),
    }
}

pub(super) fn trigger_label(s: &State, tr: &Value) -> String {
    match str_at(tr, "type") {
        "application" => {
            let names = list(&tr["apps"])
                .iter()
                .map(|app| str_at(app, "name"))
                .collect::<Vec<_>>()
                .join(&format!(" {} ", s.tr("或")));
            let apps = if names.is_empty() {
                s.tr("所选应用")
            } else {
                names
            };
            s.tr("当 {apps} {event}时")
                .replace("{event}", &event(s, str_at(tr, "event")))
                .replace("{apps}", &apps)
        }
        "system" => s.tr("当{event}时").replace(
            "{event}",
            &if tr["event"] == "started" {
                s.tr("ArcRelay 启动")
            } else {
                event(s, str_at(tr, "event"))
            },
        ),
        "schedule" => format!("{} {}", days(s, tr), str_at(tr, "time")),
        "device" => s
            .tr("当{devices}{event}时")
            .replace(
                "{devices}",
                &s.tr(if list(&tr["deviceIds"]).is_empty() {
                    "任意已配对设备"
                } else {
                    "所选设备"
                }),
            )
            .replace(
                "{event}",
                &s.tr(if flag(tr, "connected") {
                    "连接"
                } else {
                    "断开"
                }),
            ),
        "transfer" => s.tr("当文件{event}完成时").replace(
            "{event}",
            &s.tr(if flag(tr, "received") {
                "接收"
            } else {
                "发送"
            }),
        ),
        "presence" => s
            .tr("当{state}时")
            .replace("{state}", &event(s, str_at(tr, "state"))),
        "hotkey" => s
            .tr("当按下 {shortcut} 时")
            .replace("{shortcut}", str_at(tr, "shortcut")),
        "bluetooth" => {
            let config = &tr["config"];
            let name = str_at(config, "deviceName");
            s.tr("当 {device} 持续远离 {seconds} 秒时")
                .replace("{seconds}", &num(config, "durationSeconds").to_string())
                .replace(
                    "{device}",
                    &if name.is_empty() {
                        s.tr("所选蓝牙设备")
                    } else {
                        name.to_owned()
                    },
                )
        }
        _ => s.tr("手动运行"),
    }
}
pub(super) fn condition_label(s: &State, condition: &Value) -> String {
    match str_at(condition, "type") {
        "timeRange" => {
            let start = str_at(condition, "start");
            let end = str_at(condition, "end");
            let next = if end <= start {
                s.tr("次日 ")
            } else {
                String::new()
            };
            format!("{} {start}–{next}{end}", days(s, condition))
        }
        "applicationRunning" => s
            .tr("{app} {state}")
            .replace(
                "{state}",
                &s.tr(if flag(condition, "running") {
                    "正在运行"
                } else {
                    "未运行"
                }),
            )
            .replace("{app}", str_at(&condition["app"], "name")),
        "deviceConnected" => s.tr(if flag(condition, "connected") {
            "所选设备已连接"
        } else {
            "所选设备未连接"
        }),
        "presence" => s
            .tr("在场状态为{state}")
            .replace("{state}", &event(s, str_at(condition, "state"))),
        _ => str_at(condition, "type").to_owned(),
    }
}
pub(super) fn step_label(s: &State, step: &Value) -> String {
    match str_at(step, "type") {
        "quickAction" => match str_at(step, "actionId") {
            "builtin-automation-privacy-on" => s.tr("开启投屏隐私"),
            "builtin-automation-privacy-off" => s.tr("关闭投屏隐私"),
            "" => s.tr("快捷动作"),
            action_id => s
                .actions
                .iter()
                .find(|a| a["id"] == action_id)
                .map(|a| str_at(a, "name").to_owned())
                .unwrap_or_else(|| s.tr("快捷动作已被删除")),
        },
        "delay" => {
            let n = num(step, "durationSeconds");
            if n >= 60 && n.is_multiple_of(60) {
                s.tr("等待 {count} 分钟")
                    .replace("{count}", &(n / 60).to_string())
            } else {
                s.tr("等待 {count} 秒").replace("{count}", &n.to_string())
            }
        }
        "notification" => s
            .tr("显示“{title}”")
            .replace("{title}", str_at(step, "title")),
        "shell" => s.tr("运行 Shell 脚本"),
        _ => s.tr("动作"),
    }
}
pub(super) fn generated_name(s: &State, definition: &Value) -> String {
    format!(
        "{} · {}",
        trigger_label(s, &definition["trigger"]),
        list(&definition["steps"])
            .first()
            .map(|step| step_label(s, step))
            .unwrap_or_else(|| s.tr("新自动化"))
    )
}
