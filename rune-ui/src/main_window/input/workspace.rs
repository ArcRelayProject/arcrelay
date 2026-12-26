//! Layout coordinates and portal segments are in desk micrometres. Project them
//! only at the view boundary so dragging does not accumulate rounding errors.
use super::*;

fn rect(d: &Value) -> [i64; 4] {
    ["x", "y", "width", "height"].map(|k| d["deskRectUm"][k].as_i64().unwrap_or_default())
}

fn snapped_translation(
    displays: &serde_json::Map<String, Value>,
    id: &str,
    dx: f32,
    dy: f32,
    scale: f32,
) -> Option<[i64; 2]> {
    let moving = displays.get(id)?;
    if scale <= 0. || !scale.is_finite() {
        return None;
    }
    let [x, y, ..] = rect(moving);
    let snap = |initial: i64, delta: f32| {
        ((initial as f64 + f64::from(delta / scale)) / 5000.).round() as i64 * 5000 - initial
    };
    let (dx, dy) = (snap(x, dx), snap(y, dy));
    let threshold = (14. / scale).clamp(5000., 25000.) as i64;
    let mut result = [dx, dy];
    let mut best = threshold + 1;
    for other in displays
        .values()
        .filter(|d| d["deviceId"] != moving["deviceId"])
    {
        let [ox, oy, ow, oh] = rect(other);
        for member in displays
            .values()
            .filter(|d| d["deviceId"] == moving["deviceId"])
        {
            let [mx, my, mw, mh] = rect(member);
            let (mx, my) = (mx + dx, my + dy);
            if (my + mh).min(oy + oh) - my.max(oy) >= 5000 {
                for offset in [ox + ow - mx, ox - mw - mx] {
                    if offset.abs() < best {
                        best = offset.abs();
                        result = [dx + offset, dy];
                    }
                }
            }
            if (mx + mw).min(ox + ow) - mx.max(ox) >= 5000 {
                for offset in [oy + oh - my, oy - mh - my] {
                    if offset.abs() < best {
                        best = offset.abs();
                        result = [dx, dy + offset];
                    }
                }
            }
        }
    }
    Some(result)
}

fn translate(config: &mut Value, id: &str, [dx, dy]: [i64; 2]) {
    let Some(displays) = config["layout"]["displays"].as_object_mut() else {
        return;
    };
    let Some(device) = displays.get(id).map(|d| d["deviceId"].clone()) else {
        return;
    };
    for d in displays.values_mut().filter(|d| d["deviceId"] == device) {
        let [x, y, ..] = rect(d);
        d["deskRectUm"]["x"] = json!(x + dx);
        d["deskRectUm"]["y"] = json!(y + dy);
    }
}

fn resize(d: &mut Value, width: f64) {
    let [_, _, w, h] = rect(d);
    if w <= 0 || h <= 0 || !width.is_finite() {
        return;
    }
    let min = 80_000.0 / w.min(h) as f64;
    let max = 3_000_000.0 / w.max(h) as f64;
    if min > max {
        return;
    }
    let factor = (width / w as f64).clamp(min, max);
    for (key, size) in [("width", w), ("height", h)] {
        let size = (size as f64 * factor / 1000.).round() as i64 * 1000;
        d["deskRectUm"][key] = json!(size);
        d["physicalSizeUm"][key] = json!(size);
    }
    d["geometryConfidence"] = json!("UserCalibrated");
}

fn membership(config: &mut Value, id: &str, add: bool) {
    if !config["layout"]["displays"].is_object() {
        return;
    }
    let display = if add {
        config["rememberedDisplays"].get(id)
    } else {
        config["layout"]["displays"].get(id)
    }
    .cloned();
    let Some(display) = display else { return };
    if let Some(ids) = config["excludedDisplays"].as_array_mut() {
        ids.retain(|v| v != id);
        if !add {
            ids.push(json!(id));
        }
    }
    if add {
        config["layout"]["displays"][id] = display;
    } else {
        config["rememberedDisplays"][id] = display;
        config["layout"]["displays"]
            .as_object_mut()
            .unwrap()
            .remove(id);
        if let Some(portals) = config["layout"]["portals"].as_array_mut() {
            portals.retain(|p| p["sourceDisplay"] != id && p["targetDisplay"] != id);
        }
    }
}

pub(super) fn merged_draft(latest: &Value, draft: &Value, layout: bool) -> Value {
    if !latest.is_object() {
        return draft.clone();
    }
    let mut result = latest.clone();
    let fields: &[&str] = if layout {
        &["layout", "excludedDisplays"]
    } else {
        &[
            "keyboardProfiles",
            "activeKeyboardProfile",
            "rightOptionRawMode",
            "horizontalScrollBehavior",
            "consumerShortcuts",
        ]
    };
    for &key in fields {
        if let Some(value) = draft.get(key) {
            result[key] = value.clone();
        }
    }
    if layout && let Some(remembered) = draft["rememberedDisplays"].as_object() {
        for (key, value) in remembered {
            result["rememberedDisplays"][key] = value.clone();
        }
    }
    result
}

fn edge_request(config: &Value, portal: &Value, reverse: bool) -> Option<Value> {
    let (id, edge, segment) = if reverse {
        ("targetDisplay", "targetEdge", "targetSegment")
    } else {
        ("sourceDisplay", "sourceEdge", "sourceSegment")
    };
    let display = str_at(portal, id);
    let [x, y, w, h] = rect(config["layout"]["displays"].get(display)?);
    let side = str_at(portal, edge);
    let center =
        (portal[segment]["startUm"].as_i64()? + portal[segment]["endUm"].as_i64()? + 1) / 2;
    let direction = if matches!(side, "Left" | "Top") {
        -1
    } else {
        1
    };
    let (px, py, dx, dy) = if matches!(side, "Left" | "Right") {
        (x + (w + 1) / 2, y + center, w * direction, 0)
    } else {
        (x + center, y + (h + 1) / 2, 0, h * direction)
    };
    Some(json!({"displayId":display,"pointXUm":px,"pointYUm":py,"deltaXUm":dx,"deltaYUm":dy}))
}

impl State {
    pub(super) fn change_member(&mut self, id: &str, add: bool) {
        membership(self.input_edit(), id, add);
        self.data.remove("input-selection");
        self.data.remove("input-zoom");
        self.data.remove("input-pan");
        self.preview_workspace("preview_input_workspace");
        self.modal = "";
    }
    pub(super) fn probe_edge(&self, portal: &Value, reverse: bool) {
        if let Some(request) = edge_request(self.input_config(), portal, reverse) {
            self.call(
                "edge-test",
                "test_input_edge",
                json!({"request":request,"configuration":self.input_config()}),
            );
        }
    }
    fn select_monitor(&mut self, id: &str) {
        if self.datum("input-edge-mode") == true {
            if let Some(portal) = list(&self.input_config()["layout"]["portals"])
                .iter()
                .find(|p| {
                    p["status"] == "Active"
                        && (p["sourceDisplay"] == id
                            || (p["targetDisplay"] == id && p["direction"] == "Bidirectional"))
                })
            {
                self.probe_edge(portal, portal["targetDisplay"] == id);
            } else {
                self.feedback(self.tr("这块屏幕没有可测试的已启用边缘"), true);
            }
        } else {
            self.store("input-selection", json!(id));
        }
    }
    fn monitor_drag(&mut self, id: &str, drag: &rune::Drag, scale: f32) {
        if drag.cancelled() {
            self.data.remove("input-drag");
            return;
        }
        if drag.dx.abs().max(drag.dy.abs()) < 3.0 && self.datum("input-drag").is_null() {
            if drag.phase == rune::Phase::Up {
                self.select_monitor(id);
            }
            return;
        }
        if self.datum("input-edge-mode") == true {
            return;
        }
        let Some(displays) = self.input_config()["layout"]["displays"].as_object() else {
            return;
        };
        let Some([x, y]) = snapped_translation(displays, id, drag.dx, drag.dy, scale) else {
            return;
        };
        if drag.phase == rune::Phase::Up {
            self.data.remove("input-drag");
            self.store("input-selection", json!(id));
            if x != 0 || y != 0 {
                translate(self.input_edit(), id, [x, y]);
                self.preview_workspace("preview_input_workspace");
            }
        } else {
            let Some(moving) = displays.get(id) else {
                return;
            };
            self.store(
                "input-drag",
                json!({"device":moving["deviceId"],"dx":x,"dy":y}),
            );
        }
    }
}

pub(super) fn add_dialog(s: &State, t: Theme) -> El {
    let config = s.input_config();
    let mut rows = col().gap(8.0);
    let mut any = false;
    if config["layout"].is_object() {
        for (key, entry) in config["rememberedDisplays"]
            .as_object()
            .into_iter()
            .flatten()
        {
            if config["layout"]["displays"].get(key).is_some() {
                continue;
            }
            let id = key.clone();
            any = true;
            rows = rows.child(item_row(
                t,
                str_at(entry, "name"),
                str_at(entry, "deviceId"),
                button(t, s.tr("添加屏幕"), Button::Primary, move |s| {
                    s.change_member(&id, true)
                }),
            ));
        }
    }
    if !any {
        rows = rows
            .child(empty(
                t,
                "Monitor",
                s.tr("没有可添加的屏幕"),
                s.tr("连接设备或授予系统权限后，显示器会自动加入工作区。"),
            ))
            .child(button(t, s.tr("管理设备"), Button::Secondary, |s| {
                s.modal = "input-peer"
            }));
    }
    rows
}

fn zoom(s: &State) -> f32 {
    s.datum("input-zoom").as_f64().unwrap_or(1.) as f32
}
fn controls(s: &State, t: Theme) -> El {
    let test = s.datum("input-edge-mode") == true;
    let change = |amount: f32| {
        move |s: &mut State| {
            s.store(
                "input-zoom",
                json!(((zoom(s) + amount) * 10.).round().clamp(2., 30.) / 10.),
            );
        }
    };
    row()
        .w_full()
        .px(16.0)
        .center_y()
        .gap(8.0)
        .child(icon("Hand", 16., t.muted, false))
        .child(
            copy(
                t,
                s.tr(if test {
                    "点击屏幕或边缘进行测试"
                } else {
                    "拖动设备，调整屏幕位置"
                }),
            )
            .grow(1.)
            .min_w(0.),
        )
        .child(
            row()
                .h(39.)
                .center_y()
                .fill(t.raised)
                .border(1., t.border)
                .radius(10.)
                .child(icon_button(t, s.tr("缩小"), "Minus", change(-0.1)).disabled(zoom(s) <= 0.2))
                .child(strong(t, format!("{:.0}%", zoom(s) * 100.)))
                .child(icon_button(t, s.tr("放大"), "Plus", change(0.1)).disabled(zoom(s) >= 3.))
                .child(el().size(1., 22.).fill(t.border))
                .child(button_icon(
                    t,
                    s.tr("显示全部"),
                    Button::Quiet,
                    "CornersOut",
                    |s| {
                        s.data.remove("input-pan");
                        s.data.remove("input-zoom");
                    },
                )),
        )
}

pub(super) fn canvas(s: &State, t: Theme) -> El {
    let config = s.input_config();
    let snapshot = s.datum("input");
    let displays: Vec<_> = config["layout"]["displays"]
        .as_object()
        .into_iter()
        .flat_map(|v| v.values())
        .collect();
    let width = (t.width - t.sidebar_width - 68.).max(120.);
    let height = (t.height - 251.).max(230.);
    let mut container = col()
        .w_full()
        .h(height)
        .min_w(0.)
        .border(1., t.border)
        .radius(14.)
        .clip_rounded(14.)
        .fill(t.raised);
    if displays.is_empty() {
        return container.items_center().justify_center().child(empty(
            t,
            "Monitor",
            s.tr("尚未检测到显示器"),
            s.tr("连接设备或授予系统权限后，显示器会自动加入工作区。"),
        ));
    }
    let mut bounds = [i64::MAX, i64::MAX, i64::MIN, i64::MIN];
    for d in &displays {
        let [x, y, w, h] = rect(d);
        bounds = [
            bounds[0].min(x),
            bounds[1].min(y),
            bounds[2].max(x + w),
            bounds[3].max(y + h),
        ];
    }
    let padding = 72_f32.min(width * 0.12).min(height * 0.15);
    let (w, h) = (
        (bounds[2] - bounds[0]).max(1) as f32,
        (bounds[3] - bounds[1]).max(1) as f32,
    );
    let scale = ((width - 2. * padding) / w).min((height - 2. * padding) / h) * zoom(s);
    let pan = s.datum("input-pan");
    let (px, py) = (
        pan[0].as_f64().unwrap_or(0.) as f32,
        pan[1].as_f64().unwrap_or(0.) as f32,
    );
    let offset = (
        (width - w * scale) / 2. + px,
        (height - h * scale) / 2. + py,
    );
    let motion = s.datum("input-drag");
    let mut toolbar = el();
    container = container.child(el().absolute(0., 0.).w_full().h_full().on_drag(
        move |s: &mut State, drag: &mut rune::Drag, _: &mut Tx| {
            if drag.phase == rune::Phase::Down {
                s.store("pan-origin", json!([px, py]));
            }
            let anchor = s.datum("pan-origin");
            let (dx, dy) = if drag.cancelled() {
                (0., 0.)
            } else {
                (drag.dx, drag.dy)
            };
            let pan = json!([
                anchor[0].as_f64().unwrap_or_default() + f64::from(dx),
                anchor[1].as_f64().unwrap_or_default() + f64::from(dy)
            ]);
            s.store("input-pan", pan);
            if drag.phase == rune::Phase::Up {
                s.data.remove("input-selection");
            }
        },
    ));
    for (index, d) in displays.iter().enumerate() {
        let id = str_at(d, "displayId").to_owned();
        let selected = s.datum("input-selection") == id.as_str();
        let device = str_at(d, "deviceId");
        let name = if snapshot["serviceInstanceId"] == device {
            s.tr("这台设备")
        } else {
            list(&snapshot["nearbyPeers"])
                .iter()
                .find(|d| d["serviceInstanceId"] == device)
                .map(|d| str_at(d, "displayName"))
                .filter(|name| !name.is_empty())
                .unwrap_or_else(|| str_at(d, "name"))
                .to_owned()
        };
        let [mut x, mut y, dw, dh] = rect(d);
        if motion["device"] == device {
            x += motion["dx"].as_i64().unwrap_or_default();
            y += motion["dy"].as_i64().unwrap_or_default();
        }
        let (x, y) = (
            offset.0 + (x - bounds[0]) as f32 * scale,
            offset.1 + (y - bounds[1]) as f32 * scale,
        );
        let (dw, dh) = ((dw as f32 * scale).max(20.), (dh as f32 * scale).max(16.));
        let status = snapshot["displayAvailability"][&id]
            .as_str()
            .unwrap_or("Ready");
        let label = match status {
            "Ready" => name,
            "SharingDisabled" => s.tr("跨屏输入已关闭"),
            "PermissionRequired" => s.tr("输入权限不可用"),
            "DisplayDisconnected" => s.tr("屏幕未连接"),
            "Connecting" => s.tr("正在准备输入"),
            _ => s.tr("离线"),
        };
        let border = if status == "Ready" {
            t.accent
        } else {
            t.strong_border
        };
        let spec = (*d).clone();
        let key = id.clone();
        container = container.child(
            col()
                .key(format!("display-{id}"))
                .absolute(x, y)
                .size(dw, dh)
                .gap(4.)
                .items_center()
                .justify_center()
                .radius(8.)
                .border(if selected { 3. } else { 1.5 }, border)
                .fill(if selected {
                    t.selected_row
                } else if status == "Ready" {
                    t.accent_soft
                } else {
                    t.sunken
                })
                .role("button")
                .label(format!("{} · {}", index + 1, label))
                .on_double_press(move |s: &mut State| s.edit_display(spec.clone()))
                .on_drag(move |s: &mut State, drag: &mut rune::Drag, _: &mut Tx| {
                    s.monitor_drag(&key, drag, scale)
                })
                .child(heading(
                    t,
                    (index + 1).to_string(),
                    (dh * 0.3).clamp(14., 42.),
                ))
                .child(if dh >= 65. {
                    copy(t, label).max_lines(1)
                } else {
                    el()
                }),
        );
        if selected {
            let shrink = id.clone();
            let grow = id.clone();
            let remove = id.clone();
            let spec = (*d).clone();
            let scale_by = |key: String, factor: f64| {
                move |s: &mut State| {
                    if let Some(display) = s.input_edit()["layout"]["displays"].get_mut(&key) {
                        let w = rect(display)[2] as f64;
                        resize(display, w * factor);
                        s.preview_workspace("preview_input_workspace");
                    }
                }
            };
            toolbar = row()
                .absolute(
                    (x + dw * 0.5 - 146.).clamp(8., (width - 300.).max(8.)),
                    (y - 50.).clamp(8., height - 58.),
                )
                .center_y()
                .gap(4.)
                .px(8.)
                .h(42.)
                .fill(t.raised)
                .radius(9.)
                .border(1., t.border)
                .box_shadow(panel_shadow(t))
                .child(strong(t, format!("{} {}", s.tr("屏幕"), index + 1)))
                .child(icon_button(t, s.tr("缩小"), "Minus", scale_by(shrink, 0.9)))
                .child(icon_button(t, s.tr("放大"), "Plus", scale_by(grow, 1.1)))
                .child(icon_button(t, s.tr("编辑"), "PencilSimple", move |s| {
                    s.edit_display(spec.clone())
                }))
                .child(icon_button(t, s.tr("移除"), "Trash", move |s| {
                    s.change_member(&remove, false)
                }))
                .child(icon_button(t, s.tr("关闭"), "X", |s| {
                    s.data.remove("input-selection");
                }));
        }
    }
    container
        .child(toolbar)
        .child(controls(s, t).absolute(0., height - 52.))
}

#[cfg(test)]
mod tests {
    use super::*;
    fn setup() -> Value {
        let a = json!({"displayId":"a","deviceId":"mac","deskRectUm":{"x":0,"y":0,"width":400000,"height":200000}});
        let mut b = a.clone();
        b["displayId"] = json!("b");
        b["deskRectUm"]["y"] = json!(200000);
        let mut c = a.clone();
        c["displayId"] = json!("c");
        c["deviceId"] = json!("pc");
        c["deskRectUm"]["x"] = json!(500000);
        json!({"layout":{"displays":{"a":a,"b":b,"c":c},"portals":[{"sourceDisplay":"a","targetDisplay":"c","sourceEdge":"Right","targetEdge":"Left","sourceSegment":{"startUm":20000,"endUm":60000},"targetSegment":{"startUm":20000,"endUm":60000}}]},"rememberedDisplays":{},"excludedDisplays":[],"rightOptionRawMode":false})
    }
    #[test]
    fn drag_snaps_the_entire_device_and_preserves_other_devices() {
        let mut c = setup();
        let delta = snapped_translation(
            c["layout"]["displays"].as_object().unwrap(),
            "a",
            92.,
            0.,
            0.001,
        )
        .unwrap();
        assert_eq!(delta, [100000, 0]);
        translate(&mut c, "a", delta);
        assert_eq!(rect(&c["layout"]["displays"]["b"])[0], 100000);
        assert_eq!(rect(&c["layout"]["displays"]["c"])[0], 500000);
    }
    #[test]
    fn removed_display_can_be_restored_without_restoring_stale_portals() {
        let mut c = setup();
        membership(&mut c, "a", false);
        assert_eq!(c["excludedDisplays"], json!(["a"]));
        membership(&mut c, "a", true);
        assert_eq!(c["excludedDisplays"], json!([]));
        assert_eq!(c["layout"]["portals"], json!([]));
        assert_eq!(c["layout"]["displays"]["a"]["deviceId"], "mac");
    }
    #[test]
    fn a_layout_save_keeps_concurrent_keyboard_changes_and_calibration() {
        let mut latest = setup();
        let mut draft = latest.clone();
        latest["rightOptionRawMode"] = json!(true);
        resize(&mut draft["layout"]["displays"]["b"], 200000.);
        let c = merged_draft(&latest, &draft, true);
        assert_eq!(c["rightOptionRawMode"], true);
        assert_eq!(
            c["layout"]["displays"]["b"]["physicalSizeUm"],
            json!({"width":200000,"height":100000})
        );
        assert_eq!(
            c["layout"]["displays"]["b"]["geometryConfidence"],
            "UserCalibrated"
        );
    }
    #[test]
    fn edge_probe_uses_actual_portal_segment_in_both_directions() {
        let c = setup();
        let p = &c["layout"]["portals"][0];
        let request = edge_request(&c, p, false).unwrap();
        assert_eq!(request["pointYUm"], 40000);
        assert_eq!(request["deltaXUm"], 400000);
        assert_eq!(edge_request(&c, p, true).unwrap()["deltaXUm"], -400000);
    }
}
