use super::*;
const PRESETS: [(&str, &str, &str); 3] = [
    ("readOnly", "只读", "可查看配置、活动与通知"),
    ("daily", "日常管理", "可读取、管理并启停快捷动作"),
    ("full", "完全控制", "可管理、运行并使用脚本"),
];

fn permissions(profile: &str) -> Value {
    let manage = matches!(profile, "daily" | "full");
    let run = profile == "full";
    json!({"notifications":true,"read":true,"manage":manage,"enable":manage,"execute":run,"scripts":run})
}
pub(super) fn set_scope(current: &mut Value, key: &str, checked: bool) {
    current[key] = json!(checked);
    if checked && key != "notifications" {
        current["read"] = json!(true);
    }
    if key == "read" && !checked {
        for dependent in ["manage", "enable", "execute", "scripts"] {
            current[dependent] = json!(false);
        }
    }
}

fn begin(s: &mut State) {
    let current = s.datum("mcp-default").as_str().unwrap_or("daily");
    let initial = permissions(current);
    s.field("mcp-name", "");
    s.dialog_value = json!({"permissions":initial});
    s.modal = "mcp-create";
}

pub(super) fn presets(s: &State, t: Theme, defaults: bool) -> El {
    let initial = s.datum("mcp-default").as_str().unwrap_or("daily");
    row()
        .h(36.)
        .w(if defaults {
            if t.narrow { 266. } else { 350. }
        } else {
            340.
        })
        .center_y()
        .radius(8.)
        .border(1., t.strong_border)
        .clip_rounded(8.)
        .children(PRESETS.iter().map(|&(key, title, _)| {
            let active = if defaults {
                initial == key
            } else {
                s.dialog_value["permissions"] == permissions(key)
            };
            row()
                .grow(1.)
                .h_full()
                .center_y()
                .justify_center()
                .role("button")
                .label(s.tr(title))
                .fill(if active { t.accent } else { t.raised })
                .on_press(move |s: &mut State| {
                    if defaults {
                        s.call("mcp-default", "native_agent_preset", json!({"preset":key}));
                    } else {
                        s.dialog_value["permissions"] = permissions(key);
                    }
                })
                .child(label_text(
                    s.tr(title),
                    13.,
                    600.,
                    if active {
                        rune::hex("#ffffff").unwrap()
                    } else {
                        t.secondary
                    },
                ))
        }))
}

pub(super) fn manage_controls(s: &State, t: Theme) -> El {
    let config = id(&s.dialog_value);
    let rotate = config.clone();
    let revoke = config.clone();
    row()
        .gap(7.)
        .flex_wrap()
        .child(button(t, s.tr("配置"), Button::Secondary, move |s| {
            s.call(
                "mcp-config",
                "get_mcp_client_config",
                json!({"clientId":config}),
            )
        }))
        .child(button(
            t,
            s.tr("轮换令牌"),
            Button::Secondary,
            move |s| {
                let client_id = rotate.clone();
                s.ask(
                    s.tr("轮换令牌？"),
                    s.tr("更换后，旧配置会立即失效。继续吗？"),
                    move |s| {
                        s.call(
                            "mcp-client-created",
                            "rotate_mcp_client_token",
                            json!({"clientId":client_id}),
                        )
                    },
                );
            },
        ))
        .child(button(t, s.tr("停用"), Button::Danger, move |s| {
            let client_id = revoke.clone();
            s.ask(
                s.tr("停用 Agent？"),
                s.tr("停用后，这个 Agent 将无法继续访问 ArcRelay。继续吗？"),
                move |s| {
                    s.call(
                        "mcp-client-updated",
                        "revoke_mcp_client",
                        json!({"clientId":client_id}),
                    )
                },
            );
        }))
}

fn cells(name: El, permission: El, summary: El, date: El, control: El, t: Theme) -> El {
    row()
        .w_full()
        .center_y()
        .gap(14.)
        .px(18.)
        .child(name.min_w(0.).grow(1.2))
        .child(permission.w(if t.narrow { 95. } else { 135. }))
        .child(summary.min_w(0.).grow(1.3))
        .child(if t.narrow { el() } else { date.w(98.) })
        .child(control.w(72.))
}

pub(super) fn agent(s: &State, t: Theme) -> El {
    let clients = list(s.datum("list_mcp_clients"));
    let active = clients.iter().filter(|c| !flag(c, "revoked")).count();
    let running = flag(&s.desktop, "mcpRunning");
    let mut body = col()
        .gap(24.)
        .child(settings_title(
            s,
            t,
            "Agent 接入",
            "让你信任的 Agent 安全使用 ArcRelay",
            button_icon(t, s.tr("接入新 Agent"), Button::Primary, "Plus", begin)
                .h(44.)
                .min_w(140.)
                .disabled(!running),
        ))
        .child(
            card(t).fill(t.accent_soft).child(
                setting_row(
                    t,
                    if running {
                        "CheckCircle"
                    } else {
                        "WarningCircle"
                    },
                    s.tr(if running {
                        "接入服务运行中"
                    } else {
                        "接入服务暂不可用"
                    }),
                    s.tr(if running {
                        "所有访问均在本机授权，可随时停用"
                    } else {
                        "请保持 ArcRelay 服务运行后再接入 Agent"
                    }),
                    el(),
                )
                .min_h(76.),
            ),
        );
    let mut rows = card(t).clip_rounded(13.).child(
        cells(
            copy(t, s.tr("Agent")),
            copy(t, s.tr("访问权限")),
            copy(t, s.tr("可执行操作")),
            copy(t, s.tr("接入时间")),
            el(),
            t,
        )
        .h(44.)
        .fill(t.sidebar),
    );
    for client in clients.iter().filter(|c| !flag(c, "revoked")) {
        let legacy = flag(client, "legacy");
        let (scope, summary) = if legacy {
            ("仅通知", "只可发送和读取通知")
        } else {
            PRESETS
                .into_iter()
                .find(|(k, _, _)| permissions(k) == client["permissions"])
                .map(|(_, name, note)| (name, note))
                .unwrap_or(("自定义", "已单独调整访问范围"))
        };
        let display = if legacy {
            s.tr("通知助手")
        } else {
            str_at(client, "name").to_owned()
        };
        let name = row()
            .center_y()
            .gap(12.)
            .child(icon(
                if legacy { "Bell" } else { "Robot" },
                23.,
                t.accent,
                false,
            ))
            .child(
                col()
                    .min_w(0.)
                    .gap(5.)
                    .child(strong(t, display).max_lines(1))
                    .child(
                        row()
                            .gap(6.)
                            .center_y()
                            .child(dot(if running { t.success } else { t.muted }))
                            .child(copy(
                                t,
                                s.tr(if legacy {
                                    "兼容接入"
                                } else if running {
                                    "使用中"
                                } else {
                                    "等待服务"
                                }),
                            )),
                    ),
            );
        let created = str_at(client, "createdAt");
        let stamp = chrono::DateTime::parse_from_rfc3339(created)
            .map(|date| {
                date.with_timezone(&chrono::Local)
                    .format(if s.tr("设置") == "设置" {
                        "%-m月%-d日"
                    } else {
                        "%m-%d"
                    })
                    .to_string()
            })
            .unwrap_or_else(|_| created.to_owned());
        let manage = client.clone();
        rows = rows.child(line(t)).child(
            cells(
                name,
                row().child(chip(t, s.tr(scope))),
                copy(t, s.tr(summary)),
                copy(t, stamp),
                button(t, s.tr("管理"), Button::Secondary, move |s| {
                    s.dialog_value = manage.clone();
                    s.modal = "mcp-create";
                }),
                t,
            )
            .min_h(68.),
        );
    }
    if active == 0 {
        rows = rows.child(empty(
            t,
            "Robot",
            s.tr("还没有接入 Agent"),
            s.tr("接入后可在这里单独管理权限和停用访问。"),
        ));
    }
    let mut group = col()
        .w_full()
        .gap(12.)
        .child(
            row()
                .gap(12.)
                .center_y()
                .child(heading(t, s.tr("已接入的 Agent"), 16.))
                .child(chip(t, active.to_string())),
        )
        .child(rows);
    if active < clients.len() {
        let open = s.datum("revoked-visible") == true;
        group = group.child(row().child(button_icon(
            t,
            format!("{}  {}", s.tr("查看已停用的 Agent"), clients.len() - active),
            Button::Quiet,
            if open { "CaretDown" } else { "CaretRight" },
            move |s| s.store("revoked-visible", json!(!open)),
        )));
        if open {
            for client in clients.iter().filter(|c| flag(c, "revoked")) {
                let id = id(client);
                group = group.child(
                    card(t).child(item_row(
                        t,
                        str_at(client, "name"),
                        s.tr("已停用"),
                        button(t, s.tr("重新授权"), Button::Secondary, move |s| {
                            let restore = id.clone();
                            s.ask(
                                s.tr("重新授权"),
                                s.tr("将为此 Agent 生成新的访问配置。"),
                                move |s| {
                                    s.call(
                                        "mcp-client-created",
                                        "rotate_mcp_client_token",
                                        json!({"clientId":restore}),
                                    )
                                },
                            );
                        })
                        .disabled(!running),
                    )),
                );
            }
        }
    }
    let defaults = match s.datum("mcp-default").as_str().unwrap_or("daily") {
        "readOnly" => "新接入默认只能查看配置与通知。",
        "full" => "新接入默认可管理配置、运行操作与使用脚本。",
        _ => "新接入默认可查看和管理配置，不能直接运行操作。",
    };
    body = body.child(group).child(section(
        t,
        s.tr("默认授权方式"),
        card(t)
            .child(setting_row(
                t,
                "ShieldCheck",
                s.tr("授权方式"),
                s.tr("接入 Agent 时默认使用以下权限"),
                presets(s, t, true),
            ))
            .child(line(t))
            .child(row().padding(14.).child(copy(t, s.tr(defaults)))),
    ));
    let mut audit = card(t);
    for item in list(s.datum("mcp-changes")) {
        audit = audit.child(item_row(
            t,
            str_at(item, "entity"),
            format!("{} · {}", str_at(item, "actor"), str_at(item, "status")),
            copy(t, str_at(item, "createdAt")),
        ));
    }
    if list(s.datum("mcp-changes")).is_empty() {
        audit = audit.child(row().padding(15.).child(copy(t, s.tr("暂无配置变更"))));
    }
    body.child(section(t, s.tr("配置变更"), audit))
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn agent_scope_dependencies_match_the_settings_editor() {
        let mut current = permissions("full");
        set_scope(&mut current, "read", false);
        for key in ["manage", "execute", "enable", "scripts"] {
            assert_eq!(current[key], false);
        }
        assert_eq!(current["notifications"], true);
        set_scope(&mut current, "enable", true);
        assert_eq!(current["read"], true);
        assert_eq!(permissions("daily")["scripts"], false);
        assert_eq!(permissions("unknown"), permissions("readOnly"));
    }
}
