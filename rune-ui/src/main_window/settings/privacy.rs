use super::*;

fn marked_icon(t: Theme, name: &str, size: f32) -> El {
    row()
        .size(size, size)
        .center_y()
        .justify_center()
        .radius(size * 0.24)
        .fill(t.accent_soft)
        .child(icon(name, (size * 0.56).min(25.0), t.accent, false))
}

pub(super) fn app_matches(a: &Value, b: &Value) -> bool {
    for key in ["identifier", "path"] {
        if let (Some(first), Some(second)) = (a[key].as_str(), b[key].as_str())
            && !first.is_empty()
            && !second.is_empty()
        {
            return first == second;
        }
    }
    a["name"].is_string() && a["name"] == b["name"]
}

fn privacy_toggle(
    s: &State,
    t: Theme,
    name: &str,
    label: &str,
    description: String,
    control: El,
) -> El {
    row()
        .w_full()
        .px(18.0)
        .py(12.0)
        .min_h(75.0)
        .gap(14.0)
        .center_y()
        .child(marked_icon(t, name, 38.0))
        .child(
            col()
                .min_w(0.0)
                .grow(1.0)
                .gap(5.0)
                .child(strong(t, s.tr(label)).wrap())
                .child(copy(t, description)),
        )
        .child(control.shrink_by(0.0))
}

fn privacy_inspector(s: &State, t: Theme, settings: &Value, mirror: bool) -> El {
    let solid = settings["maskStyle"] == "solid";
    let background = if solid { t.strong_border } else { t.sunken };
    let preview = card(t)
        .min_h(286.0)
        .fill(background)
        .tint_motion()
        .justify_center()
        .items_center()
        .gap(14.0)
        .padding(17.0)
        .child(icon("EyeSlash", 38.0, t.secondary, false))
        .child(strong(t, s.tr("隐私内容已隐藏")).wrap())
        .child(copy(
            t,
            s.tr("效果预览；实际仅遮挡上方已选择应用的可见窗口"),
        ));
    let mut options = card(t)
        .padding(16.0)
        .gap(16.0)
        .box_shadow(panel_shadow(t))
        .child(heading(t, s.tr("遮罩样式"), 16.0));
    for (key, title, description) in [
        ("frosted", "磨砂遮罩", "半透明磨砂，视觉更自然"),
        ("solid", "纯色遮罩", "更高对比度，性能更佳"),
    ] {
        let selected = if key == "solid" { solid } else { !solid };
        options = options.child(
            row()
                .gap(10.0)
                .py(4.0)
                .role("radio")
                .checked(selected)
                .label(s.tr(title))
                .on_press(move |s: &mut State| {
                    let mut settings = s.desktop["privacy"]["settings"].clone();
                    if settings.is_object() {
                        settings["maskStyle"] = json!(key);
                        s.update_privacy(settings);
                    }
                })
                .child(
                    row()
                        .size(18.0, 18.0)
                        .radius(9.0)
                        .border(1.0, if selected { t.accent } else { t.strong_border })
                        .center_y()
                        .justify_center()
                        .child(if selected {
                            el().size(10.0, 10.0)
                                .key("mask-style-check")
                                .matched("mask-style-check")
                                .matched_in_place()
                                .matched_motion(rune::Spring::new(0.22, 0.1))
                                .radius(5.0)
                                .fill(t.accent)
                        } else {
                            el()
                        }),
                )
                .child(
                    col()
                        .gap(5.0)
                        .min_w(0.0)
                        .grow(1.0)
                        .child(strong(t, s.tr(title)))
                        .child(copy(t, s.tr(description))),
                ),
        );
    }
    col()
        .w(t.detail_width)
        .h_full()
        .min_h(0.0)
        .fill(t.sunken)
        .child(
            row()
                .h(57.0)
                .px(18.0)
                .center_y()
                .fill(t.surface)
                .child(heading(t, s.tr("遮罩效果"), 16.0)),
        )
        .child(line(t))
        .child(scroller(col().padding(16.0).gap(14.0).child(preview).child(options)).grow(1.0))
        .child(line(t))
        .child(
            row()
                .px(18.0)
                .h(56.0)
                .gap(9.0)
                .center_y()
                .fill(t.surface)
                .child(dot(if mirror { t.success } else { t.strong_border }))
                .child(copy(
                    t,
                    s.tr(if mirror {
                        "已检测到屏幕镜像"
                    } else {
                        "未检测到屏幕镜像"
                    }),
                )),
        )
}

pub(crate) fn privacy(s: &State, t: Theme) -> El {
    let snapshot = &s.desktop["privacy"];
    let settings = &snapshot["settings"];
    let active = flag(snapshot, "active");
    let mirror = flag(snapshot, "mirrorDetected");
    let manual = flag(snapshot, "manualEnabled");
    let hint = match (active, str_at(snapshot, "activationSource"), mirror) {
        (true, "screenMirror", _) => "检测到屏幕镜像，已自动保护所选应用",
        (true, "presence", _) => "尚未确认本机用户，已自动保护所选应用",
        (true, _, _) => "受保护应用的可见窗口将被安全遮挡",
        (false, _, true) => "已检测到屏幕镜像，可立即开启保护",
        _ => "开启后将保护所选应用的隐私内容不被投屏查看",
    };
    let banner = card(t)
        .border(1.0, if active { t.accent } else { t.strong_border })
        .fill(if active { t.accent_soft } else { t.raised })
        .tint_motion()
        .box_shadow(panel_shadow(t))
        .padding(18.0)
        .min_h(98.0)
        .justify_center()
        .child(
            row()
                .center_y()
                .gap(17.0)
                .child(if active {
                    // Only the badge responds to confirmation. The actual window masks
                    // and the status text must always reflect the host immediately.
                    const PROTECTED: &[rune::Beat] = &[
                        rune::Beat::new(0.0).scale(0.90),
                        rune::Beat::new(0.13)
                            .scale(1.04)
                            .easing(rune::Easing::EASE_OUT),
                        rune::Beat::new(0.28),
                    ];
                    marked_icon(t, "ShieldCheck", 48.0)
                        .key("privacy-protected")
                        .sequence(rune::Sequence::new(PROTECTED))
                } else {
                    marked_icon(t, "Shield", 48.0)
                })
                .child(
                    col()
                        .min_w(0.0)
                        .grow(1.0)
                        .gap(6.0)
                        .child(heading(
                            t,
                            s.tr(if active {
                                "隐私模式已开启"
                            } else {
                                "隐私模式已关闭"
                            }),
                            16.0,
                        ))
                        .child(copy(t, s.tr(hint))),
                )
                .child(
                    button(
                        t,
                        s.tr(if active {
                            "关闭保护"
                        } else {
                            "立即开启"
                        }),
                        Button::Primary,
                        move |s| {
                            s.call("privacy", "set_privacy_enabled", json!({"enabled":!active}))
                        },
                    )
                    .min_w(if t.narrow { 96.0 } else { 128.0 })
                    .h(44.0)
                    .disabled(!settings.is_object()),
                ),
        );
    let connected = list(&s.desktop["connectedDevices"])
        .first()
        .map(|device| {
            format!(
                "{}{} {}",
                s.tr("已连接："),
                str_at(device, "name"),
                s.tr("· 在线")
            )
        })
        .unwrap_or_else(|| s.tr("连接后可在手机快捷动作中控制隐私模式"));
    let mut modes = card(t).child(privacy_toggle(
        s,
        t,
        "HandTap",
        "手动开启",
        s.tr("可随时从本页面或系统托盘开启和关闭"),
        label_text(
            s.tr(if manual { "已开启" } else { "待命" }),
            13.0,
            500.0,
            if manual { t.success } else { t.muted },
        ),
    ));
    for (key, symbol, title, description) in [
        (
            "autoEnableOnUntrustedPresence",
            "LockKey",
            "非本人查看时自动保护",
            s.tr("眼动检测运行时，未确认本人、检测到陌生人或多人时自动遮挡。"),
        ),
        (
            "autoEnableOnMirror",
            "Monitor",
            "屏幕镜像时自动开启",
            s.tr("检测到系统进入镜像模式后自动保护"),
        ),
        (
            "allowRemoteActions",
            "DeviceMobile",
            "允许移动端快捷动作控制",
            connected,
        ),
    ] {
        let enabled = flag(settings, key);
        let toggle = switch(t, s.tr(title), enabled, move |s| {
            let mut settings = s.desktop["privacy"]["settings"].clone();
            settings[key] = json!(!enabled);
            s.update_privacy(settings);
        })
        .disabled(!settings.is_object());
        modes =
            modes
                .child(line(t))
                .child(privacy_toggle(s, t, symbol, title, description, toggle));
    }
    let mut apps = card(t);
    for (i, app) in list(&settings["protectedApps"]).iter().enumerate() {
        let name = str_at(app, "name");
        let detail = app["identifier"]
            .as_str()
            .or_else(|| app["path"].as_str())
            .map(str::to_owned)
            .unwrap_or_else(|| s.tr("按应用名称识别"));
        let enabled = flag(app, "enabled");
        let target = app.clone();
        let remove = app.clone();
        if i > 0 {
            apps = apps.child(line(t));
        }
        let checkbox = row()
            .size(20.0, 20.0)
            .radius(5.0)
            .center_y()
            .justify_center()
            .border(1.0, if enabled { t.accent } else { t.strong_border })
            .fill(if enabled { t.accent } else { t.raised })
            .tint_motion()
            .child(if enabled {
                icon("Check", 14.0, rune::hex("#ffffff").unwrap(), false)
            } else {
                el()
            });
        let toggle = row()
            .min_w(0.0)
            .grow(1.0)
            .center_y()
            .gap(14.0)
            .role("checkbox")
            .checked(enabled)
            .label(name.to_owned())
            .on_press(move |s: &mut State| {
                let mut settings = s.desktop["privacy"]["settings"].clone();
                if let Some(app) = settings["protectedApps"]
                    .as_array_mut()
                    .and_then(|apps| apps.iter_mut().find(|a| app_matches(a, &target)))
                {
                    app["enabled"] = json!(!enabled);
                    s.update_privacy(settings);
                }
            })
            .child(marked_icon(t, "ChatCircle", 40.0))
            .child(
                col()
                    .grow(1.0)
                    .min_w(0.0)
                    .gap(4.0)
                    .child(strong(t, name).max_lines(1))
                    .child(copy(t, detail).max_lines(1)),
            )
            .child(checkbox);
        apps = apps.child(
            row()
                .min_h(78.0)
                .px(16.0)
                .center_y()
                .gap(10.0)
                .child(toggle)
                .child(icon_button(t, s.tr("移除应用"), "Trash", move |s| {
                    let remove = remove.clone();
                    s.ask(
                        s.tr("移除受保护应用？"),
                        s.tr("移除“{name}”后，它的窗口将不再受投屏隐私保护。")
                            .replace("{name}", str_at(&remove, "name")),
                        move |s| {
                            let mut settings = s.desktop["privacy"]["settings"].clone();
                            if let Some(apps) = settings["protectedApps"].as_array_mut() {
                                apps.retain(|app| !app_matches(app, &remove));
                                s.update_privacy(settings);
                            }
                        },
                    )
                })),
        );
    }
    let protected = col()
        .gap(10.0)
        .child(heading(t, s.tr("保护这些应用"), 16.0))
        .child(copy(t, s.tr("未聚焦但仍显示在桌面上的窗口也会被遮挡")))
        .child(apps)
        .child(
            button_icon(t, s.tr("添加应用"), Button::Secondary, "Plus", |s| {
                s.modal = "privacy-apps";
                s.field("privacy-app-search", "");
                s.call(
                    "installed-apps",
                    "list_installed_apps",
                    json!({"refresh":false}),
                );
            })
            .h(44.0)
            .disabled(!settings.is_object()),
        );
    let body = col()
        .w_full()
        .px(t.page_padding)
        .pb(40.0)
        .child(row().center_y().min_h(84.0).child(heading(
            t,
            s.tr("投屏隐私"),
            if t.short { 25.0 } else { 28.0 },
        )))
        .child(
            col()
                .gap(24.0)
                .child(banner)
                .child(section(t, s.tr("开启方式"), modes))
                .child(protected),
        );
    row()
        .min_w(0.0)
        .min_h(0.0)
        .child(scroller(body).min_w(0.0).grow(1.0))
        .child(el().h_full().w(1.0).fill(t.border))
        .child(privacy_inspector(s, t, settings, mirror).shrink_by(0.0))
}
