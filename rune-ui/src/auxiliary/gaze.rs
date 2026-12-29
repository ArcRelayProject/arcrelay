use std::time::{Duration, Instant};

use rune::{Align, Beat, Color, Cx, El, Sequence, Shadow, Shape, TextStyle, col, el, row};
use serde::Deserialize;
use serde_json::{Value, json};

use super::{State, app_icon, c, icon, label, monitor};
use crate::Host;

const PAUSE_PULSE: &[Beat] = &[
    Beat::new(0.0),
    Beat::new(0.6).opacity(0.35).scale(0.8),
    Beat::new(1.2),
];
const NEXT_SCREEN_NUDGE: &[Beat] = &[
    Beat::new(0.0),
    Beat::new(0.6).translate(5.0, 0.0),
    Beat::new(1.2),
];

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

#[derive(Debug, PartialEq, Eq)]
enum Phase {
    Waiting,
    Calibrating,
    Paused,
    Incoming,
}

impl Flow {
    fn phase_on(&self, screen: i32) -> Phase {
        match self.stage.as_str() {
            "calibrating" if self.screen_index == screen => Phase::Calibrating,
            "paused" if self.screen_index == screen => Phase::Paused,
            "transition" if self.next_screen_index == Some(screen) => Phase::Incoming,
            _ => Phase::Waiting,
        }
    }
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
    let track = c("#e7e7f0");
    let ring = el().size(112.0, 112.0).radius(56.0);
    let ring = if progress <= 0.0 {
        ring.fill(track)
    } else if progress >= 1.0 {
        ring.fill(accent)
    } else {
        ring.conic_gradient(
            [0.5, 0.5],
            0.0,
            [
                (0.0, accent),
                (progress, accent),
                (progress, track),
                (1.0, track),
            ],
        )
    };
    let mask_radius = 56.0 * std::f32::consts::SQRT_2;
    el().size(112.0, 112.0)
        .child(
            ring.cutout_circle([56.0, 56.0], mask_radius * 0.58, mask_radius * 0.60)
                .drop_shadow(0.0, 4.0, 16.0, accent.alpha(0.14)),
        )
        .child(
            el().absolute(34.0, 34.0)
                .size(44.0, 44.0)
                .radius(22.0)
                .fill(accent)
                .border(5.0, Color::WHITE)
                .shadow(5.0, 20.0, accent.alpha(0.36))
                .box_shadow(Shadow {
                    spread: 7.0,
                    color: accent.alpha(0.11),
                    ..Default::default()
                }),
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
    let heading = |title| {
        label(title, 22.0, 700.0, ink).font(TextStyle::new(22.0, 700.0).lh(29.0).tracking(-0.55))
    };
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
                .child(
                    label("眼动标定", 13.0, 400.0, c("#757887"))
                        .pl(7.0)
                        .border_sides([0.0, 0.0, 0.0, 1.0], c("#dfe0e7")),
                ),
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
                        .border_sides([1.0, 1.0, 2.0, 1.0], c("#d9dae3"))
                        .shadow(2.0, 5.0, c("#262836").alpha(0.05))
                        .child(label("Esc", 13.0, 500.0, c("#555866"))),
                )
                .child(label("退出", 13.0, 400.0, muted)),
        );
    let mut root = el()
        .key("gaze-calibration")
        .w_full()
        .h_full()
        .fill(background)
        .radial_gradient(
            [0.5, 0.45],
            (w * 0.5).hypot(h * 0.55).max(1.0) * 0.42,
            [(0.0, accent.alpha(0.025)), (1.0, Color::TRANSPARENT)],
        )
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
    let phase = f.phase_on(s.gaze.screen);
    if matches!(phase, Phase::Calibrating | Phase::Paused) {
        let paused = phase == Phase::Paused;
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
                    .key("gaze-progress-track")
                    .w_full()
                    .h(4.0)
                    .role("progressbar")
                    .label(format!("标定进度 {}/{}", f.current, f.total))
                    .fill(c("#ececf3"))
                    .child(
                        el().key("gaze-progress-fill")
                            .w(w * progress)
                            .h(4.0)
                            .corners([0.0, 4.0, 4.0, 0.0])
                            .fill(accent)
                            .frame_motion(rune::Curve::tween(0.3, rune::Easing::EASE)),
                    ),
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
                    .opacity_motion(rune::Curve::tween(0.2, rune::Easing::EASE))
                    .frame_motion(rune::Curve::tween(
                        0.34,
                        rune::Easing::cubic(0.2, 0.8, 0.2, 1.0),
                    )),
            );
        if paused {
            let card = col()
                .key("gaze-pause-card")
                .w((w - 48.0).clamp(0.0, 440.0))
                .px(35.0)
                .py(33.0)
                .items_center()
                .fill(Color::WHITE.alpha(0.94))
                .backdrop_blur(12.0)
                .border(1.0, c("#d6d7e3").alpha(0.9))
                .radius(22.0)
                .shadow(22.0, 70.0, c("#252738").alpha(0.12))
                .role("status")
                .child(heading("暂时看不到你的面部").align(Align::Center))
                .child(
                    label(
                        "保持自然坐姿，让面部回到摄像头范围。识别恢复后会自动继续，进度不会丢失。",
                        13.0,
                        400.0,
                        c("#747785"),
                    )
                    .font(TextStyle::new(13.0, 400.0).lh(21.45))
                    .w_full()
                    .wrap()
                    .align(Align::Center)
                    .mt(9.0)
                    .mb(20.0),
                )
                .child(
                    row()
                        .center_y()
                        .gap(8.0)
                        .child(
                            el().key("gaze-pause-pulse")
                                .size(8.0, 8.0)
                                .radius(4.0)
                                .fill(c("#e3a43a"))
                                .sequence(Sequence::new(PAUSE_PULSE).repeating()),
                        )
                        .child(
                            label("正在等待恢复…", 12.0, 400.0, c("#626675"))
                                .font(TextStyle::new(12.0, 400.0).lh(18.0)),
                        ),
                );
            root.child(centered(card))
        } else {
            root.child(
                label(
                    "把头转向圆点，保持自然，不需要点击",
                    13.0,
                    400.0,
                    c("#8b8e9b"),
                )
                .align(Align::Center)
                .pin(Some(0.0), None, Some(0.0), Some(64.0)),
            )
            .child(
                label(
                    format!("{} / {}", f.current.saturating_add(1), f.total),
                    12.0,
                    400.0,
                    c("#8b8e9b"),
                )
                .pin(None, None, Some(32.0), Some(31.0)),
            )
        }
    } else if phase == Phase::Incoming {
        let incoming = f.next_screen_name.as_deref().unwrap_or_default();
        let caption = |name: &str| {
            label(name, 12.0, 650.0, c("#707381"))
                .font(TextStyle::new(12.0, 650.0).lh(15.0))
                .align(Align::Center)
        };
        let done = col()
            .grow(1.0)
            .min_w(0.0)
            .gap(3.0)
            .opacity(0.58)
            .child(
                el().w_full().h(130.0).child(monitor()).child(
                    row()
                        .pin(Some(0.0), Some(47.0), Some(0.0), None)
                        .center()
                        .child(check_mark(30.0, c("#43b66c")).shadow(
                            3.0,
                            16.0,
                            c("#43b66c").alpha(0.25),
                        )),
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
                    .box_shadow(Shadow {
                        spread: 2.0,
                        color: accent.alpha(0.16),
                        ..Default::default()
                    })
                    .shadow(12.0, 30.0, accent.alpha(0.08))
                    .child(monitor()),
            )
            .child(caption(incoming));
        root.child(centered(
            col()
                .key("gaze-transition-card")
                .w((w - 48.0).clamp(0.0, 660.0))
                .px(34.0)
                .py(32.0)
                .items_center()
                .child(
                    row()
                        .w_full()
                        .center_y()
                        .gap(24.0)
                        .child(done)
                        .child(
                            icon("ArrowRight", 34.0, accent)
                                .key("gaze-transition-arrow")
                                .drop_shadow(0.0, 4.0, 16.0, accent.alpha(0.2))
                                .sequence(Sequence::new(NEXT_SCREEN_NUDGE).repeating()),
                        )
                        .child(next),
                )
                .child(heading("接下来，请看这块屏幕").mt(22.0))
                .child(
                    label(incoming, 15.0, 700.0, accent)
                        .font(TextStyle::new(15.0, 700.0).lh(24.75))
                        .mt(7.0),
                )
                .child(
                    label("保持坐姿不变，圆点即将出现", 12.0, 400.0, c("#9295a2"))
                        .font(TextStyle::new(12.0, 400.0).lh(20.0))
                        .mt(4.0),
                ),
        ))
    } else {
        root.child(centered(
            col()
                .key("gaze-waiting")
                .items_center()
                .gap(14.0)
                .child(el().size(9.0, 9.0).radius(4.5).fill(c("#d9dae3")))
                .child(
                    label("请继续看正在标定的屏幕", 12.0, 400.0, c("#a1a3af"))
                        .font(TextStyle::new(12.0, 400.0).lh(17.0)),
                ),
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

#[cfg(test)]
mod tests {
    use super::*;
    use crate::protocol::Request;

    #[test]
    fn routing_uses_active_and_incoming_display_indices() {
        let mut flow = Flow {
            screen_index: 1,
            stage: "calibrating".to_owned(),
            ..Default::default()
        };
        assert_eq!(flow.phase_on(0), Phase::Waiting);
        assert_eq!(flow.phase_on(1), Phase::Calibrating);
        flow.stage = "paused".to_owned();
        assert_eq!(flow.phase_on(0), Phase::Waiting);
        assert_eq!(flow.phase_on(1), Phase::Paused);
        flow.stage = "transition".to_owned();
        flow.next_screen_index = Some(0);
        assert_eq!(flow.phase_on(0), Phase::Incoming);
        assert_eq!(flow.phase_on(1), Phase::Waiting);
    }

    #[test]
    fn watchdog_hides_only_after_a_calibration_session_stops_updating() {
        let (mut state, requests) = super::super::tests::window("gaze-calibration-1");
        state.shown(Value::Null);
        state.event("tick", Value::Null);
        assert!(requests.try_recv().is_err());
        state.event("gaze-calibration-flow", json!({
            "stage":"paused", "sessionId":"gaze-test", "sourceDeviceId":"source-test", "screenIndex":1,
        }));
        state.event("tick", Value::Null);
        assert!(requests.try_recv().is_err());
        state.gaze.last_flow = Some(Instant::now() - Duration::from_secs(4));
        state.event("tick", Value::Null);
        assert!(
            matches!(requests.try_recv(), Ok(Request::Hide { window }) if window == "gaze-calibration-1")
        );
        state.event("tick", Value::Null);
        assert!(requests.try_recv().is_err());
    }
}
