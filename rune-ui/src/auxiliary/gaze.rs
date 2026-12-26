use std::time::{Duration, Instant};

use rune::{Align, Color, Cx, El, LineCap, Shape, col, el, row};
use serde::Deserialize;
use serde_json::{Value, json};

use super::{State, app_icon, c, icon, label, monitor};
use crate::Host;

#[derive(Deserialize, Default)]
#[serde(rename_all = "camelCase", default)]
struct Flow {
    session_id: String,
    source_device_id: String,
    stage: String,
    screen_index: i32,
    next_screen_index: Option<i32>,
    screen_name: String,
    next_screen_name: Option<String>,
    u: f32,
    v: f32,
    dwell_progress: f32,
    current: u32,
    total: u32,
}

#[derive(Default)]
pub(super) struct Gaze {
    screen: i32,
    flow: Flow,
    last_flow: Option<Instant>,
}

impl Gaze {
    pub(super) fn shown(&mut self, label: &str, payload: Value) {
        self.screen = label
            .rsplit('-')
            .next()
            .and_then(|n| n.parse().ok())
            .unwrap_or(0);
        self.flow = Flow::default();
        self.last_flow = None;
        if payload.get("stage").is_some() {
            self.event("gaze-calibration-flow", payload);
        }
    }

    pub(super) fn event(&mut self, name: &str, payload: Value) {
        if name == "gaze-calibration-flow"
            && let Ok(flow) = serde_json::from_value(payload)
        {
            self.flow = flow;
            self.last_flow = Some(Instant::now());
        }
    }

    pub(super) fn tick(&mut self, host: &Host) {
        if self
            .last_flow
            .is_some_and(|last| last.elapsed() > Duration::from_secs(3))
            && !self.flow.session_id.is_empty()
        {
            self.last_flow = None;
            host.hide();
        }
    }

    pub(super) fn cancel(&self, host: &Host) {
        if !self.flow.session_id.is_empty() && !self.flow.source_device_id.is_empty() {
            host.call(
                "gaze-cancel",
                "request_gaze_calibration_cancel",
                json!({
                    "sessionId":self.flow.session_id,
                    "sourceDeviceId":self.flow.source_device_id,
                }),
            );
        }
    }
}

fn target_ring(progress: f32, accent: Color) -> El {
    let points_for = |fraction: f32| {
        let segments = (fraction * 96.0).ceil().max(1.0) as usize;
        (0..=segments)
            .map(|idx| {
                let angle = std::f32::consts::TAU * fraction * idx as f32 / segments as f32;
                [56.0 + 51.0 * angle.sin(), 56.0 - 51.0 * angle.cos()]
            })
            .collect::<Vec<_>>()
    };
    let mut ring =
        Shape::new().stroke_with(points_for(1.0), true, 8.0, LineCap::Butt, c("#e7e7f0"));
    if progress > 0.0 {
        ring = ring.stroke_with(
            points_for(progress.min(1.0)),
            false,
            8.0,
            LineCap::Butt,
            accent,
        );
    }
    el().size(112.0, 112.0).shape(ring).child(
        el().absolute(28.0, 28.0)
            .size(56.0, 56.0)
            .radius(28.0)
            .fill(accent.alpha(0.11))
            .child(
                el().absolute(6.0, 6.0)
                    .size(44.0, 44.0)
                    .radius(22.0)
                    .fill(accent)
                    .border(5.0, Color::WHITE),
            ),
    )
}

pub(super) fn view(s: &State, cx: &mut Cx<State>) -> El {
    let f = &s.gaze.flow;
    let w = cx.window_width();
    let h = cx.window_height();
    let accent = c("#5b5ff0");
    let background = c("#fbfbfd");
    let ink = c("#20222a");
    let muted = c("#868998");
    let header = row()
        .pin(Some(32.0), Some(26.0), Some(32.0), None)
        .center_y()
        .justify_between()
        .child(
            row()
                .center_y()
                .gap(8.0)
                .child(app_icon(20.0))
                .child(label("ArcRelay", 15.0, 700.0, ink))
                .child(el().size(1.0, 15.0).fill(c("#dfe0e7")))
                .child(label("眼动标定", 13.0, 400.0, muted)),
        )
        .child(
            row()
                .center_y()
                .gap(5.0)
                .child(label("按", 13.0, 400.0, muted))
                .child(
                    row()
                        .px(7.0)
                        .h(23.0)
                        .center()
                        .radius(5.0)
                        .fill(Color::WHITE)
                        .border(1.0, c("#d9dae3"))
                        .child(label("Esc", 13.0, 500.0, c("#555866"))),
                )
                .child(label("退出", 13.0, 400.0, muted)),
        );
    let mut root = el()
        .key("gaze-calibration")
        .w_full()
        .h_full()
        .fill(background)
        .clip_soft(0.0)
        .child(header)
        .child(
            label(
                "画面仅在本机内存中处理，不会保存或上传",
                11.0,
                400.0,
                c("#a0a2ad"),
            )
            .pin(Some(32.0), None, None, Some(28.0)),
        );
    if f.screen_index == s.gaze.screen && matches!(f.stage.as_str(), "calibrating" | "paused") {
        let paused = f.stage == "paused";
        let progress = if f.total == 0 {
            0.0
        } else {
            (f.current as f32 / f.total as f32).min(1.0)
        };
        let x = (f.u.clamp(0.0, 1.0) * w) - 56.0;
        let y = (f.v.clamp(0.0, 1.0) * h) - 56.0;
        root = root
            .child(
                el().absolute(0.0, 0.0)
                    .w_full()
                    .h(4.0)
                    .fill(c("#ececf3"))
                    .child(el().w(w * progress).h(4.0).radius(4.0).fill(accent)),
            )
            .child(
                row()
                    .pin(Some(0.0), Some(82.0), Some(0.0), None)
                    .center()
                    .gap(8.0)
                    .child(
                        el().size(17.0, 17.0)
                            .radius(8.5)
                            .fill(accent.alpha(0.1))
                            .center()
                            .child(el().size(7.0, 7.0).radius(3.5).fill(accent)),
                    )
                    .child(label(&f.screen_name, 13.0, 650.0, c("#555866"))),
            )
            .child(
                target_ring(f.dwell_progress, accent)
                    .key("gaze-target")
                    .absolute(x, y)
                    .label("请注视这里")
                    .opacity(if paused { 0.16 } else { 1.0 })
                    .frame_motion(rune::Curve::tween(0.34, rune::Easing::EASE_OUT)),
            );
        if paused {
            let card = col()
                .w((w - 48.0).clamp(180.0, 440.0))
                .padding(32.0)
                .gap(11.0)
                .items_center()
                .fill(Color::WHITE)
                .border(1.0, c("#d7d8e3"))
                .radius(22.0)
                .child(label("暂时看不到你的面部", 22.0, 700.0, ink).align(Align::Center))
                .child(
                    label(
                        "保持自然坐姿，让面部回到摄像头范围。识别恢复后会自动继续，进度不会丢失。",
                        13.0,
                        400.0,
                        c("#747785"),
                    )
                    .w_full()
                    .wrap()
                    .align(Align::Center),
                )
                .child(
                    row()
                        .center_y()
                        .gap(8.0)
                        .child(el().size(8.0, 8.0).radius(4.0).fill(c("#e3a43a")))
                        .child(label("正在等待恢复…", 12.0, 400.0, muted)),
                );
            root.child(centered(card))
        } else {
            root.child(
                label("把头转向圆点，保持自然，不需要点击", 13.0, 400.0, muted)
                    .align(Align::Center)
                    .pin(Some(0.0), None, Some(0.0), Some(64.0)),
            )
            .child(
                label(
                    format!("{} / {}", f.current.saturating_add(1), f.total),
                    12.0,
                    400.0,
                    muted,
                )
                .pin(None, None, Some(32.0), Some(31.0)),
            )
        }
    } else if f.stage == "transition" && f.next_screen_index == Some(s.gaze.screen) {
        let incoming = f.next_screen_name.as_deref().unwrap_or_default();
        let caption = |name: &str| label(name, 12.0, 650.0, c("#707381")).align(Align::Center);
        let done = col()
            .grow(1.0)
            .min_w(0.0)
            .gap(3.0)
            .opacity(0.58)
            .child(
                el().w_full().h(130.0).child(monitor()).child(
                    row()
                        .pin(Some(0.0), Some(46.0), Some(0.0), None)
                        .center()
                        .child(check_mark(30.0, c("#43b66c"))),
                ),
            )
            .child(caption(&f.screen_name));
        let next = col()
            .grow(1.0)
            .min_w(0.0)
            .gap(3.0)
            .child(
                el().w_full()
                    .h(130.0)
                    .radius(18.0)
                    .fill(accent.alpha(0.04))
                    .border(2.0, accent.alpha(0.16))
                    .child(monitor()),
            )
            .child(caption(incoming));
        root.child(centered(
            col()
                .w((w - 48.0).clamp(220.0, 660.0))
                .padding(24.0)
                .items_center()
                .gap(8.0)
                .child(
                    row()
                        .w_full()
                        .center_y()
                        .gap(24.0)
                        .child(done)
                        .child(icon("ArrowRight", 34.0, accent))
                        .child(next),
                )
                .child(el().h(10.0))
                .child(label("接下来，请看这块屏幕", 22.0, 700.0, ink))
                .child(label(incoming, 15.0, 700.0, accent))
                .child(label(
                    "保持坐姿不变，圆点即将出现",
                    12.0,
                    400.0,
                    c("#9295a2"),
                )),
        ))
    } else {
        root.child(centered(
            col()
                .items_center()
                .gap(14.0)
                .child(el().size(9.0, 9.0).radius(4.5).fill(c("#d9dae3")))
                .child(label("请继续看正在标定的屏幕", 12.0, 400.0, c("#a1a3af"))),
        ))
    }
}

fn centered(child: El) -> El {
    col()
        .pin(Some(0.0), Some(0.0), Some(0.0), Some(0.0))
        .center()
        .child(child)
}

pub(super) fn check_mark(size: f32, fill: Color) -> El {
    el().size(size, size).radius(size / 2.0).fill(fill).shape(
        Shape::new().view_box(24.0, 24.0).stroke(
            vec![[6.0, 12.0], [10.0, 16.0], [18.0, 8.0]],
            2.1,
            Color::WHITE,
        ),
    )
}
