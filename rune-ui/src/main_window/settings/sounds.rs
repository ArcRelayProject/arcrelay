use super::*;
use crate::protocol::sound;

fn preview_hint(reason: &str) -> &'static str {
    match reason {
        sound::DISABLED => "提示音已关闭。",
        sound::PRIVACY => "投屏隐私已自动静音，暂时无法试听。",
        sound::TEMPORARY => "提示音已暂停，将自动恢复。",
        sound::ZERO_VOLUME => "请调高提示音音量后再试听。",
        "audio device did not respond" => "无法播放提示音，请检查音频输出设备。",
        error if error.starts_with("audio output unavailable") => {
            "无法播放提示音，请检查音频输出设备。"
        }
        _ => "未能播放提示音，请重试。",
    }
}

impl State {
    fn sound_preview_block(&self) -> Option<&'static str> {
        let sounds = &self.datum("settings")["sounds"];
        sound::mute_reason(
            flag(sounds, "enabled"),
            num(sounds, "volume"),
            flag(sounds, "muteDuringPrivacy") && flag(&self.desktop["privacy"], "active"),
            self.sounds_muted(),
        )
    }

    fn sounds_muted(&self) -> bool {
        self.datum("get_sound_mute_until")
            .as_i64()
            .is_some_and(|until| until > chrono::Utc::now().timestamp_millis())
    }

    // Refresh disabled controls on expiry even when there is no other input.
    pub(crate) fn poll_sound_mute(&mut self, _: f64, tx: &mut Tx) -> bool {
        if !self.open || self.page != Page::Settings || self.settings_tab != "notifications" {
            return false;
        }
        let Some(until) = self.datum("get_sound_mute_until").as_i64() else {
            return false;
        };
        let remaining = until.saturating_sub(chrono::Utc::now().timestamp_millis());
        if remaining <= 0 {
            self.data.remove("get_sound_mute_until");
            return true;
        }
        tx.wake_after_key(
            rune::WakeKey::new(1),
            std::time::Duration::from_millis(remaining as u64),
        );
        false
    }

    pub(in crate::main_window) fn sound_preview_reply(&mut self, result: Result<Value, String>) {
        if let Err(error) = result {
            // A second click or a change to the volume can cancel a pending cue.
            if matches!(
                error.as_str(),
                "sound was superseded" | "sound was superseded or muted"
            ) || self.sound_preview_block() == Some(error.as_str())
            {
                return;
            }
            self.feedback(self.tr(preview_hint(&error)), true);
        }
    }
}

fn preview_button(s: &State, t: Theme, kind: Button, event: &'static str) -> El {
    button_icon(t, s.tr("试听"), kind, "Play", move |s| {
        if s.sound_preview_block().is_none() {
            s.call("sound-preview", "preview_sound", json!({"event":event}));
        }
    })
    .key(format!("sound-preview-{event}"))
    .disabled(s.sound_preview_block().is_some())
}

pub(super) fn notifications(s: &State, t: Theme) -> El {
    let custom = s.datum("custom-reminders") == true;
    let mut preferences = card(t).child(nested_boolean(
        s,
        t,
        "notifications",
        "onlyWhenInactive",
        "仅在应用未激活时通知",
        "ArcRelay 在前台时可用页面状态代替系统通知。",
    ));
    for &(key, label, _) in NOTIFICATIONS {
        preferences =
            preferences
                .child(line(t))
                .child(nested_boolean(s, t, "notifications", key, label, ""));
    }
    let settings = s.datum("settings");
    let sounds = &settings["sounds"];
    let mut audio = card(t);
    for &(key, label, _) in SOUNDS {
        let value = flag(sounds, key);
        audio = audio.child(line(t)).child(item_row(
            t,
            s.tr(label),
            "",
            row()
                .gap(8.0)
                .center_y()
                .child(preview_button(s, t, Button::Quiet, key))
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
            s.call("sound-defaults", "reset_sound_preferences", Value::Null)
        }),
    ));
    let mute = s.sounds_muted();
    let block = s.sound_preview_block();
    let enabled = flag(sounds, "enabled");
    let notify = flag(&settings["notifications"], "enabled");
    let hide = !flag(&settings["notifications"], "showPreviews");
    let quiet = flag(sounds, "muteDuringPrivacy");
    let mute_control = button_icon(
        t,
        s.tr(if mute {
            "恢复提示音"
        } else {
            "静音 1 小时"
        }),
        Button::Secondary,
        "SpeakerSlash",
        move |s| {
            s.call(
                "get_sound_mute_until",
                "set_sound_temporary_mute",
                json!({"muted":!mute}),
            )
        },
    )
    .disabled(!enabled);
    let methods = card(t)
        .child(setting_row(
            t,
            "SpeakerHigh",
            s.tr("提示音"),
            s.tr(block
                .map(preview_hint)
                .unwrap_or("操作确认与重要结果使用轻提示音")),
            row()
                .gap(12.)
                .center_y()
                .child(volume(s, t).disabled(!enabled))
                .child(preview_button(s, t, Button::Secondary, "actionSucceeded"))
                .child(switch(t, s.tr("启用声音反馈"), enabled, move |s| {
                    s.patch(json!({"sounds":{"enabled":!enabled}}))
                })),
        ))
        .child(line(t))
        .child(setting_row(
            t,
            "Bell",
            s.tr("桌面通知"),
            s.tr("需要处理的事项会通过系统通知提醒你"),
            row()
                .gap(12.)
                .center_y()
                .child(
                    button_icon(t, s.tr("发送测试"), Button::Secondary, "Bell", |s| {
                        s.retrieve("show_test_system_notification")
                    })
                    .disabled(!notify),
                )
                .child(switch(t, s.tr("允许桌面通知"), notify, move |s| {
                    s.patch(json!({"notifications":{"enabled":!notify}}))
                })),
        ));
    let current = detect_preset(settings);
    let hint = match current {
        Some(0) => "只提醒需要处理的事项和失败结果。",
        Some(1) => "提醒你处理或关注失败的结果，重要的完成也会通知。",
        Some(2) => "ArcRelay 的所有活动都会提醒你。",
        _ => "你已按功能调整提醒内容。",
    };
    let choices = row()
        .w(if t.narrow { 260. } else { 352. })
        .h(36.)
        .border(1., t.strong_border)
        .radius(9.)
        .clip_rounded(9.)
        .children(
            ["精简", "平衡", "全部"]
                .into_iter()
                .enumerate()
                .map(|(index, label)| {
                    let selected = current == Some(index);
                    row()
                        .grow(1.)
                        .h_full()
                        .center_y()
                        .justify_center()
                        .role("button")
                        .label(s.tr(label))
                        .fill(if selected { t.accent } else { t.raised })
                        .on_press(move |s: &mut State| s.patch(preset(index)))
                        .child(label_text(
                            s.tr(label),
                            13.,
                            550.,
                            if selected {
                                rune::hex("#ffffff").unwrap()
                            } else {
                                t.secondary
                            },
                        ))
                }),
        );
    let intensity = card(t)
        .child(setting_row(
            t,
            "Scales",
            s.tr("提醒模式"),
            s.tr("选择需要提醒的活动"),
            choices,
        ))
        .child(line(t))
        .child(
            row()
                .fill(t.sidebar)
                .padding(14.)
                .child(copy(t, s.tr(hint))),
        );
    let privacy = card(t)
        .child(setting_row(
            t,
            "ShieldCheck",
            s.tr("锁屏时隐藏通知详情"),
            s.tr("不显示设备名、文件名和错误信息"),
            switch(t, s.tr("锁屏时隐藏通知详情"), hide, move |s| {
                s.patch(json!({"notifications":{"showPreviews":hide}}))
            }),
        ))
        .child(line(t))
        .child(setting_row(
            t,
            "SpeakerSlash",
            s.tr("投屏隐私时自动静音"),
            s.tr("隐私模式开启时暂停声音反馈，包括试听。"),
            switch(t, s.tr("投屏隐私时自动静音"), quiet, move |s| {
                s.patch(json!({"sounds":{"muteDuringPrivacy":!quiet}}))
            })
            .disabled(!enabled),
        ));
    let mut panel = col()
        .gap(24.)
        .child(settings_title(
            s,
            t,
            "声音与通知",
            "让重要提醒及时到达，其余保持安静",
            mute_control,
        ))
        .child(section(t, s.tr("提醒方式"), methods))
        .child(section(t, s.tr("提醒强度"), intensity))
        .child(section(t, s.tr("隐私与安静"), privacy))
        .child(section(
            t,
            s.tr("自定义"),
            card(t).child(setting_row(
                t,
                "SlidersHorizontal",
                s.tr("按功能自定义"),
                s.tr("选择每类活动的声音与通知"),
                button_icon(
                    t,
                    s.tr(if custom { "收起" } else { "展开" }),
                    Button::Secondary,
                    "CaretDown",
                    move |s| s.store("custom-reminders", json!(!custom)),
                ),
            )),
        ));
    if custom {
        if let Some(reason) = block {
            panel = panel.child(copy(t, s.tr(preview_hint(reason))));
        }
        panel = panel
            .child(section(t, s.tr("声音提醒"), audio))
            .child(section(t, s.tr("系统通知"), preferences));
    }
    panel
}

const SOUNDS: &[(&str, &str, usize)] = &[
    ("clipboardAdded", "添加剪贴板", 1),
    ("clipboardReceived", "收到剪贴板", 2),
    ("clipboardUsed", "使用剪贴板", 2),
    ("transferRequest", "传输请求", 0),
    ("transferSent", "已发送文件", 1),
    ("transferReceived", "已接收文件", 1),
    ("transferFailed", "传输失败", 0),
    ("actionStarted", "动作开始", 2),
    ("actionSucceeded", "动作成功", 1),
    ("actionFailed", "动作失败", 0),
    ("automationStarted", "自动化开始", 2),
    ("automationConfirmation", "自动化需要确认", 0),
    ("automationSucceeded", "自动化成功", 2),
    ("automationFailed", "自动化失败", 0),
    ("automationInterrupted", "自动化中断", 0),
];

const NOTIFICATIONS: &[(&str, &str, usize)] = &[
    ("pairingRequests", "配对请求", 0),
    ("transferRequests", "传输请求", 0),
    ("transferCompleted", "传输完成", 1),
    ("transferFailed", "传输失败", 0),
    ("remoteFileCompleted", "远程文件完成", 1),
    ("remoteFileFailed", "远程文件失败", 0),
    ("printCompleted", "打印完成", 2),
    ("printFailed", "打印失败", 0),
    ("deviceConnections", "设备连接", 2),
    ("workflowActionRequired", "自动化需要确认", 0),
    ("workflowCompleted", "自动化完成", 2),
    ("workflowFailed", "自动化失败", 0),
    ("inputPermissionRequired", "输入权限", 0),
    ("agentNotifications", "Agent 通知", 0),
    ("updateAvailable", "应用更新", 0),
];

fn preset(index: usize) -> Value {
    let mut result = json!({"notifications":{},"sounds":{}});
    for (category, events) in [("notifications", NOTIFICATIONS), ("sounds", SOUNDS)] {
        for &(key, _, from) in events {
            result[category][key] = json!(index >= from);
        }
    }
    result
}

fn detect_preset(settings: &Value) -> Option<usize> {
    (0..=2).find(|&i| {
        [("notifications", NOTIFICATIONS), ("sounds", SOUNDS)]
            .iter()
            .all(|(category, events)| {
                events
                    .iter()
                    .all(|&(key, _, from)| settings[*category][key] == (i >= from))
            })
    })
}

pub(crate) fn notification_defaults() -> Value {
    let mut notifications = preset(1)["notifications"].take();
    notifications["enabled"] = json!(true);
    notifications["onlyWhenInactive"] = json!(true);
    notifications["showPreviews"] = json!(false);
    json!({"notifications":notifications})
}

fn volume(s: &State, t: Theme) -> El {
    let value = s
        .datum("drag-volume")
        .as_u64()
        .unwrap_or_else(|| num(&s.datum("settings")["sounds"], "volume"))
        .min(100);
    let length = if t.narrow { 72. } else { 107. };
    let x = length * value as f32 / 100.;
    row()
        .gap(8.)
        .center_y()
        .child(icon("SpeakerLow", 15., t.muted, false))
        .child(
            row()
                .size(length + 14., 29.)
                .role("slider")
                .label(s.tr("提示音音量"))
                .on_drag(move |s: &mut State, d: &mut rune::Drag, _: &mut Tx| {
                    let volume = ((d.x - 7.) / length * 100.).clamp(0., 100.).round() as u64;
                    if d.cancelled() || d.phase == rune::Phase::Up {
                        s.data.remove("drag-volume");
                        if !d.cancelled() {
                            s.patch(json!({"sounds":{"volume":volume}}));
                        }
                    } else {
                        s.store("drag-volume", json!(volume));
                    }
                })
                .child(
                    el().absolute(7., 12.)
                        .size(length, 5.)
                        .radius(3.)
                        .fill(t.border),
                )
                .child(el().absolute(7., 12.).size(x, 5.).radius(3.).fill(t.accent))
                .child(
                    el().absolute(x, 7.5)
                        .size(14., 14.)
                        .radius(7.)
                        .fill(t.accent),
                ),
        )
        .child(copy(t, format!("{value}%")).w(36.))
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn reminder_intensity_changes_event_flags_only() {
        for index in 0..=2 {
            let settings = preset(index);
            assert_eq!(detect_preset(&settings), Some(index));
            assert!(settings["sounds"]["volume"].is_null());
            assert!(settings["notifications"]["showPreviews"].is_null());
        }
        let mut balanced = preset(1);
        assert_eq!(balanced["sounds"]["clipboardReceived"], false);
        assert_eq!(balanced["sounds"]["transferSent"], true);
        balanced["sounds"]["transferSent"] = json!(false);
        assert_eq!(detect_preset(&balanced), None);
        assert_eq!(
            notification_defaults()["notifications"]["showPreviews"],
            false
        );
    }

    #[cfg(feature = "headless")]
    #[test]
    fn privacy_blocks_previews_until_unmuted_and_device_errors_fit_the_toast() {
        let (tx, rx) = std::sync::mpsc::channel();
        let mut s = State {
            host: Host {
                requests: Some(tx),
                ..Host::default()
            },
            ..State::default()
        };
        s.capture_settings_tab("notifications");
        s.store("settings",json!({"language":"zhCn","sounds":{"enabled":true,"volume":30,"muteDuringPrivacy":true}}));
        s.event("privacy-state", json!({"active":true}));
        let mut rt = rune::Runtime::new(
            s,
            crate::main_window::view,
            (1180., 760.),
            rune::Env::new(false, 1.),
        );
        rt.frame(0.);
        let key = "sound-preview-actionSucceeded";
        let els = rt.elements();
        assert!(
            els.iter()
                .any(|e| e.key.as_deref() == Some(key) && e.disabled)
        );
        assert!(
            els.iter()
                .any(|e| e.text.as_deref() == Some(preview_hint(sound::PRIVACY)))
        );
        let (x, y) = rt.find(key).unwrap();
        rt.pointer_down(x, y);
        rt.pointer_up(x, y);
        rt.frame(0.01);
        assert!(!rx.try_iter().any(
            |r| matches!(r,crate::protocol::Request::Call {command,..} if command=="preview_sound")
        ));
        rt.update(|s, _| s.event("privacy-state", json!({"active":false})));
        rt.frame(0.02);
        rt.click(key);
        assert!(rx.try_iter().any(|r| matches!(r,crate::protocol::Request::Call {command,tag,..} if command=="preview_sound" && tag=="sound-preview")));
        rt.update(|s, _| {
            s.reply(
                "sound-preview".into(),
                Err("audio output unavailable: mock".into()),
            )
        });
        rt.frame(0.03);
        let els = rt.elements();
        let [x, y, w, h] = els
            .iter()
            .find(|e| e.key.as_deref() == Some("main-toast"))
            .unwrap()
            .rect;
        assert!(w >= 400. && h < 80. && x + w <= 1180.);
        let [cx, cy, cw, ch] = els
            .iter()
            .find(|e| e.key.as_deref() == Some("main-toast-close"))
            .unwrap()
            .rect;
        assert!(cx >= x && cy >= y && cx + cw <= x + w && cy + ch <= y + h);
        assert!(
            els.iter()
                .any(|e| e.text.as_deref() == Some("无法播放提示音，请检查音频输出设备。"))
        );
        rt.click("main-toast-close");
        assert!(rt.state.toast.is_none());
    }
}
