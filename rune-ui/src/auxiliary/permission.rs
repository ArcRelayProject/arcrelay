use std::time::{Duration, Instant};

use rune::{Align, Color, El, ScrollSpec, Shadow, TextStyle, col, el, row};
use serde_json::Value;

use super::{ButtonStyle, Palette, State, button, c, gaze::check_mark, guide_icon, icon, label};
use crate::Host;
use crate::motion::{MotionExt, sparkle};

const INTRO: &str = "允许 ArcRelay 将剪贴板内容插入当前应用，并让已授权设备控制键盘和指针。";
const DRAG_TITLE: &str = "将 ArcRelay 拖入辅助功能列表";
const WAITING: &str = "正在等待授权状态更新…";

#[derive(Default)]
pub(super) struct Permission {
    bundle_path: String,
    settings_opened: bool,
    checking: bool,
    opening: bool,
    dragging: bool,
    dropped: bool,
    refreshing: bool,
    granted_at: Option<Instant>,
    last_check: Option<Instant>,
    closing: bool,
    error: String,
}

impl Permission {
    #[cfg(all(test, feature = "headless"))]
    pub(super) fn open_settings_for_capture(&mut self, host: &Host) {
        self.open_settings(host);
        self.reply("permission-open", Ok(Value::Null), host);
    }

    #[cfg(test)]
    pub(super) fn test_elapse_success(&mut self) {
        self.granted_at = self.granted_at.map(|now| now - Duration::from_millis(1600));
    }

    pub(super) fn shown(&mut self, host: &Host) {
        *self = Self::default();
        self.checking = true;
        host.call("permission-ready", "permission_guide_ready", Value::Null);
        host.call(
            "permission-bundle",
            "get_application_bundle_path",
            Value::Null,
        );
        self.tick(host);
    }

    pub(super) fn close(&mut self, host: &Host) {
        if !self.closing {
            self.closing = true;
            host.call(
                "permission-close",
                "close_input_permission_guide",
                Value::Null,
            );
        }
    }

    fn open_settings(&mut self, host: &Host) {
        if self.opening {
            return;
        }
        self.error.clear();
        self.settings_opened = true;
        self.opening = true;
        host.call(
            "permission-open",
            "open_accessibility_system_settings",
            Value::Null,
        );
    }

    pub(super) fn tick(&mut self, host: &Host) {
        if let Some(at) = self.granted_at {
            if at.elapsed() >= Duration::from_millis(1500) {
                self.close(host);
            }
            return;
        }
        if !self.closing
            && !self.refreshing
            && self
                .last_check
                .is_none_or(|at| at.elapsed() >= Duration::from_millis(800))
        {
            self.refreshing = true;
            self.last_check = Some(Instant::now());
            host.call(
                "permission-refresh",
                "refresh_input_permission",
                Value::Null,
            );
        }
    }

    pub(super) fn reply(&mut self, tag: &str, result: Result<Value, String>, host: &Host) {
        match tag {
            "permission-bundle" => match result {
                Ok(path) => self.bundle_path = path.as_str().unwrap_or_default().into(),
                Err(error) => self.error = error,
            },
            "permission-close" => host.hide(),
            "permission-open" => {
                self.opening = false;
                if let Err(error) = result {
                    self.error = error;
                }
            }
            "permission-refresh" => {
                self.refreshing = false;
                self.checking = false;
                match result {
                    Ok(value) if value == "Granted" => self.granted_at = Some(Instant::now()),
                    Err(error) => self.error = error,
                    _ => {}
                }
            }
            _ => {}
        }
    }
}

pub(super) fn view(s: &State, dark: bool) -> El {
    let state = &s.permission;
    let product = s.host.product;
    let tr = |source: &str| {
        if source == INTRO && product != crate::Product::Suite {
            let zh = s.settings.tr("设置") == "设置";
            return match (product,zh) {
                (crate::Product::Clipboard,true) => "允许 ArcRelay Clipboard 将剪贴板内容粘贴到当前应用。".into(),
                (crate::Product::Clipboard,false) => "Allow ArcRelay Clipboard to paste into the current app.".into(),
                (_,true) => "允许 ArcRelay Input 在已授权设备之间共享键盘和鼠标。".into(),
                (_,false) => "Allow ArcRelay Input to share your keyboard and mouse between authorized devices.".into(),
            };
        }
        s.settings.tr(source).replace("ArcRelay", product.name())
    };
    let p = Palette::new(dark);
    let choose = |light, dark_color| c(if dark { dark_color } else { light });
    let ink = choose("#151b26", "#f5f6fa");
    let muted = choose("#6b7688", "#a7b0bf");
    let bg = choose("#f8f9fc", "#1b1e26");
    let card = choose("#ffffff", "#2a2e38");
    let card_border = choose("#dfe3ec", "#3a404c");
    let green = choose("#28785f", "#76d2b0");
    let root = col()
        .key("permission-guide")
        .w_full()
        .h_full()
        .fill(bg)
        .radial_gradient(
            [1.0, 0.0],
            309.0,
            [
                (
                    0.0,
                    choose("#5067e8", "#5869d7").alpha(if dark { 0.16 } else { 0.11 }),
                ),
                (1.0, Color::TRANSPARENT),
            ],
        )
        .child(el().w_full().h(44.0).shrink_by(0.0).window_drag());
    if state.granted_at.is_some() {
        return root.child(
            col()
                .w_full()
                .grow(1.0)
                .center()
                .gap(18.0)
                .child(sparkle(check_mark(72.0, c("#35a47b")), 72.0, green))
                .child(label(tr("辅助功能已开启"), 20.0, 700.0, ink)),
        );
    }
    let header = row()
        .w_full()
        .gap(15.0)
        .window_drag()
        .child(guide_icon(62.0))
        .child(
            col()
                .grow(1.0)
                .min_w(0.0)
                .gap(4.0)
                .child(
                    label(product.name().to_uppercase(), 10.0, 750.0, muted)
                        .font(TextStyle::new(10.0, 750.0).tracking(1.4).lh(13.0)),
                )
                .child(
                    label(tr("开启辅助功能"), 23.0, 700.0, ink)
                        .font(TextStyle::new(23.0, 700.0).tracking(-0.8).lh(27.0)),
                )
                .child(
                    label(tr(INTRO), 12.0, 400.0, muted)
                        .font(TextStyle::new(12.0, 400.0).lh(18.0))
                        .w_full()
                        .wrap(),
                ),
        );
    let ready = row()
        .w_full()
        .h(40.0)
        .px(12.0)
        .gap(8.0)
        .center_y()
        .radius(11.0)
        .fill(choose("#edf8f4", "#203b33"))
        .border(1.0, choose("#d7ece4", "#285545"))
        .child(icon("ClipboardText", 18.0, green))
        .child(
            label(tr("剪贴板监控已可用，无需单独授权"), 11.0, 600.0, green)
                .grow(1.0)
                .wrap(),
        )
        .child(icon("Check", 15.0, green));
    let permission = row()
        .w_full()
        .padding(13.0)
        .gap(12.0)
        .radius(13.0)
        .border(1.0, choose("#edca8d", "#665231"))
        .fill(choose("#fffdf9", "#302a20"))
        .linear_gradient(
            145.0_f32.to_radians(),
            [
                (0.0, choose("#fffdf9", "#302a20")),
                (1.0, choose("#fff8eb", "#29251d")),
            ],
        )
        .child(
            el().size(40.0, 40.0)
                .center()
                .radius(10.0)
                .fill(choose("#edf1f7", "#353b47"))
                .child(icon("CursorClick", 25.0, muted)),
        )
        .child(
            col()
                .grow(1.0)
                .min_w(0.0)
                .gap(6.0)
                .child(
                    row()
                        .w_full()
                        .gap(8.0)
                        .center_y()
                        .justify_between()
                        .child(label(tr("辅助功能权限"), 15.0, 700.0, ink).wrap())
                        .child(
                            row()
                                .h(22.0)
                                .px(8.0)
                                .radius(11.0)
                                .fill(c("#fff0d4"))
                                .center()
                                .child(label(tr("尚未开启"), 10.0, 700.0, c("#9a611b"))),
                        ),
                )
                .child(
                    label(tr(INTRO), 11.0, 400.0, muted)
                        .font(TextStyle::new(11.0, 400.0).lh(16.5))
                        .w_full()
                        .wrap(),
                ),
        );
    let mut body = col()
        .w_full()
        .px(24.0)
        .pb(18.0)
        .gap(12.0)
        .child(header.pb(2.0))
        .child(ready)
        .child(permission);
    if state.settings_opened {
        let drag_color = choose("#5065c5", "#a7aaff");
        let drag_hint = tr(if state.dropped || state.dragging {
            "已拖入，接着开启开关"
        } else {
            "按住并拖动"
        });
        let drag = col()
            .grow(1.0)
            .min_w(0.0)
            .h(78.0)
            .center()
            .gap(5.0)
            .radius(12.0)
            .border(1.0, choose("#a9b5d3", "#566287"))
            .border_dash(3.0, 2.0)
            .fill(choose("#f2f5ff", "#2d3345"))
            .label(tr("按住并拖动"))
            .hover(choose("#e9edff", "#394261"))
            .child(guide_icon(40.0))
            .child(
                row()
                    .center_y()
                    .gap(4.0)
                    .child(icon("HandGrabbing", 16.0, drag_color))
                    .child(label(drag_hint, 9.0, 700.0, drag_color)),
            )
            .drag_out(|s: &State| {
                (!s.permission.bundle_path.is_empty() && s.permission.granted_at.is_none())
                    .then(|| rune::DragItem::new().file(&s.permission.bundle_path))
            })
            .on_drag_start(|s: &mut State, _| s.permission.dragging = true)
            .on_drag_end(|s: &mut State, outcome, _| {
                s.permission.dragging = false;
                s.permission.dropped = matches!(
                    outcome,
                    rune::DragOutcome::Copied
                        | rune::DragOutcome::Moved
                        | rune::DragOutcome::Linked
                );
            });
        let destination = col()
            .grow(1.0)
            .min_w(0.0)
            .h(78.0)
            .gap(5.0)
            .center()
            .radius(12.0)
            .fill(choose("#f5f6f8", "#333842"))
            .border(1.0, choose("#e0e4eb", "#424955"))
            .child(icon("LockKeyOpen", 29.0, muted))
            .child(label(tr("辅助功能"), 10.0, 650.0, muted).align(Align::Center));
        body = body.child(col().key("permission-drag-guide").fold_in().w_full().padding(12.0).gap(8.0).radius(13.0).fill(card.alpha(if dark { 0.9 } else { 0.78 })).border(1.0, card_border)
            .child(label(tr(DRAG_TITLE), 14.0, 700.0, ink))
            .child(label(tr("按住左侧应用图标，拖到旁边的系统设置窗口中，然后开启 ArcRelay 的开关。"), 11.0, 400.0, muted).font(TextStyle::new(11.0, 400.0).lh(16.0)).w_full().wrap())
            .child(row().w_full().center_y().gap(8.0).child(drag).child(label("→", 18.0, 500.0, muted)).child(destination)));
    }
    let mut steps = col()
        .w_full()
        .gap(7.0)
        .padding(13.0)
        .radius(13.0)
        .fill(choose("#edf0f6", "#303540"));
    let descriptions = [
        "打开“系统设置 → 隐私与安全性 → 辅助功能”",
        if state.settings_opened {
            DRAG_TITLE
        } else {
            "在辅助功能列表中开启 ArcRelay"
        },
        "完成后无需点击按钮，ArcRelay 会自动检测并关闭此窗口",
    ];
    for (i, text) in descriptions.iter().enumerate() {
        let current = state.settings_opened && i == 1;
        let done = state.settings_opened && i == 0;
        let mark = if done {
            "✓".into()
        } else {
            (i + 1).to_string()
        };
        let fill = if done {
            c("#38a078")
        } else if current {
            c("#5870e8")
        } else {
            card
        };
        let mark_color = if done || current {
            rune::Color::WHITE
        } else {
            muted
        };
        steps = steps.child(
            row()
                .w_full()
                .center_y()
                .gap(9.0)
                .child(
                    el().size(21.0, 21.0)
                        .tint_motion()
                        .shrink_by(0.0)
                        .center()
                        .radius(10.5)
                        .fill(fill)
                        .border(1.0, if current || done { fill } else { card_border })
                        .child(label(mark, 10.0, 700.0, mark_color)),
                )
                .child(
                    label(
                        tr(text),
                        11.0,
                        if current { 650.0 } else { 400.0 },
                        if current { ink } else { muted },
                    )
                    .grow(1.0)
                    .min_w(0.0)
                    .wrap(),
                ),
        );
    }
    let mut footer = col().w_full().items_center().gap(5.0);
    if state.settings_opened {
        footer = footer.child(
            row()
                .h(21.0)
                .center_y()
                .gap(7.0)
                .child(
                    el().size(7.0, 7.0)
                        .radius(3.5)
                        .fill(c("#eaa344"))
                        .box_shadow(Shadow {
                            spread: 4.0,
                            color: c("#eaa344").alpha(0.13),
                            ..Shadow::default()
                        }),
                )
                .child(label(tr(WAITING), 10.0, 400.0, muted)),
        );
    }
    let open = if state.opening {
        "正在打开…"
    } else if state.settings_opened {
        "重新打开系统设置"
    } else {
        "打开辅助功能设置"
    };
    footer = footer
        .child(
            button(
                tr(open),
                ButtonStyle::Primary,
                !state.opening && !state.checking,
                p,
                |s: &mut State| s.permission.open_settings(&s.host),
            )
            .w_full()
            .h(41.0)
            .fill(c("#5267df"))
            .box_shadow(Shadow {
                y: 6.0,
                blur: 14.0,
                color: c("#4052be").alpha(0.20),
                ..Shadow::default()
            }),
        )
        .child(
            button(
                tr("稍后处理"),
                ButtonStyle::Quiet,
                !state.closing,
                p,
                |s: &mut State| s.permission.close(&s.host),
            )
            .w_full()
            .h(31.0),
        )
        .child(
            label(
                tr("权限仅在本机用于模拟粘贴和远程输入，不会用于记录键盘输入。"),
                9.0,
                400.0,
                choose("#929baa", "#747f90"),
            )
            .w_full()
            .align(Align::Center)
            .wrap(),
        );
    if !state.error.is_empty() {
        footer = footer.child(label(&state.error, 10.0, 500.0, p.danger).w_full().wrap());
    }
    root.child(
        col()
            .w_full()
            .grow(1.0)
            .min_h(0.0)
            .scroll(ScrollSpec::default())
            .child(body.child(steps).child(footer)),
    )
}
