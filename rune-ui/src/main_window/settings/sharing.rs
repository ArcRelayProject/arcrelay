use super::*;

const PENDING: &str = "sharing-pending";
const IDLE_OPTIONS: &[(u64, &str)] = &[
    (30, "30 分钟"),
    (120, "2 小时"),
    (720, "12 小时"),
    (1440, "24 小时"),
];

fn gateway_address(s: &State) -> &str {
    list(&s.datum("web-status")["addresses"])
        .first()
        .and_then(Value::as_str)
        .unwrap_or("")
}

fn add_folder(s: &mut State) {
    if !busy(s) {
        submit(s, "sharing:folders", "add_remote_file_share", Value::Null);
    }
}

pub(super) fn file_settings(s: &State, t: Theme) -> El {
    let shares = list(s.datum("local-shares"));
    let header = row()
        .w_full()
        .center_y()
        .gap(16.0)
        .child(
            col()
                .grow(1.0)
                .min_w(0.0)
                .gap(4.0)
                .child(
                    heading(t, s.tr("文件共享"), 20.0)
                        .font(rune::TextStyle::new(20.0, 650.0).lh(28.0)),
                )
                .child(
                    label_text(
                        s.tr("在本机与已配对设备之间安全地共享文件夹，文件始终保留在你的设备上。"),
                        13.0,
                        400.0,
                        t.muted,
                    )
                    .font(rune::TextStyle::new(13.0, 400.0).lh(19.5))
                    .wrap(),
                ),
        )
        .child(
            button_icon(
                t,
                s.tr("添加文件夹"),
                Button::Primary,
                "FolderSimplePlus",
                add_folder,
            )
            .min_w(128.0)
            .h(36.0)
            .disabled(busy(s)),
        );
    let access = col()
        .w_full()
        .gap(8.0)
        .child(heading(t, s.tr("浏览器访问"), 15.0))
        .child(gateway(s, t));
    let folders = row()
        .w_full()
        .center_y()
        .gap(10.0)
        .child(heading(t, s.tr("共享文件夹"), 15.0))
        .child(
            label_text(
                format!("{} {}", shares.len(), s.tr("个位置")),
                12.0,
                400.0,
                t.muted,
            )
            .grow(1.0),
        )
        .child(
            text_button(t, s.tr("撤销全部浏览器会话"), |s| revoke(s, None))
                .disabled(!flag(s.datum("web-status"), "running") || busy(s)),
        );
    col()
        .w_full()
        .max_w(1120.0)
        .child(header)
        .child(access.mt(24.0))
        .child(folders.mt(34.0).mb(10.0))
        .child(folder_list(s, t, shares))
}

fn gateway(s: &State, t: Theme) -> El {
    let status = s.datum("web-status");
    let running = flag(status, "running");
    let error = str_at(status, "lastError");
    let address = gateway_address(s);
    let (badge, color) = if !error.is_empty() {
        ("启动失败", t.danger)
    } else if running {
        ("运行中", t.success)
    } else {
        ("已关闭", t.muted)
    };
    let description = if !error.is_empty() {
        error.to_owned()
    } else if running {
        let sessions = format!("{} {}", num(status, "sessionCount"), s.tr("个活跃会话"));
        if address.is_empty() {
            sessions
        } else {
            format!("{sessions} · {address}")
        }
    } else {
        s.tr("开启后，同一局域网中的浏览器可以访问已授权文件夹。")
    };
    let headline = s.tr(if running {
        "浏览器访问已开启"
    } else {
        "浏览器访问已关闭"
    });
    let primary = if running && !address.is_empty() {
        let url = address.to_owned();
        button_icon(
            t,
            s.tr("打开共享主页"),
            Button::Primary,
            "ArrowSquareOut",
            move |s| {
                s.call("quiet", "open_web_gateway_url", json!({"url":url}));
            },
        )
    } else {
        button(t, s.tr("开启浏览器访问"), Button::Primary, |s| {
            s.dialog_value = json!({"acknowledged":false});
            s.modal = "sharing-enable";
        })
    };
    let actions = row()
        .center_y()
        .gap(9.0)
        .child(primary.h(36.0).px(16.0).disabled(busy(s)))
        .child(
            button_icon(t, s.tr("管理"), Button::Secondary, "Gear", open_gateway)
                .h(36.0)
                .px(15.0)
                .disabled(busy(s)),
        );
    let status_line = row()
        .center_y()
        .gap(8.0)
        .child(label_text(headline, 15.0, 650.0, t.text).wrap())
        .child(
            row()
                .center_y()
                .gap(6.0)
                .child(
                    el().size(7.0, 7.0)
                        .radius(3.5)
                        .fill(color)
                        .box_shadow(rune::Shadow {
                            spread: 3.0,
                            color: color.alpha(0.12),
                            ..Default::default()
                        }),
                )
                .child(label_text(s.tr(badge), 11.0, 620.0, color)),
        );
    let description = label_text(
        description,
        13.0,
        400.0,
        if error.is_empty() { t.muted } else { t.danger },
    )
    .w_full()
    .wrap();
    let overview = row()
        .w_full()
        .min_h(80.0)
        .padding(16.0)
        .gap(16.0)
        .center_y()
        .child(
            el().size(24.0, 24.0)
                .radius(12.0)
                .fill(color.alpha(0.12))
                .center()
                .child(icon("GlobeHemisphereWest", 23.0, color, false)),
        )
        .child(
            col()
                .grow(1.0)
                .min_w(0.0)
                .gap(7.0)
                .child(status_line)
                .child(description),
        )
        .child(actions);
    let note_title = s.tr("HTTP 局域网共享");
    let emphasis = rune::Span::new(0, note_title.len()).bold();
    let note = row()
        .w_full()
        .center_y()
        .gap(9.0)
        .px(16.0)
        .py(12.0)
        .border_sides([1.0, 0.0, 0.0, 0.0], t.border)
        .child(icon("ShieldCheck", 17.0, t.muted, false))
        .child(
            label_text(
                format!(
                    "{note_title} {}",
                    s.tr("不会加密密码和文件内容，请勿在公共 Wi-Fi 或端口转发环境中开启。")
                ),
                13.0,
                400.0,
                t.secondary,
            )
            .font(rune::TextStyle::new(13.0, 400.0).lh(20.0))
            .spans([emphasis])
            .grow(1.0)
            .min_w(0.0)
            .wrap(),
        );
    card(t)
        .radius(8.0)
        .border(1.0, t.strong_border)
        .child(overview)
        .child(note)
}

fn folder_list(s: &State, t: Theme, shares: &[Value]) -> El {
    let table = card(t).radius(8.0).border(1.0, t.strong_border);
    if shares.is_empty() {
        return table.child(
            col()
                .w_full()
                .min_h(220.0)
                .center()
                .gap(8.0)
                .child(icon("FolderOpen", 28.0, t.muted, false))
                .child(label_text(s.tr("还没有共享文件夹"), 13.0, 650.0, t.text))
                .child(copy(t, s.tr("添加后，已配对设备可以在“远程文件”中访问。")))
                .child(text_button(t, s.tr("添加第一个文件夹"), add_folder).disabled(busy(s))),
        );
    }
    let column = |title, width| {
        label_text(s.tr(title), 12.0, 500.0, t.muted)
            .w(width)
            .wrap()
    };
    let mut table = table.child(
        row()
            .w_full()
            .min_h(38.0)
            .px(16.0)
            .gap(16.0)
            .center_y()
            .fill(t.table_header)
            .child(column("文件夹", 0.0).grow(1.0))
            .child(column("已配对设备", 128.0))
            .child(column("浏览器访问", 155.0))
            .child(column("操作", 145.0)),
    );
    for share in shares {
        let writable = flag(share, "writable");
        let web_mode = str_at(&share["web"], "mode");
        let (mode, description) = match web_mode {
            "password" => ("密码保护", "访客输入密码后访问"),
            "public" => ("局域网公开", "同一局域网内直接访问"),
            _ => ("未开放", "未通过浏览器共享"),
        };
        let identity = row()
            .min_w(0.0)
            .grow(1.0)
            .center_y()
            .gap(12.0)
            .child(icon("FolderOpen", 23.0, t.accent, false))
            .child(
                col()
                    .grow(1.0)
                    .min_w(0.0)
                    .gap(3.0)
                    .child(
                        row()
                            .w_full()
                            .center_y()
                            .gap(6.0)
                            .child(
                                label_text(str_at(share, "name"), 15.0, 650.0, t.text)
                                    .min_w(0.0)
                                    .wrap(),
                            )
                            .child(
                                label_text(s.tr("已共享"), 10.0, 600.0, t.success)
                                    .px(5.0)
                                    .py(2.0)
                                    .fill(t.success.alpha(0.10))
                                    .radius(4.0),
                            ),
                    )
                    .child(
                        label_text(str_at(share, "path"), 12.0, 400.0, t.muted)
                            .w_full()
                            .wrap()
                            .selectable(true),
                    ),
            );
        let paired = share_status(
            t,
            if writable { "PencilSimple" } else { "Eye" },
            s.tr(if writable { "可读写" } else { "只读" }),
            s.tr(if writable {
                "可查看与编辑"
            } else {
                "可查看与下载"
            }),
            if writable { t.accent_text } else { t.secondary },
        );
        let visitor = share_status(
            t,
            if web_mode == "password" {
                "LockKey"
            } else {
                "GlobeHemisphereWest"
            },
            s.tr(mode),
            s.tr(description),
            if web_mode == "disabled" {
                t.secondary
            } else {
                t.accent_text
            },
        );
        let edit = share.clone();
        let actions = row()
            .w(145.0)
            .gap(5.0)
            .center_y()
            .child(
                button(t, s.tr("管理访问"), Button::Secondary, move |s| {
                    open_share(s, &edit, ShareDialog::Access)
                })
                .disabled(busy(s)),
            )
            .child(folder_menu(s, t, share));
        table = table.child(
            row()
                .key(format!("share:{}", id(share)))
                .w_full()
                .min_h(64.0)
                .padding(16.0)
                .gap(16.0)
                .center_y()
                .border_sides([1.0, 0.0, 0.0, 0.0], t.border)
                .child(identity)
                .child(paired.w(128.0))
                .child(visitor.w(155.0))
                .child(actions),
        );
    }
    table
}

fn share_status(
    t: Theme,
    symbol: &str,
    title: String,
    description: String,
    color: rune::Color,
) -> El {
    row()
        .center_y()
        .gap(8.0)
        .child(icon(symbol, 16.0, color, false))
        .child(
            col()
                .min_w(0.0)
                .grow(1.0)
                .gap(3.0)
                .child(label_text(title, 13.0, 600.0, t.text).wrap())
                .child(label_text(description, 12.0, 400.0, t.muted).wrap()),
        )
}

fn folder_menu(s: &State, t: Theme, share: &Value) -> El {
    let share = share.clone();
    let name = str_at(&share, "name");
    let anchor = format!("sharing-folder-menu:{}", id(&share));
    icon_button(
        t,
        format!("{} {name}", s.tr("更多操作")),
        "DotsThree",
        |_| {},
    )
    .w(33.0)
    .key(anchor.clone())
    .disabled(busy(s))
    .on_press(move |s: &mut State, tx: &mut Tx| {
        let slug = str_at(&share["web"], "slug");
        let available = share["web"]["mode"] != "disabled"
            && !gateway_address(s).is_empty()
            && !slug.is_empty();
        let mut menu = rune::PopupMenu::new();
        if available {
            menu = menu.item(rune::PopupItem::new("link", s.tr("分享链接")));
            if share["web"]["mode"] == "password" {
                menu = menu.item(rune::PopupItem::new("password", s.tr("修改密码")));
            }
            menu = menu
                .item(rune::PopupItem::new("revoke", s.tr("撤销会话")))
                .separator();
        }
        let item = share.clone();
        menu = menu.item(rune::PopupItem::new("remove", s.tr("停止共享")));
        tx.popup_menu(
            menu,
            anchor.clone(),
            move |s: &mut State, choice, _: &mut Tx| match choice {
                Some("link") => {
                    let url = format!(
                        "{}/s/{}",
                        gateway_address(s).trim_end_matches('/'),
                        str_at(&item["web"], "slug")
                    );
                    s.dialog_value = json!({"url":url,"share":item});
                    s.data.remove("sharing-qr");
                    s.modal = "sharing-link";
                    s.call(
                        format!("sharing:qr:{url}"),
                        "web_gateway_qr_code",
                        json!({"url":url}),
                    );
                }
                Some("password") => open_share(s, &item, ShareDialog::ChangePassword),
                Some("revoke") => revoke(s, Some(item.clone())),
                Some("remove") => {
                    s.dialog_value = item.clone();
                    s.modal = "sharing-remove";
                }
                _ => {}
            },
        );
    })
}

fn text_button(t: Theme, title: String, action: impl Fn(&mut State) + 'static) -> El {
    row()
        .h(32.0)
        .px(8.0)
        .center()
        .radius(6.0)
        .hover(t.hover)
        .label(title.clone())
        .role("button")
        .child(label_text(title, 12.0, 450.0, t.accent_text))
        .on_press(action)
}

fn revoke(s: &mut State, share: Option<Value>) {
    s.dialog_value = json!({"all":share.is_none(),"share":share});
    s.modal = "sharing-revoke";
}

fn open_gateway(s: &mut State) {
    let config = s.datum("settings")["webFiles"].clone();
    s.field("site-name", str_at(&config, "siteName"));
    s.field(
        "site-port",
        config["port"].as_u64().unwrap_or(8767).to_string(),
    );
    s.dialog_value = json!({
        "sessionIdleMinutes":config["sessionIdleMinutes"].as_u64().unwrap_or(720),
        "allowVpnPrivate": flag(&config, "allowVpnPrivate")
    });
    s.modal = "sharing-gateway";
}

enum ShareDialog {
    Access,
    ChangePassword,
}

fn open_share(s: &mut State, share: &Value, dialog: ShareDialog) {
    s.dialog_value = share.clone();
    s.dialog_value["originalWritable"] = share["writable"].clone();
    match dialog {
        ShareDialog::Access => s.modal = "sharing-access",
        ShareDialog::ChangePassword => show_password(s),
    }
}

fn show_password(s: &mut State) {
    s.dialog_value["web"]["mode"] = json!("password");
    s.dialog_value["passwordVisible"] = json!(false);
    s.reset_web_password();
    s.modal = "sharing-password";
}

fn busy(s: &State) -> bool {
    s.datum(PENDING).as_bool().unwrap_or(false)
}

fn submit(s: &mut State, tag: &str, command: &str, args: Value) {
    if !busy(s) {
        s.store(PENDING, Value::Bool(true));
        s.call(tag, command, args);
    }
}

pub(crate) fn dismiss(s: &mut State) {
    if busy(s) {
        return;
    }
    s.modal = "";
    s.dialog_value = Value::Null;
    s.fields.remove("web-password");
    s.fields.remove("web-password-confirm");
    s.data.remove("sharing-qr");
}

fn update_gateway(s: &mut State, patch: Value) {
    submit(
        s,
        "sharing:gateway",
        "update_app_settings",
        json!({"patch":{"webFiles":patch}}),
    );
}

fn enable_gateway(s: &mut State) {
    if flag(&s.dialog_value, "acknowledged") {
        update_gateway(s, json!({"enabled":true}));
    }
}

fn submit_share(s: &mut State) {
    let writable = flag(&s.dialog_value, "writable");
    if writable != flag(&s.dialog_value, "originalWritable") {
        submit(
            s,
            "sharing:writable",
            "set_remote_file_share_writable",
            json!({"shareId":s.dialog_value["id"],"writable":writable}),
        );
    } else {
        submit_policy(s);
    }
}

fn submit_policy(s: &mut State) {
    let web = &s.dialog_value["web"];
    let password = s.field_text("web-password");
    let new_password = (s.modal == "sharing-password").then_some(password);
    submit(
        s,
        "sharing:policy",
        "set_remote_file_share_web_policy",
        json!({
            "shareId":s.dialog_value["id"], "newPassword":new_password,
            "policy":{"mode":web["mode"],"listed":web["listed"],"allowPreview":web["allowPreview"],"allowDownload":web["allowDownload"]}
        }),
    );
}

pub(crate) fn reply(s: &mut State, tag: &str, result: Result<Value, String>) {
    if let Some(url) = tag.strip_prefix("sharing:qr:") {
        if s.modal == "sharing-link" && s.dialog_value["url"] == url {
            match result {
                Ok(value) => s.store("sharing-qr", value),
                Err(error) => s.feedback(error, true),
            }
        }
        return;
    }
    s.data.remove(PENDING);
    match result {
        Ok(value) => match tag {
            "sharing:gateway" => {
                s.apply_settings(value);
                s.call("web-status", "get_web_gateway_status", Value::Null);
                if s.modal.starts_with("sharing-") {
                    dismiss(s);
                }
            }
            "sharing:writable" => {
                s.dialog_value["originalWritable"] = s.dialog_value["writable"].clone();
                s.call("local-shares", "get_local_file_shares", Value::Null);
                if s.modal.starts_with("sharing-") {
                    submit_policy(s);
                }
            }
            "sharing:folders" | "sharing:policy" => {
                s.call("local-shares", "get_local_file_shares", Value::Null);
                s.call("web-status", "get_web_gateway_status", Value::Null);
                if matches!(
                    s.modal,
                    "sharing-remove" | "sharing-access" | "sharing-password"
                ) {
                    dismiss(s);
                }
            }
            "sharing:revoke" => {
                s.call("web-status", "get_web_gateway_status", Value::Null);
                if s.modal == "sharing-revoke" {
                    dismiss(s);
                }
            }
            _ => {}
        },
        Err(error) => s.feedback(error, true),
    }
}

pub(crate) fn dialog(s: &State, t: Theme) -> El {
    let (title, body) = match s.modal {
        "sharing-enable" => enable_dialog(s, t),
        "sharing-gateway" => gateway_dialog(s, t),
        "sharing-password" => password_dialog(s, t),
        "sharing-revoke" => revoke_dialog(s, t),
        "sharing-remove" => remove_dialog(s, t),
        "sharing-link" => link_dialog(s, t),
        _ => access_dialog(s, t),
    };
    let description = match s.modal {
        "sharing-gateway" => s.tr("管理共享主页的网络与会话配置"),
        "sharing-access" => s.tr("分别控制已配对设备和浏览器访客"),
        _ => return modal(t, title, body, dismiss),
    };
    let mut header = row()
        .w_full()
        .center_y()
        .gap(12.0)
        .px(24.0)
        .pt(21.0)
        .pb(18.0)
        .child(
            col()
                .grow(1.0)
                .min_w(0.0)
                .gap(7.0)
                .child(heading(t, title.clone(), 20.0).wrap())
                .child(copy(t, description)),
        );
    if s.modal == "sharing-gateway" {
        let running = flag(s.datum("web-status"), "running");
        let tone = if running { t.success } else { t.muted };
        header = header.child(row().center_y().gap(7.0).child(dot(tone)).child(label_text(
            s.tr(if running { "运行中" } else { "已关闭" }),
            12.0,
            500.0,
            tone,
        )));
    }
    col()
        .absolute(0.0, 0.0)
        .transition(rune::Transition::none())
        .w_full()
        .h_full()
        .center()
        .backdrop_blur(7.0)
        .fill(rune::hex("#1c1e25").unwrap().alpha(0.34))
        .child(
            col()
                .key(s.modal)
                .sheet_in()
                .w(620.0_f32.min(t.width - 48.0))
                .max_h((t.height - 48.0).max(240.0))
                .min_h(0.0)
                .radius(16.0)
                .border(1.0, t.strong_border)
                .fill(t.raised)
                .box_shadow(rune::Shadow {
                    y: 24.0,
                    blur: 72.0,
                    color: rune::hex("#141826").unwrap().alpha(0.24),
                    ..Default::default()
                })
                .role("dialog")
                .label(title)
                .modal_trap()
                .child(header.child(icon_button(t, s.tr("关闭"), "X", dismiss)))
                .child(line(t))
                .child(scroller(body).shrink()),
        )
}

fn management_footer(
    s: &State,
    t: Theme,
    title: &str,
    enabled: bool,
    action: impl Fn(&mut State) + 'static,
) -> El {
    col().w_full().child(line(t)).child(
        row()
            .w_full()
            .justify_end()
            .px(24.0)
            .py(14.0)
            .gap(10.0)
            .fill(t.sunken)
            .child(button(t, s.tr("取消"), Button::Secondary, dismiss).disabled(busy(s)))
            .child(button(t, s.tr(title), Button::Primary, action).disabled(!enabled || busy(s))),
    )
}

fn footer(
    s: &State,
    t: Theme,
    title: &str,
    enabled: bool,
    action: impl Fn(&mut State) + 'static,
) -> El {
    row()
        .w_full()
        .pt(10.0)
        .gap(8.0)
        .justify_end()
        .child(button(t, s.tr("取消"), Button::Secondary, dismiss).disabled(busy(s)))
        .child(button(t, s.tr(title), Button::Primary, action).disabled(!enabled || busy(s)))
}

fn enable_dialog(s: &State, t: Theme) -> (String, El) {
    let confirmed = flag(&s.dialog_value, "acknowledged");
    let mut body = col().w_full().gap(12.0).child(copy(
        t,
        s.tr("开启后，浏览器可通过局域网访问本机共享内容。请注意："),
    ));
    for (symbol, title, description) in [
        (
            "GlobeHemisphereWest",
            "同一局域网设备可以连接",
            "任何连接到当前局域网的设备都可以尝试访问。",
        ),
        (
            "LockKey",
            "HTTP 不会加密密码和文件内容",
            "数据在传输中为明文。",
        ),
        (
            "WarningCircle",
            "请勿在公共 Wi-Fi 或端口转发环境开启",
            "仅适用于你信任的家庭、办公或专用网络。",
        ),
    ] {
        body = body.child(
            share_status(t, symbol, s.tr(title), s.tr(description), t.accent_text)
                .padding(12.0)
                .radius(9.0)
                .fill(t.sidebar),
        );
    }
    let acknowledgement = s.tr("我确认当前网络可信");
    body = body
        .child(
            row()
                .w_full()
                .center_y()
                .gap(8.0)
                .padding(10.0)
                .radius(8.0)
                .hover(t.hover)
                .role("checkbox")
                .checked(confirmed)
                .label(acknowledgement.clone())
                .child(
                    el().size(16.0, 16.0)
                        .radius(3.0)
                        .center()
                        .border(1.0, if confirmed { t.accent } else { t.strong_border })
                        .fill(if confirmed { t.accent } else { t.raised })
                        .child(if confirmed {
                            icon("Check", 12.0, rune::Color::WHITE, false)
                        } else {
                            el()
                        }),
                )
                .child(label_text(acknowledgement, 13.0, 650.0, t.text))
                .disabled(busy(s))
                .on_press(move |s: &mut State| s.dialog_value["acknowledged"] = json!(!confirmed)),
        )
        .child(footer(s, t, "开启访问", confirmed, enable_gateway));
    (s.tr("开启浏览器访问？"), body)
}

fn gateway_dialog(s: &State, t: Theme) -> (String, El) {
    let idle = s.dialog_value["sessionIdleMinutes"].as_u64().unwrap_or(720);
    let vpn = flag(&s.dialog_value, "allowVpnPrivate");
    let settings = &s.datum("settings")["webFiles"];
    let url = gateway_address(s).to_owned();
    let address = if url.is_empty() {
        s.tr("开启后生成访问地址")
    } else {
        url.clone()
    };
    let port = s
        .field_text("site-port")
        .trim()
        .parse::<u16>()
        .ok()
        .filter(|port| *port > 0);
    let can_save = port.is_some() && s.field_text("site-name").chars().count() <= 128;
    let idle_name = IDLE_OPTIONS
        .iter()
        .find(|(value, _)| *value == idle)
        .map_or_else(
            || format!("{idle} {}", s.tr("分钟")),
            |(_, name)| s.tr(name),
        );
    let session_options = row()
        .h(37.0)
        .center_y()
        .px(11.0)
        .radius(8.0)
        .role("combobox")
        .border(1.0, t.strong_border)
        .child(label_text(idle_name, 13.0, 460.0, t.text).grow(1.0))
        .child(icon("CaretDown", 14.0, t.secondary, false))
        .w_full()
        .disabled(busy(s))
        .key("sharing-session-ttl")
        .label(s.tr("会话有效期"))
        .on_press(move |s: &mut State, tx: &mut Tx| {
            let menu = rune::PopupMenu::picker(
                IDLE_OPTIONS
                    .iter()
                    .map(|(value, name)| (value.to_string(), s.tr(name))),
                &idle.to_string(),
            );
            tx.popup_menu(
                menu,
                "sharing-session-ttl",
                |s: &mut State, choice, _: &mut Tx| {
                    if let Some(value) = choice.and_then(|value| value.parse::<u64>().ok()) {
                        s.dialog_value["sessionIdleMinutes"] = json!(value);
                    }
                },
            );
        });
    let address_field = row()
        .w_full()
        .min_h(38.0)
        .px(11.0)
        .gap(8.0)
        .center_y()
        .border(1.0, t.strong_border)
        .radius(8.0)
        .child(
            copy(t, address)
                .grow(1.0)
                .min_w(0.0)
                .wrap()
                .selectable(true),
        )
        .child(
            button_tx(t, s.tr("复制访问地址"), Button::Quiet, {
                let url = url.clone();
                move |s, tx| {
                    tx.copy(url.clone());
                    s.feedback(s.tr("已复制"), false);
                }
            })
            .disabled(url.is_empty()),
        );
    let mut body = col()
        .w_full()
        .gap(18.0)
        .py(20.0)
        .px(24.0)
        .child(
            row()
                .w_full()
                .gap(10.0)
                .child(
                    labeled(
                        t,
                        s.tr("站点名称"),
                        field(s, t, "site-name", s.tr("使用设备名称"), false).disabled(busy(s)),
                    )
                    .grow(1.0)
                    .min_w(0.0),
                )
                .child(
                    labeled(
                        t,
                        s.tr("端口"),
                        field(s, t, "site-port", s.tr("端口"), false).disabled(busy(s)),
                    )
                    .w(120.0),
                ),
        )
        .child(labeled(t, s.tr("会话有效期"), session_options))
        .child(
            toggle_row(
                t,
                s.tr("允许 VPN 私网来源"),
                s.tr("允许来自 VPN 或覆盖网络的受信任设备访问共享主页。"),
                vpn,
                move |s| s.dialog_value["allowVpnPrivate"] = json!(!vpn),
            )
            .disabled(busy(s))
            .fill(t.sidebar)
            .radius(10.0)
            .border(1.0, t.border),
        )
        .child(labeled(t, s.tr("访问地址（只读）"), address_field));
    if flag(settings, "enabled") {
        body = body.child(
            row().child(
                label_text(s.tr("关闭浏览器访问"), 13.0, 550.0, t.danger)
                    .label(s.tr("关闭浏览器访问"))
                    .role("button")
                    .py(6.0)
                    .on_press(|s: &mut State| update_gateway(s, json!({"enabled":false})))
                    .disabled(busy(s)),
            ),
        );
    }
    body = col().w_full().child(body).child(management_footer(s,t,"保存设置",can_save,move |s| {
        if let Some(port) = port {
            update_gateway(s,json!({"port":port,"siteName":s.field_text("site-name"),"allowVpnPrivate":vpn,"sessionIdleMinutes":idle}));
        }
    }));
    (s.tr("浏览器访问设置"), body)
}

fn labeled(t: Theme, title: String, control: El) -> El {
    col()
        .gap(5.0)
        .child(label_text(title, 13.0, 600.0, t.text))
        .child(control)
}

fn access_dialog(s: &State, t: Theme) -> (String, El) {
    let share = &s.dialog_value;
    let writable = flag(share, "writable");
    let web = &share["web"];
    let paired = row()
        .w_full()
        .padding(4.0)
        .radius(9.0)
        .fill(t.sunken)
        .children(
            [(false, "只读", "Eye"), (true, "可读写", "PencilSimple")]
                .into_iter()
                .map(|(value, label, glyph)| {
                    let active = writable == value;
                    let tone = if active { t.accent_text } else { t.secondary };
                    row()
                        .grow(1.0)
                        .min_w(0.0)
                        .center()
                        .h(37.0)
                        .gap(8.0)
                        .radius(7.0)
                        .fill(if active { t.raised } else { t.sunken })
                        .border(1.0, if active { t.strong_border } else { t.sunken })
                        .label(s.tr(label))
                        .role("radio")
                        .checked(active)
                        .disabled(busy(s))
                        .child(icon(glyph, 16.0, tone, false))
                        .child(label_text(s.tr(label), 14.0, 540.0, tone))
                        .on_press(move |s: &mut State| s.dialog_value["writable"] = json!(value))
                }),
        );
    let mut modes = card(t).w_full();
    for (mode, title, desc, icon_name) in [
        (
            "disabled",
            "未开放",
            "不通过浏览器共享",
            "GlobeHemisphereWest",
        ),
        (
            "public",
            "局域网公开",
            "同一局域网内的访客无需密码",
            "GlobeHemisphereWest",
        ),
        ("password", "密码保护", "访客输入密码后访问", "LockKey"),
    ] {
        let selected = web["mode"] == mode;
        if mode != "disabled" {
            modes = modes.child(line(t));
        }
        modes = modes.child(
            row()
                .w_full()
                .min_h(63.0)
                .center_y()
                .gap(10.0)
                .px(14.0)
                .py(10.0)
                .child(
                    el().size(16.0, 16.0)
                        .radius(8.0)
                        .center()
                        .border(1.0, if selected { t.accent } else { t.strong_border })
                        .child(if selected { dot(t.accent) } else { el() }),
                )
                .child(
                    share_status(
                        t,
                        icon_name,
                        s.tr(title),
                        s.tr(desc),
                        if selected { t.accent } else { t.text },
                    )
                    .grow(1.0),
                )
                .fill(if selected { t.sidebar } else { t.raised })
                .hover(t.hover)
                .label(s.tr(title))
                .role("radio")
                .checked(selected)
                .disabled(busy(s))
                .on_press(move |s: &mut State| s.dialog_value["web"]["mode"] = json!(mode)),
        );
    }
    let mut visitors = card(t).w_full();
    for (key, title, symbol) in [
        ("listed", "在共享主页显示", "House"),
        ("allowPreview", "允许预览", "Eye"),
        ("allowDownload", "允许下载", "DownloadSimple"),
    ] {
        let value = flag(web, key);
        let title = s.tr(title);
        if key != "listed" {
            visitors = visitors.child(line(t));
        }
        visitors = visitors.child(
            row()
                .w_full()
                .center_y()
                .gap(8.0)
                .px(14.0)
                .min_h(43.0)
                .child(icon(symbol, 16.0, t.muted, false))
                .child(label_text(&title, 13.0, 500.0, t.text).grow(1.0))
                .child(
                    switch(t, title, value, move |s| {
                        s.dialog_value["web"][key] = json!(!value)
                    })
                    .checked(value)
                    .disabled(web["mode"] == "disabled" || busy(s)),
                ),
        );
    }
    let body = col()
        .w_full()
        .gap(18.0)
        .px(24.0)
        .py(18.0)
        .child(labeled(t, s.tr("已配对设备"), paired))
        .child(labeled(t, s.tr("浏览器访问"), modes))
        .child(labeled(t, s.tr("访客能力"), visitors))
        .child(copy(
            t,
            format!(
                "{} {} {}",
                s.tr("网关当前共"),
                num(s.datum("web-status"), "sessionCount"),
                s.tr("个浏览器会话")
            ),
        ));
    let body =
        col()
            .w_full()
            .child(body)
            .child(management_footer(s, t, "保存更改", true, |s| {
                if s.dialog_value["web"]["mode"] == "password"
                    && !flag(&s.dialog_value["web"], "hasPassword")
                {
                    show_password(s);
                } else {
                    submit_share(s);
                }
            }));
    (
        format!(
            "{}{}{}",
            s.tr("管理“"),
            str_at(share, "name"),
            s.tr("”访问")
        ),
        body,
    )
}

fn password_dialog(s: &State, t: Theme) -> (String, El) {
    let password = s.field_text("web-password");
    let confirmation = s.field_text("web-password-confirm");
    let len = password.chars().count();
    let valid = (8..=256).contains(&len) && password == confirmation;
    let visible = flag(&s.dialog_value, "passwordVisible");
    let toggle = |s: &mut State| {
        let visible = !flag(&s.dialog_value, "passwordVisible");
        s.dialog_value["passwordVisible"] = json!(visible);
        for key in ["web-password", "web-password-confirm"] {
            if let Some(edit) = s.fields.get_mut(key) {
                edit.set_revealed(visible);
            }
        }
    };
    let password_field = |key, title| {
        labeled(
            t,
            s.tr(title),
            row()
                .w_full()
                .gap(6.0)
                .child(
                    field(s, t, key, s.tr(title), false)
                        .grow(1.0)
                        .disabled(busy(s)),
                )
                .child(icon_button(
                    t,
                    s.tr(if visible {
                        "隐藏密码"
                    } else {
                        "显示密码"
                    }),
                    if visible { "EyeSlash" } else { "Eye" },
                    toggle,
                )),
        )
    };
    let title = format!(
        "{}{}",
        s.tr(if flag(&s.dialog_value["web"], "hasPassword") {
            "修改"
        } else {
            "设置"
        }),
        s.tr("访问密码")
    );
    let mut body = col()
        .w_full()
        .gap(10.0)
        .child(copy(
            t,
            format!(
                "{}{}{}",
                s.tr("为“"),
                str_at(&s.dialog_value, "name"),
                s.tr("”的浏览器访问添加保护")
            ),
        ))
        .child(password_field("web-password", "新密码"))
        .child(password_field("web-password-confirm", "确认密码"))
        .child(
            row()
                .center_y()
                .gap(7.0)
                .child(copy(
                    t,
                    format!(
                        "{}{}",
                        s.tr("安全强度："),
                        s.tr(if len >= 12 {
                            "良好"
                        } else if len >= 8 {
                            "可用"
                        } else {
                            "需加强"
                        })
                    ),
                ))
                .children([8, 10, 12].into_iter().map(|threshold| {
                    el().size(30.0, 4.0).radius(2.0).fill(if len >= threshold {
                        t.success
                    } else {
                        t.border
                    })
                })),
        )
        .child(copy(t, s.tr("至少 8 位，建议包含数字与符号")));
    if !confirmation.is_empty() && confirmation != password {
        body = body.child(label_text(
            s.tr("两次输入的密码不一致"),
            13.0,
            500.0,
            t.danger,
        ));
    }
    body = body
        .child(copy(
            t,
            s.tr("保存后会撤销此文件夹的旧会话，访客需要重新登录。"),
        ))
        .child(footer(s, t, "保存并撤销旧会话", valid, submit_share));
    (title, body)
}

fn destructive_footer(
    s: &State,
    t: Theme,
    title: &str,
    action: impl Fn(&mut State) + 'static,
) -> El {
    row()
        .w_full()
        .justify_end()
        .gap(8.0)
        .pt(10.0)
        .child(button(t, s.tr("取消"), Button::Secondary, dismiss).disabled(busy(s)))
        .child(button(t, s.tr(title), Button::Danger, action).disabled(busy(s)))
}

fn revoke_dialog(s: &State, t: Theme) -> (String, El) {
    let share = &s.dialog_value["share"];
    let all = flag(&s.dialog_value, "all");
    let choice = |label: String, global| {
        segment(t, label, all == global, move |s| {
            s.dialog_value["all"] = json!(global)
        })
        .role("radio")
        .checked(all == global)
        .disabled(busy(s))
    };
    let mut scope = col().gap(5.0).child(heading(t, s.tr("撤销范围"), 14.0));
    if !share.is_null() {
        scope = scope.child(choice(
            format!("{} {}", s.tr("仅"), str_at(share, "name")),
            false,
        ));
    }
    scope = scope.child(choice(
        format!(
            "{}{} {}",
            s.tr("所有共享（"),
            num(s.datum("web-status"), "sessionCount"),
            s.tr("个会话）")
        ),
        true,
    ));
    let body = col()
        .w_full()
        .gap(12.0)
        .child(copy(
            t,
            s.tr("已登录的浏览器会立即退出，但不会删除文件或关闭共享。"),
        ))
        .child(scope)
        .child(copy(
            t,
            s.tr("新访客仍可继续访问；密码保护的访客需要重新登录。"),
        ))
        .child(destructive_footer(s, t, "立即撤销", |s| {
            let share_id = (!flag(&s.dialog_value, "all")).then(|| id(&s.dialog_value["share"]));
            submit(
                s,
                "sharing:revoke",
                "revoke_web_sessions",
                json!({"shareId":share_id}),
            );
        }));
    (s.tr("撤销浏览器访问？"), body)
}

fn remove_dialog(s: &State, t: Theme) -> (String, El) {
    let name = str_at(&s.dialog_value, "name");
    let title = format!("{}{name}”？", s.tr("停止共享“"));
    let mut body = col()
        .w_full()
        .gap(12.0)
        .child(copy(t, s.tr("此操作会影响以下访问方式：")));
    for consequence in ["已配对设备将无法再访问", "浏览器访客将立即断开"] {
        body = body.child(
            row()
                .center_y()
                .gap(8.0)
                .child(icon("WarningCircle", 18.0, t.danger, false))
                .child(copy(t, s.tr(consequence))),
        );
    }
    body = body
        .child(copy(
            t,
            format!(
                "{}{name}{}",
                s.tr("本机文件不会被删除，“"),
                s.tr("”中的内容保持不变。")
            ),
        ))
        .child(destructive_footer(s, t, "停止共享", |s| {
            submit(
                s,
                "sharing:folders",
                "remove_remote_file_share",
                json!({"shareId":s.dialog_value["id"]}),
            )
        }));
    (title, body)
}

fn link_dialog(s: &State, t: Theme) -> (String, El) {
    let share = &s.dialog_value["share"];
    let protected = share["web"]["mode"] == "password";
    let url = str_at(&s.dialog_value, "url").to_owned();
    let copy_url = url.clone();
    let open_url = url.clone();
    let title = format!("{}{}”", s.tr("分享“"), str_at(share, "name"));
    let graphic = s
        .datum("sharing-qr")
        .as_str()
        .and_then(|data| data_image(data, [196.0, 196.0]));
    let mut body = col()
        .w_full()
        .gap(12.0)
        .items_center()
        .child(copy(t, s.tr("使用同一局域网中的浏览器打开")));
    if let Some(graphic) = graphic {
        body = body.child(graphic);
    }
    body = body
        .child(
            row()
                .gap(5.0)
                .center_y()
                .px(8.0)
                .py(5.0)
                .radius(6.0)
                .fill(t.accent_soft)
                .child(icon(
                    if protected {
                        "LockKey"
                    } else {
                        "GlobeHemisphereWest"
                    },
                    15.0,
                    t.accent_text,
                    false,
                ))
                .child(label_text(
                    s.tr(if protected {
                        "密码保护"
                    } else {
                        "局域网公开"
                    }),
                    12.0,
                    600.0,
                    t.accent_text,
                )),
        )
        .child(
            labeled(
                t,
                s.tr("访问链接"),
                row()
                    .w_full()
                    .center_y()
                    .gap(7.0)
                    .padding(7.0)
                    .radius(8.0)
                    .border(1.0, t.strong_border)
                    .child(copy(t, url).grow(1.0).min_w(0.0).wrap().selectable(true))
                    .child(button_tx(
                        t,
                        s.tr("复制链接"),
                        Button::Quiet,
                        move |s, tx| {
                            tx.copy(copy_url.clone());
                            s.feedback(s.tr("链接已复制"), false);
                        },
                    ))
                    .child(icon_button(
                        t,
                        s.tr("打开链接"),
                        "ArrowSquareOut",
                        move |s| s.call("quiet", "open_web_gateway_url", json!({"url":open_url})),
                    )),
            )
            .w_full(),
        )
        .child(copy(
            t,
            format!(
                "{}{}",
                s.tr("链接仅在当前局域网可用；"),
                s.tr(if protected {
                    "访客仍需输入访问密码。"
                } else {
                    "任何获得链接的局域网访客都能访问。"
                })
            ),
        ))
        .child(button(t, s.tr("完成"), Button::Secondary, dismiss));
    (title, body)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::protocol::Request;
    use std::sync::mpsc::{self, Receiver};

    #[cfg(feature = "headless")]
    #[test]
    fn capture_sharing_management_dialogs() {
        let Some(directory) = std::env::var_os("ARCRELAY_SHARING_REFERENCE_DIR") else {
            return;
        };
        let directory = std::path::PathBuf::from(directory);
        let fixture: Value = serde_json::from_slice(
            &std::fs::read(directory.join("settings-files-light-fixture.json")).unwrap(),
        )
        .unwrap();
        for name in ["sharing-gateway", "sharing-access"] {
            let data = fixture.clone();
            let factory = move |_: &[rune::Display]| -> Vec<rune::AnyWindowSpec> {
                let mut state = State::default();
                state.capture_settings_tab("files");
                for (tag, command) in [
                    ("settings", "get_app_settings"),
                    ("desktop", "get_bootstrap_state"),
                    ("web-status", "get_web_gateway_status"),
                    ("local-shares", "get_local_file_shares"),
                ] {
                    state.reply(tag.to_owned(), Ok(data[command].clone()));
                }
                if name == "sharing-gateway" {
                    open_gateway(&mut state);
                } else {
                    open_share(
                        &mut state,
                        &data["get_local_file_shares"][0],
                        ShareDialog::Access,
                    );
                }
                vec![
                    rune::WindowSpec::from_app(
                        "main",
                        rune::AppSpec::new(
                            "main",
                            (1180.0, 760.0),
                            State::default,
                            super::super::super::view,
                        )
                        .with_state(state),
                    )
                    .into(),
                ]
            };
            let output = directory.join(format!("{name}-rune.png"));
            rune::try_run_windows_with_args(
                rune::RunOptions::default(),
                vec![
                    "--at".into(),
                    "1.0".into(),
                    "--snap".to_owned(),
                    output.display().to_string(),
                    "--theme".to_owned(),
                    "light".to_owned(),
                ],
                factory,
            )
            .unwrap();
            assert!(output.is_file());
        }
    }

    fn window() -> (State, Receiver<Request>) {
        let (send, rx) = mpsc::channel();
        let state = State {
            host: Host {
                label: "main".into(),
                requests: Some(send),
                ..Host::default()
            },
            ..State::default()
        };
        (state, rx)
    }

    fn request(rx: &Receiver<Request>, command: &str) -> Value {
        for request in rx.try_iter() {
            if let Request::Call {
                command: name,
                args,
                ..
            } = request
                && name == command
            {
                return args;
            }
        }
        panic!("missing request {command}");
    }

    #[test]
    fn enable_requires_acknowledgement_and_keeps_the_dialog_open_after_failure() {
        let (mut s, rx) = window();
        s.modal = "sharing-enable";
        s.dialog_value = json!({"acknowledged":false});
        enable_gateway(&mut s);
        assert!(rx.try_recv().is_err());
        s.dialog_value["acknowledged"] = json!(true);
        enable_gateway(&mut s);
        enable_gateway(&mut s);
        assert_eq!(
            request(&rx, "update_app_settings"),
            json!({"patch":{"webFiles":{"enabled":true}}}),
        );
        assert!(rx.try_recv().is_err());
        dismiss(&mut s);
        assert_eq!(s.modal, "sharing-enable");
        reply(&mut s, "sharing:gateway", Err("port in use".into()));
        assert_eq!(s.modal, "sharing-enable");
        assert!(!busy(&s));
        enable_gateway(&mut s);
        request(&rx, "update_app_settings");
        reply(
            &mut s,
            "sharing:gateway",
            Ok(json!({"revision":1,"webFiles":{"enabled":true}})),
        );
        request(&rx, "get_web_gateway_status");
        assert!(s.modal.is_empty());
    }

    #[test]
    fn editing_access_preserves_an_existing_browser_password() {
        let (mut s, rx) = window();
        let share = json!({
            "id": "test-share", "writable": false,
            "web": {"mode": "password", "hasPassword": true, "listed": true,
                    "allowPreview": false, "allowDownload": true}
        });
        open_share(&mut s, &share, ShareDialog::Access);
        assert_eq!(s.modal, "sharing-access");
        s.dialog_value["web"]["listed"] = json!(false);
        submit_share(&mut s);
        let params = request(&rx, "set_remote_file_share_web_policy");
        assert_eq!(params["policy"]["mode"], "password");
        assert_eq!(params["policy"]["listed"], false);
        assert_eq!(params.get("newPassword"), Some(&Value::Null));
    }

    #[test]
    fn retries_browser_policy_without_repeating_successful_write_change() {
        let (mut s, rx) = window();
        open_share(
            &mut s,
            &json!({"id":"test-share","name":"Docs","writable":false,"web":{"mode":"password","listed":true,"allowPreview":false,"allowDownload":true}}),
            ShareDialog::ChangePassword,
        );
        assert_eq!(s.modal, "sharing-password");
        s.dialog_value["writable"] = json!(true);
        s.field("web-password", "example password");
        s.field("web-password-confirm", "example password");

        submit_share(&mut s);
        assert_eq!(
            request(&rx, "set_remote_file_share_writable"),
            json!({"shareId":"test-share","writable":true})
        );
        reply(&mut s, "sharing:writable", Ok(Value::Null));
        let params = request(&rx, "set_remote_file_share_web_policy");
        assert_eq!(params["shareId"], "test-share");
        assert_eq!(params["newPassword"], "example password");
        assert_eq!(
            params["policy"],
            json!({"mode":"password","listed":true,"allowPreview":false,"allowDownload":true})
        );

        reply(&mut s, "sharing:policy", Err("temporary failure".into()));
        assert_eq!(s.modal, "sharing-password");
        submit_share(&mut s);
        assert_eq!(request(&rx, "set_remote_file_share_web_policy"), params);
        reply(&mut s, "sharing:policy", Ok(Value::Null));
        assert!(s.field_text("web-password").is_empty());
        assert!(s.field_text("web-password-confirm").is_empty());
        assert!(s.modal.is_empty());
    }
}
