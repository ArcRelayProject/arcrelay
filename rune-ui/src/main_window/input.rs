use super::*;

const TABS: [(&str, &str, &str); 7] = [
    ("overview", "概览", "SquaresFour"),
    ("workspace", "显示器布局", "Monitor"),
    ("keyboard", "键盘与快捷键", "Keyboard"),
    ("gaze", "眼动控制", "Camera"),
    ("diagnostics", "诊断", "Info"),
    ("gestures", "多指手势实验", "Mouse"),
    ("settings", "设置", "Gear"),
];

impl State {
    pub(super) fn input_config(&self) -> &Value {
        if self.input_draft.is_object() {
            &self.input_draft
        } else {
            &self.datum("input")["configuration"]
        }
    }

    fn input_edit(&mut self) -> &mut Value {
        if self.input_draft.is_null() {
            self.input_draft = self.datum("input")["configuration"].clone();
        }
        &mut self.input_draft
    }

    fn preview_workspace(&mut self, command: &str) {
        self.preview_generation = self.preview_generation.wrapping_add(1);
        self.call(
            format!("workspace:{}", self.preview_generation),
            command,
            json!({"configuration":self.input_config()}),
        );
    }

    pub(super) fn workspace_reply(&mut self, tag: &str, result: Result<Value, String>) {
        if tag != format!("workspace:{}", self.preview_generation) {
            return;
        }
        match result {
            Ok(value) if value.is_object() => self.input_draft = value,
            Err(error) => self.feedback(error, true),
            _ => {}
        }
    }

    pub(super) fn reset_workspace(&mut self) {
        self.preview_generation = self.preview_generation.wrapping_add(1);
        self.input_draft = Value::Null;
    }

    pub(super) fn refresh_gaze(&self) {
        self.call("gaze", "get_gaze_status", Value::Null);
        self.call("cameras", "list_gaze_cameras", Value::Null);
        self.call("quiet", "set_gaze_preview_enabled", json!({"enabled":true}));
    }

    fn open_input_tab(&mut self, tab: &'static str) {
        if self.input_tab == tab {
            return;
        }
        self.leave_input();
        self.input_tab = tab;
        if tab == "gaze" {
            self.refresh_gaze();
        }
        if tab == "gestures" {
            self.show_gestures();
        }
    }

    pub(super) fn show_gestures(&mut self) {
        self.host.input_timer(Some(300));
        self.debug_event("shown", Value::Null);
    }

    pub(super) fn leave_input(&mut self) {
        self.host.input_timer(None);
        if self.input_tab == "gestures" {
            self.debug_event("hidden", Value::Null);
        }
        if self.input_tab == "gaze" {
            self.cancel_calibration();
            self.call(
                "quiet",
                "set_gaze_preview_enabled",
                json!({"enabled":false}),
            );
            self.data.remove("gaze-preview");
        }
    }

    fn save_input(&self) {
        if self.input_draft.is_object() {
            self.call(
                "input-saved",
                "save_input_workspace",
                json!({"configuration":self.input_draft}),
            );
        }
    }

    fn edit_display(&mut self, display: Value) {
        for key in ["x", "y", "width", "height"] {
            self.field(
                &format!("input-display-{key}"),
                compact(&display["deskRectUm"][key]),
            );
        }
        self.dialog_value = display;
        self.modal = "input-display";
    }

    fn drag_display(&mut self, id: &str, x: f32, y: f32, scale: f32) {
        let rect = &mut self.input_edit()["layout"]["displays"][id]["deskRectUm"];
        if rect.is_object() && scale > 0.0 {
            let x = rect["x"].as_i64().unwrap_or(0) + (x / scale).round() as i64;
            let y = rect["y"].as_i64().unwrap_or(0) + (y / scale).round() as i64;
            rect["x"] = json!(x);
            rect["y"] = json!(y);
            self.preview_workspace("preview_input_workspace");
        }
    }

    pub(super) fn input_keys(&mut self, event: &KeyEvent) -> bool {
        if self.page != Page::Input
            || self.input_tab != "keyboard"
            || !flag(self.datum("keyboard-test"), "active")
        {
            return false;
        }
        if matches!(event.key, Key::Escape) {
            self.store("keyboard-test", json!({"active":false}));
            return true;
        }
        self.store("keyboard-test",json!({"active":true,"key":format!("{:?}",event.key),"mods":format!("{:?}",event.mods)}));
        true
    }
}

pub(super) fn view(s: &State, t: Theme) -> El {
    let tab = if s.input_tab.is_empty() {
        "overview"
    } else {
        s.input_tab
    };
    let config = s.input_config();
    let enabled = flag(config, "inputSharingEnabled");
    let controls = row()
        .gap(8.0)
        .child(button_icon(
            t,
            s.tr("刷新"),
            Button::Secondary,
            "ArrowClockwise",
            |s| s.refresh(),
        ))
        .child(switch(t, s.tr("跨屏输入"), enabled, move |s| {
            s.call(
                "input",
                "set_input_sharing_enabled",
                json!({"enabled":!enabled}),
            )
        }));
    let content = match tab {
        "workspace" => workspace(s, t),
        "keyboard" => keyboard(s, t),
        "gaze" => gaze(s, t),
        "diagnostics" => diagnostics(s, t),
        "gestures" => s.debug_view(t),
        "settings" => options(s, t),
        _ => overview(s, t),
    };
    col()
        .min_w(0.0)
        .min_h(0.0)
        .child(
            header(
                t,
                s.tr("跨屏输入"),
                s.tr("用同一套鼠标和键盘控制多台设备。"),
                controls,
            )
            .px(28.0)
            .pt(22.0)
            .pb(13.0),
        )
        .child(
            row()
                .gap(6.0)
                .px(28.0)
                .pb(10.0)
                .children(TABS.into_iter().map(|(key, label, _)| {
                    segment(t, s.tr(label), tab == key, move |s| s.open_input_tab(key))
                })),
        )
        .child(line(t))
        .child(scroller(col().w_full().px(28.0).pt(15.0).pb(25.0).child(content)).grow(1.0))
}

fn overview(s: &State, t: Theme) -> El {
    let snapshot = s.datum("input");
    let permission = str_at(&s.desktop, "inputPermission");
    let controls = row()
        .gap(7.0)
        .child(button_icon(
            t,
            s.tr("配置显示器"),
            Button::Primary,
            "Monitor",
            |s| s.open_input_tab("workspace"),
        ))
        .child(button(t, s.tr("连接设备"), Button::Secondary, |s| {
            s.modal = "input-peer"
        }));
    let controller = str_at(snapshot, "controller");
    let local = controller == str_at(snapshot, "serviceInstanceId") && !controller.is_empty();
    let can_take = [
        "canCapturePointer",
        "canCaptureKeyboard",
        "canSuppressLocalInput",
    ]
    .iter()
    .all(|key| flag(&snapshot["capabilities"], key));
    let mut body = col().gap(16.0).child(
        card(t)
            .padding(14.0)
            .gap(10.0)
            .child(heading(t, s.tr("控制工作区"), 23.0))
            .child(copy(t, s.tr("将显示器按桌面上的实际位置排列。")))
            .child(controls),
    );
    if permission == "Denied" {
        body = body.child(card(t).child(item_row(
            t,
            s.tr("缺少输入权限"),
            "",
            button(t, s.tr("前往系统设置"), Button::Primary, |s| {
                s.retrieve("open_input_permission_settings")
            }),
        )));
    }
    body = body.child(section(
        t,
        s.tr("当前控制"),
        card(t).child(item_row(
            t,
            s.tr(if controller.is_empty() {
                "当前无人控制"
            } else if local {
                "本机正在控制"
            } else {
                "远程设备正在控制"
            }),
            "",
            button(
                t,
                s.tr(if local {
                    "释放控制"
                } else {
                    "接管控制"
                }),
                Button::Secondary,
                move |s| {
                    s.call(
                        "input",
                        if local {
                            "release_input_control"
                        } else {
                            "take_input_control"
                        },
                        Value::Null,
                    )
                },
            )
            .disabled(!local && !can_take),
        )),
    ));
    let mut peers = card(t);
    for peer in list(&snapshot["nearbyPeers"]) {
        let connected = flag(peer, "connected");
        let value = peer.clone();
        peers=peers.child(item_row(t,str_at(peer,"displayName"),list(&peer["addresses"]).iter().filter_map(Value::as_str).collect::<Vec<_>>().join(", "),
            button(t,s.tr(if connected{"移除设备"}else{"连接"}),Button::Secondary,move|s|{
                let args=json!({"serviceInstanceId":value["serviceInstanceId"],"addresses":value["addresses"],"port":value["port"]});
                s.call("input",if connected{"forget_input_peer"}else{"connect_input_peer"},args);
            })));
    }
    if list(&snapshot["nearbyPeers"]).is_empty() {
        peers = peers.child(empty(
            t,
            "WifiHigh",
            s.tr("尚未发现附近设备"),
            s.tr("确保两台设备在同一局域网，并且已打开 ArcRelay。"),
        ));
    }
    body.child(section(t, s.tr("附近设备"), peers))
}

fn workspace(s: &State, t: Theme) -> El {
    let config = s.input_config();
    let displays: Vec<_> = config["layout"]["displays"]
        .as_object()
        .into_iter()
        .flat_map(|map| map.values())
        .collect();
    let mut canvas = col()
        .w_full()
        .h(325.0)
        .min_w(0.0)
        .radius(13.0)
        .border(1.0, t.border)
        .fill(t.sunken)
        .clip_rounded(0.0);
    if displays.is_empty() {
        canvas = canvas.items_center().justify_center().child(empty(
            t,
            "Monitor",
            s.tr("没有可用的显示器"),
            s.tr("连接设备以编辑显示器布局。"),
        ));
    } else {
        let dimension =
            |display: &Value, key: &str| display["deskRectUm"][key].as_f64().unwrap_or(0.0) as f32;
        let x_min = displays
            .iter()
            .map(|item| dimension(item, "x"))
            .fold(f32::INFINITY, f32::min);
        let y_min = displays
            .iter()
            .map(|item| dimension(item, "y"))
            .fold(f32::INFINITY, f32::min);
        let x_max = displays
            .iter()
            .map(|item| dimension(item, "x") + dimension(item, "width"))
            .fold(f32::NEG_INFINITY, f32::max);
        let y_max = displays
            .iter()
            .map(|item| dimension(item, "y") + dimension(item, "height"))
            .fold(f32::NEG_INFINITY, f32::max);
        let scale = (575.0 / (x_max - x_min).max(1.0)).min(235.0 / (y_max - y_min).max(1.0));
        for display in displays {
            let id = str_at(display, "displayId").to_owned();
            let label = str_at(display, "name");
            let spec = display.clone();
            let local = display["deviceId"] == s.datum("input")["serviceInstanceId"];
            let x = 28.0 + (dimension(display, "x") - x_min) * scale;
            let y = 28.0 + (dimension(display, "y") - y_min) * scale;
            let w = (dimension(display, "width") * scale).max(74.0);
            let h = (dimension(display, "height") * scale).max(48.0);
            canvas = canvas.child(
                col()
                    .key(format!("display-{id}"))
                    .absolute(x, y)
                    .size(w, h)
                    .padding(6.0)
                    .gap(5.0)
                    .items_center()
                    .justify_center()
                    .radius(9.0)
                    .border(2.0, if local { t.accent } else { t.strong_border })
                    .fill(if local { t.accent_soft } else { t.raised })
                    .role("button")
                    .label(label.to_owned())
                    .on_double_press(move |s: &mut State| s.edit_display(spec.clone()))
                    .on_drag(move |s: &mut State, drag: &mut rune::Drag, _: &mut Tx| {
                        if drag.phase == rune::Phase::Up && !drag.cancelled() {
                            s.drag_display(&id, drag.dx, drag.dy, scale);
                        }
                    })
                    .child(icon("Monitor", 22.0, t.accent, false))
                    .child(strong(t, label).max_lines(1)),
            );
        }
    }
    let mut portals = card(t);
    for portal in list(&config["layout"]["portals"]) {
        let value = portal.clone();
        let portal_id = str_at(portal, "portalId").to_owned();
        portals = portals.child(item_row(
            t,
            format!(
                "{} → {}",
                str_at(portal, "sourceEdge"),
                str_at(portal, "targetEdge")
            ),
            str_at(portal, "status"),
            row()
                .gap(5.0)
                .child(button(t, s.tr("编辑"), Button::Secondary, move |s| {
                    s.dialog_value = value.clone();
                    s.field("portal-inset", compact(&value["insetUm"]));
                    s.field(
                        "portal-dwell",
                        compact(&value["activationPolicy"]["Dwell"]["milliseconds"]),
                    );
                    s.modal = "input-portal";
                }))
                .child(icon_button(t, s.tr("移除"), "Trash", move |s| {
                    if let Some(portals) = s.input_edit()["layout"]["portals"].as_array_mut() {
                        portals.retain(|portal| portal["portalId"] != portal_id);
                        s.preview_workspace("preview_input_workspace");
                    }
                })),
        ));
    }
    col().gap(12.0)
        .child(row().gap(7.0).center_y().child(heading(t,s.tr("显示器布局"),20.0).grow(1.0))
            .child(button(t,s.tr("自动排列"),Button::Secondary,|s|s.preview_workspace("arrange_input_workspace")).disabled(!config.is_object()))
            .child(button(t,s.tr("恢复"),Button::Secondary,|s|s.reset_workspace()).disabled(s.input_draft.is_null()))
            .child(button(t,s.tr("保存布局"),Button::Primary,|s|s.save_input()).disabled(s.input_draft.is_null())))
        .child(canvas)
        .child(section(t,s.tr("跨屏通道"),portals.child(item_row(t,s.tr("添加通道"),"",
            button(t,s.tr("添加"),Button::Secondary,|s|{
                let Some(displays)=s.input_config()["layout"]["displays"].as_object()else{return};
                let mut ids=displays.keys();
                let (Some(source),Some(target))=(ids.next(),ids.next())else{return};
                s.dialog_value=json!({"portalId":uuid::Uuid::new_v4().to_string(),"sourceDisplay":source,"targetDisplay":target,
                    "sourceEdge":"Right","targetEdge":"Left","sourceSegment":{"startUm":0,"endUm":100000},"targetSegment":{"startUm":0,"endUm":100000},
                    "direction":"Bidirectional","activationPolicy":"Immediate","allowWhileDragging":true,"insetUm":5000,"hysteresisUm":2500,"status":"Active"});
                s.field("portal-inset","5000");s.field("portal-dwell","400");s.modal="input-portal";
            }).disabled(config["layout"]["displays"].as_object().is_none_or(|displays|displays.len()<2))))))
}

fn keyboard(s: &State, t: Theme) -> El {
    let config = s.input_config();
    let mut profiles = card(t);
    for profile in list(&config["keyboardProfiles"]) {
        let draft = profile.clone();
        let kind = str_at(profile, "kind").to_owned();
        let active = config["activeKeyboardProfile"] == kind;
        profiles = profiles.child(item_row(
            t,
            s.tr(str_at(profile, "name")),
            str_at(profile, "textStrategy"),
            row()
                .gap(7.0)
                .child(button(t, s.tr("编辑"), Button::Secondary, move |s| {
                    s.dialog_value = draft.clone();
                    s.field("input-profile-name", str_at(&draft, "name"));
                    s.field("input-hid-key", "");
                    s.field("input-hid-mods", "");
                    s.modal = "input-profile";
                }))
                .child(
                    button(
                        t,
                        s.tr(if active { "使用中" } else { "使用" }),
                        Button::Primary,
                        move |s| {
                            s.input_edit()["activeKeyboardProfile"] = json!(kind);
                            s.save_input();
                        },
                    )
                    .disabled(active),
                ),
        ));
    }
    let test = s.datum("keyboard-test");
    let active = flag(test, "active");
    let mut consumer = card(t);
    for (index, entry) in list(&config["consumerShortcuts"]).iter().enumerate() {
        consumer = consumer.child(item_row(
            t,
            str_at(entry, "action"),
            format!("HID {} · {}", num(entry, "key"), num(entry, "modifiers")),
            icon_button(t, s.tr("删除"), "Trash", move |s| {
                if let Some(value) = s.input_edit()["consumerShortcuts"].as_array_mut()
                    && index < value.len()
                {
                    value.remove(index);
                }
                s.save_input();
            }),
        ));
    }
    let mut mappings = row()
        .gap(5.0)
        .child(field(s, t, "consumer-key", "HID", false).w(90.0))
        .child(field(s, t, "consumer-modifiers", s.tr("修饰键"), false).w(85.0));
    for (kind, label) in [
        ("PlayPause", "播放 / 暂停"),
        ("VolumeDown", "减小音量"),
        ("VolumeUp", "增大音量"),
        ("BrightnessDown", "降低亮度"),
        ("BrightnessUp", "增加亮度"),
    ] {
        mappings = mappings.child(button(t, s.tr(label), Button::Secondary, move |s| {
            let key = s.field_text("consumer-key").parse::<u16>();
            let modifiers = s
                .field_text("consumer-modifiers")
                .parse::<u8>()
                .unwrap_or(0);
            if let Ok(key) = key {
                if let Some(shortcuts) = s.input_edit()["consumerShortcuts"].as_array_mut() {
                    shortcuts.push(json!({"key":key,"modifiers":modifiers,"action":kind}));
                }
                s.save_input();
            }
        }));
    }
    col()
        .gap(14.0)
        .child(section(t, s.tr("键盘配置"), profiles))
        .child(section(
            t,
            s.tr("按键测试"),
            card(t).child(item_row(
                t,
                s.tr("键盘测试"),
                format!("{} {}", str_at(test, "key"), str_at(test, "mods")),
                button(
                    t,
                    s.tr(if active {
                        "停止测试"
                    } else {
                        "开始测试"
                    }),
                    Button::Secondary,
                    move |s| s.store("keyboard-test", json!({"active":!active})),
                ),
            )),
        ))
        .child(section(
            t,
            s.tr("媒体键"),
            consumer.child(col().padding(8.0).child(mappings)),
        ))
}

fn gaze(s: &State, t: Theme) -> El {
    let status = s.datum("gaze");
    let model = &status["modelPack"];
    let camera = s.field_text("gaze-camera");
    let running = matches!(str_at(status, "state"), "tracking" | "calibrating")
        || (num(status, "capturedFrames") > 0
            && status["state"] != "idle"
            && status["state"] != "stopped");
    let mut cameras = col().gap(6.0);
    for item in list(s.datum("cameras")) {
        let id = id(item);
        let selected = id == camera;
        cameras = cameras.child(segment(t, str_at(item, "name"), selected, move |s| {
            s.field("gaze-camera", &id)
        }));
    }
    let mut body = col()
        .gap(13.0)
        .child(section(
            t,
            s.tr("相机"),
            card(t).padding(11.0).gap(8.0).child(cameras).child(
                row()
                    .gap(8.0)
                    .child(button(t, s.tr("刷新相机"), Button::Secondary, |s| {
                        s.refresh_gaze()
                    }))
                    .child(button(t, s.tr("相机权限"), Button::Secondary, |s| {
                        s.retrieve("open_camera_permission_settings")
                    }))
                    .child(
                        button(
                            t,
                            s.tr(if running {
                                "停止追踪"
                            } else {
                                "启动追踪"
                            }),
                            Button::Primary,
                            move |s| {
                                if running {
                                    s.cancel_calibration();
                                    s.call("gaze", "stop_gaze_tracking", Value::Null);
                                } else {
                                    s.call(
                                        "gaze",
                                        "start_gaze_tracking",
                                        json!({"cameraId":s.field_text("gaze-camera")}),
                                    );
                                }
                            },
                        )
                        .disabled(!running && camera.is_empty()),
                    ),
            ),
        ))
        .child(section(
            t,
            s.tr("眼动模型"),
            card(t).child(item_row(
                t,
                str_at(model, "state"),
                str_at(model, "error"),
                row()
                    .gap(7.0)
                    .child(button(t, s.tr("安装模型"), Button::Secondary, |s| {
                        s.call("gaze", "install_gaze_models", Value::Null)
                    }))
                    .child(button(t, s.tr("移除模型"), Button::Danger, |s| {
                        s.ask(s.tr("移除眼动模型？"), "", |s| {
                            s.call("gaze", "remove_gaze_models", Value::Null)
                        })
                    })),
            )),
        ));
    let preview = s.datum("gaze-preview");
    if let Some(image) = data_image(str_at(preview, "imageDataUrl"), [340.0, 200.0]) {
        body = body.child(section(
            t,
            s.tr("相机预览"),
            image.radius(10.0).clip_rounded(0.0),
        ));
    }
    let targets = &s.calibration.targets;
    let calibrating = !targets.is_empty();
    let place = s.calibration.index;
    let calibration_controls = if calibrating {
        row()
            .gap(7.0)
            .child(copy(t, s.calibration.description(s)))
            .child(button(
                t,
                s.tr("取消标定"),
                Button::Secondary,
                State::cancel_calibration,
            ))
    } else {
        row()
            .gap(7.0)
            .child(
                button(t, s.tr("开始标定"), Button::Primary, |s| {
                    s.begin_calibration(None)
                })
                .disabled(camera.is_empty()),
            )
            .child(button(t, s.tr("清除标定"), Button::Secondary, |s| {
                s.call("gaze", "clear_gaze_calibration", Value::Null)
            }))
    };
    let calibration_label = if calibrating {
        format!("{} / {}", place + 1, targets.len())
    } else {
        s.tr(if flag(status, "calibrated") {
            "已标定"
        } else {
            "未标定"
        })
    };
    let mut calibration = card(t).child(item_row(t, calibration_label, "", calibration_controls));
    if !calibrating
        && flag(status, "calibrated")
        && let Some(displays) = s.datum("input")["configuration"]["layout"]["displays"].as_object()
    {
        for display in displays.values() {
            let id = str_at(display, "displayId").to_owned();
            if s.datum("input")["displayAvailability"][&id] == "Offline" {
                continue;
            }
            calibration = calibration.child(item_row(
                t,
                str_at(display, "name"),
                "",
                button(t, s.tr("优化标定"), Button::Secondary, move |s| {
                    s.begin_calibration(Some(id.clone()))
                })
                .disabled(camera.is_empty()),
            ));
        }
    }
    body.child(section(t, s.tr("眼动标定"), calibration))
        .child(section(
            t,
            s.tr("本人识别"),
            card(t)
                .child(item_row(
                    t,
                    s.tr("在场状态"),
                    str_at(status, "presenceState"),
                    copy(t, str_at(status, "presenceProfileName")),
                ))
                .child(item_row(
                    t,
                    s.tr("登记本人"),
                    format!(
                        "{} / {}",
                        num(status, "presenceEnrollmentSamples"),
                        num(status, "presenceEnrollmentRequiredSamples")
                    ),
                    row()
                        .gap(6.0)
                        .child(field(s, t, "presence-name", s.tr("名称"), false).w(130.0))
                        .child(button(t, s.tr("开始登记"), Button::Secondary, |s| {
                            s.call(
                                "gaze",
                                "begin_presence_enrollment",
                                json!({"displayName":s.field_text("presence-name")}),
                            )
                        }))
                        .child(button(t, s.tr("取消"), Button::Quiet, |s| {
                            s.call("gaze", "cancel_presence_enrollment", Value::Null)
                        }))
                        .child(button(t, s.tr("清除"), Button::Danger, |s| {
                            s.call("gaze", "clear_presence_profile", Value::Null)
                        })),
                )),
        ))
}

fn diagnostics(s: &State, t: Theme) -> El {
    let snapshot = s.datum("input");
    let metrics = s.datum("input-metrics");
    let mut body = col().gap(12.0);
    let mut stats = card(t);
    for (key, label) in [
        ("receiveHz", "接收频率"),
        ("quartzHz", "应用频率"),
        ("averageGapUs", "平均间隔"),
        ("maximumGapUs", "最大间隔"),
        ("averageApplyUs", "平均应用耗时"),
        ("maximumTransportStallUs", "传输最大停顿"),
    ] {
        stats = stats.child(item_row(
            t,
            s.tr(label),
            "",
            copy(t, compact(&metrics[key])),
        ));
    }
    body = body.child(section(t, s.tr("输入延迟"), stats));
    let mut details = card(t);
    for item in list(&snapshot["diagnostics"]).iter().rev().take(60) {
        details = details.child(item_row(
            t,
            str_at(item, "category"),
            str_at(item, "message"),
            copy(t, time(item, "timestampMs")),
        ));
    }
    body.child(section(t, s.tr("连接诊断"), details)).child(
        row()
            .gap(7.0)
            .child(button(t, s.tr("导出诊断包"), Button::Secondary, |s| {
                s.retrieve("export_diagnostic_bundle")
            }))
            .child(button(
                t,
                s.tr("打开日志目录"),
                Button::Secondary,
                |s| s.retrieve("open_log_directory"),
            )),
    )
}

fn options(s: &State, t: Theme) -> El {
    let config = s.input_config();
    let right = flag(config, "rightOptionRawMode");
    let history = config["horizontalScrollBehavior"] == "NavigateHistory";
    col().gap(11.0).child(section(
        t,
        s.tr("跨屏输入设置"),
        card(t)
            .child(toggle_row(
                t,
                s.tr("右 Option 原始按键模式"),
                "",
                right,
                move |s| {
                    s.input_edit()["rightOptionRawMode"] = json!(!right);
                    s.save_input();
                },
            ))
            .child(toggle_row(
                t,
                s.tr("水平滚动用于浏览历史"),
                "",
                history,
                move |s| {
                    s.input_edit()["horizontalScrollBehavior"] = json!(if history {
                        "NativeScroll"
                    } else {
                        "NavigateHistory"
                    });
                    s.save_input();
                },
            ))
            .child(item_row(
                t,
                s.tr("输入权限"),
                s.tr(str_at(&s.desktop, "inputPermission")),
                button(t, s.tr("前往系统设置"), Button::Secondary, |s| {
                    s.retrieve("open_input_permission_settings")
                }),
            )),
    ))
}

pub(super) fn dialog(s: &State, t: Theme) -> El {
    let mut body = col().gap(8.0);
    let title = match s.modal {
        "input-peer" => {
            body = body.child(overview(s, t));
            s.tr("连接设备")
        }
        "input-display" => {
            let value = &s.dialog_value;
            let display = str_at(value, "displayId").to_owned();
            let exclude = display.clone();
            body = body.child(strong(t, str_at(value, "name")));
            for (key, label) in [
                ("input-display-x", "X"),
                ("input-display-y", "Y"),
                ("input-display-width", "宽度"),
                ("input-display-height", "高度"),
            ] {
                body = body.child(item_row(
                    t,
                    s.tr(label),
                    "",
                    field(s, t, key, s.tr(label), false).w(180.0),
                ));
            }
            body = body.child(
                row()
                    .gap(7.0)
                    .justify_end()
                    .child(button(
                        t,
                        s.tr("从布局移除"),
                        Button::Danger,
                        move |s| {
                            let config = s.input_edit();
                            if let Some(excluded) = config["excludedDisplays"].as_array_mut() {
                                excluded.push(json!(exclude));
                            }
                            if let Some(displays) = config["layout"]["displays"].as_object_mut() {
                                displays.remove(&exclude);
                            }
                            if let Some(portals) = config["layout"]["portals"].as_array_mut() {
                                portals.retain(|p| {
                                    p["sourceDisplay"] != exclude && p["targetDisplay"] != exclude
                                });
                            }
                            s.preview_workspace("preview_input_workspace");
                            s.modal = "";
                        },
                    ))
                    .child(button(t, s.tr("保存"), Button::Primary, move |s| {
                        let geometry = [
                            ("x", "input-display-x"),
                            ("y", "input-display-y"),
                            ("width", "input-display-width"),
                            ("height", "input-display-height"),
                        ];
                        let mut values = serde_json::Map::new();
                        for (axis, field) in geometry {
                            let Ok(value) = s.field_text(field).parse::<i64>() else {
                                return;
                            };
                            if matches!(axis, "width" | "height") && value <= 0 {
                                return;
                            }
                            values.insert(axis.to_owned(), json!(value));
                        }
                        s.input_edit()["layout"]["displays"][&display]["deskRectUm"] =
                            Value::Object(values);
                        s.preview_workspace("preview_input_workspace");
                        s.modal = "";
                    })),
            );
            s.tr("显示器详情")
        }
        "input-portal" => {
            let value = &s.dialog_value;
            for (property, label) in [("sourceDisplay", "起点"), ("targetDisplay", "终点")] {
                let mut choices = row().gap(4.0);
                for display in s.input_config()["layout"]["displays"]
                    .as_object()
                    .into_iter()
                    .flat_map(|map| map.values())
                {
                    let id = str_at(display, "displayId").to_owned();
                    choices = choices.child(segment(
                        t,
                        str_at(display, "name"),
                        value[property] == id,
                        move |s| s.dialog_value[property] = json!(id),
                    ));
                }
                body = body.child(item_row(t, s.tr(label), "", choices));
            }
            for (property, label) in [("sourceEdge", "起点边缘"), ("targetEdge", "终点边缘")]
            {
                let choices = row().gap(4.0).children(
                    [
                        ("Left", "左"),
                        ("Right", "右"),
                        ("Top", "上"),
                        ("Bottom", "下"),
                    ]
                    .into_iter()
                    .map(|(key, side)| {
                        segment(t, s.tr(side), value[property] == key, move |s| {
                            s.dialog_value[property] = json!(key)
                        })
                    }),
                );
                body = body.child(item_row(t, s.tr(label), "", choices));
            }
            body=body.child(toggle_row(t,s.tr("双向"),"",value["direction"]=="Bidirectional",|s|{
                s.dialog_value["direction"]=json!(if s.dialog_value["direction"]=="Bidirectional"{"OneWay"}else{"Bidirectional"});
            })).child(toggle_row(t,s.tr("允许拖动时跨屏"),"",flag(value,"allowWhileDragging"),|s|{
                s.dialog_value["allowWhileDragging"]=json!(!flag(&s.dialog_value,"allowWhileDragging"));
            })).child(field(s,t,"portal-inset",s.tr("边缘偏移"),false))
                .child(item_row(t,s.tr("边缘测试"),compact(s.datum("edge-test")),button(t,s.tr("测试"),Button::Secondary,|s|{
                    let display=s.dialog_value["sourceDisplay"].clone();
                    let rect=&s.input_config()["layout"]["displays"][display.as_str().unwrap_or("")]["deskRectUm"];
                    let (x,y,w,h)=(rect["x"].as_i64().unwrap_or(0),rect["y"].as_i64().unwrap_or(0),rect["width"].as_i64().unwrap_or(0),rect["height"].as_i64().unwrap_or(0));
                    let (px,py,dx,dy)=match str_at(&s.dialog_value,"sourceEdge"){
                        "Left"=>(x+1,y+h/2,-100,0),"Top"=>(x+w/2,y+1,0,-100),"Bottom"=>(x+w/2,y+h-1,0,100),_=>(x+w-1,y+h/2,100,0)
                    };
                    s.call("edge-test","test_input_edge",json!({"request":{"displayId":display,"pointXUm":px,"pointYUm":py,"deltaXUm":dx,"deltaYUm":dy},"configuration":s.input_config()}));
                })))
                .child(row().justify_end().child(button(t,s.tr("保存"),Button::Primary,|s|{
                    let mut portal=s.dialog_value.clone();
                    if portal["sourceDisplay"]==portal["targetDisplay"]{return;}
                    if let Ok(value)=s.field_text("portal-inset").parse::<u32>(){portal["insetUm"]=json!(value);}
                    if let Some(portals)=s.input_edit()["layout"]["portals"].as_array_mut(){
                        if let Some(previous)=portals.iter_mut().find(|previous|previous["portalId"]==portal["portalId"]){*previous=portal;}
                        else{portals.push(portal);}
                    }
                    s.preview_workspace("preview_input_workspace");s.modal="";
                })));
            s.tr("跨屏通道")
        }
        _ => {
            let draft = &s.dialog_value;
            body = body
                .child(field(s, t, "input-profile-name", s.tr("名称"), false))
                .child(
                    row().gap(5.0).children(
                        [
                            ("UseTargetLayout", "使用目标布局"),
                            ("FollowSourceText", "跟随源文本"),
                        ]
                        .into_iter()
                        .map(|(key, label)| {
                            segment(t, s.tr(label), draft["textStrategy"] == key, move |s| {
                                s.dialog_value["textStrategy"] = json!(key)
                            })
                        }),
                    ),
                );
            for (index, rule) in list(&draft["semanticOverrides"]).iter().enumerate() {
                body = body.child(item_row(
                    t,
                    str_at(rule, "action"),
                    compact(&rule["source"]),
                    icon_button(t, s.tr("删除"), "Trash", move |s| {
                        if let Some(entries) = s.dialog_value["semanticOverrides"].as_array_mut()
                            && index < entries.len()
                        {
                            entries.remove(index);
                        }
                    }),
                ));
            }
            body = body.child(
                row()
                    .gap(7.0)
                    .child(field(s, t, "input-hid-key", s.tr("HID 按键"), false).grow(1.0))
                    .child(field(s, t, "input-hid-mods", s.tr("修饰键"), false).grow(1.0)),
            );
            for actions in [
                "SelectAll",
                "Copy",
                "Paste",
                "Cut",
                "Undo",
                "Redo",
                "ApplicationSwitch",
            ]
            .chunks(4)
            {
                body = body.child(row().gap(5.0).children(actions.iter().map(|&action| {
                    button(t, s.tr(action), Button::Secondary, move |s| {
                        let Ok(key) = s.field_text("input-hid-key").parse::<u16>() else {
                            return;
                        };
                        let mods = s
                            .field_text("input-hid-mods")
                            .split(',')
                            .filter_map(|value| value.trim().parse::<u16>().ok())
                            .collect::<Vec<_>>();
                        if let Some(entries) = s.dialog_value["semanticOverrides"].as_array_mut() {
                            entries.push(
                                json!({"source":{"modifiers":mods,"key":key},"action":action}),
                            );
                        }
                    })
                })));
            }
            body = body.child(row().justify_end().child(button(
                t,
                s.tr("保存"),
                Button::Primary,
                |s| {
                    let mut value = s.dialog_value.clone();
                    value["name"] = json!(s.field_text("input-profile-name").trim());
                    if let Some(profiles) = s.input_edit()["keyboardProfiles"].as_array_mut()
                        && let Some(previous) = profiles
                            .iter_mut()
                            .find(|profile| profile["kind"] == value["kind"])
                    {
                        *previous = value;
                    }
                    s.save_input();
                    s.modal = "";
                },
            )));
            s.tr("键盘配置")
        }
    };
    modal(t, title, body, |s| s.modal = "")
}
