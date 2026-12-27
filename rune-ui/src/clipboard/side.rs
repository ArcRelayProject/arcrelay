//! A secondary Rune surface shares the picker's selection, previews and input state.
//! All placement calculations are in top-down logical desktop points.
#[cfg(target_os = "macos")]
mod macos;

use super::{State, view};
use rune::{CloseResponse, SharedWindowSpec, Tx, WindowHandle, WindowOptions};
use serde_json::json;

pub(super) const TIP: f32 = 12.;
const MARGIN: f32 = 8.;
const MIN: [f32; 2] = [446., 360.];
const DEFAULT: [f32; 2] = [660., 580.];

#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) struct Placement {
    pub frame: [f32; 4],
    pub left: bool,
    pub arrow: f32,
    limit: [f32; 2],
    top_offset: f32,
}

// Keep the current side while it fits. On narrow screens, require a
// meaningful gain before switching between two constrained sides.
fn choose_left(before: f32, after: f32, width: f32, current: Option<bool>) -> bool {
    let Some(left) = current else {
        return before >= after;
    };
    let (here, other) = if left {
        (before, after)
    } else {
        (after, before)
    };
    if here < width && other >= MIN[0] && (other >= width || here < MIN[0] || other - here >= 24.) {
        !left
    } else {
        left
    }
}

fn place(
    panel: [f32; 4],
    screen: [f32; 4],
    row: f32,
    preferred: [f32; 2],
    current: Option<bool>,
) -> Option<Placement> {
    let [x, y, w, _] = panel;
    let [sx, sy, sw, sh] = screen;
    let before = x - sx - MARGIN;
    let after = sx + sw - (x + w) - MARGIN;
    let left = choose_left(before, after, preferred[0].max(MIN[0]), current);
    let limit = [
        (if left { before } else { after }).floor(),
        (sh - 2. * MARGIN).floor(),
    ];
    if limit[0] < MIN[0] || limit[1] < MIN[1] {
        return None;
    }
    let width = preferred[0].clamp(MIN[0], limit[0]);
    let height = preferred[1].clamp(MIN[1], limit[1]);
    let anchor = y + row;
    let px = if left { x - width } else { x + w };
    // Keep the surface stationary while the arrow can follow the row.
    let py = (y + 12.)
        .clamp(anchor - height + 23., anchor - 23.)
        .clamp(sy + MARGIN, sy + sh - height - MARGIN)
        .round();
    Some(Placement {
        frame: [px, py, width, height],
        top_offset: py - y,
        left,
        arrow: (anchor - py).clamp(23., height - 23.).round(),
        limit,
    })
}

fn already_placed(handle: &WindowHandle, frame: [f32; 4]) -> bool {
    if !cfg!(target_os = "macos") {
        return false;
    }
    let Some(pos) = handle.placement() else {
        return false;
    };
    let (x, y) = pos.content_position;
    let (w, h) = pos.content_size;
    [x as f32, y as f32, w as f32, h as f32]
        .into_iter()
        .zip(frame)
        .all(|(actual, desired)| (actual / pos.scale as f32 - desired).abs() < 0.75)
}

#[derive(Default)]
pub(super) struct Side {
    #[cfg(target_os = "macos")]
    movement: Option<macos::Movement>,
    handle: Option<WindowHandle>,
    preferred: Option<[f32; 2]>,
    resized: bool,
    pub placement: Option<Placement>,
    pub list_y: f32,
    pub fallback: bool,
    picker_focus: bool,
    focus: bool,
}

impl State {
    pub(crate) fn panel_focus(&mut self, child: bool, focused: bool) {
        if child {
            self.side.focus = focused;
        } else {
            self.side.picker_focus = focused;
        }
        self.host.send(crate::protocol::Request::Focus {
            window: self.host.label.clone(),
            focused: self.side.focus || self.side.picker_focus,
        });
    }

    pub(super) fn side_preference(&mut self, value: &serde_json::Value) {
        if let Ok(size) = serde_json::from_value::<[f32; 2]>(value.clone())
            && size.iter().all(|v| v.is_finite() && *v > 0.)
        {
            self.side.preferred = Some(size);
        }
    }

    pub(super) fn in_panel(&self) -> bool {
        self.side.fallback || self.host.native.borrow().is_none()
    }

    fn desired_side(&self) -> Option<Placement> {
        let id = self.preview.as_ref()?.item.id;
        let layout = self.layout();
        let i = layout.index(id)?;
        let mid = (layout.top(i) + layout.top(i + 1) - 8.) / 2. - self.scroll;
        let row = self.side.list_y + mid.clamp(0., self.list_height());
        let parent = self.host.native.borrow();
        let window = parent.as_ref()?;
        let pos = window.placement()?;
        let display = window.display()?;
        let ((sx, sy), (sw, sh)) = display.work_area();
        let d = pos.scale as f32;
        let (x, y) = pos.content_position;
        let (w, h) = pos.content_size;
        let panel = [x as f32, y as f32, w as f32, h as f32].map(|v| v / d);
        let screen = [sx as f32, sy as f32, sw as f32, sh as f32].map(|v| v / display.scale as f32);
        #[cfg(target_os = "macos")]
        let current = self.side.movement.as_ref().map(macos::Movement::left);
        #[cfg(not(target_os = "macos"))]
        let current = None;
        place(
            panel,
            screen,
            row,
            self.side.preferred.unwrap_or(DEFAULT),
            current,
        )
    }

    fn set_side(&mut self, next: Placement) {
        #[cfg(target_os = "macos")]
        if let Some(movement) = &self.side.movement {
            movement.update(next);
        }
        let previous = self.side.placement.replace(next);
        if previous.map(|p| p.frame[2]) != Some(next.frame[2]) {
            self.reflow_preview();
        }
    }

    fn reflow_preview(&mut self) {
        if self
            .preview
            .as_ref()
            .is_some_and(|p| p.text.is_some() && !p.source_mode)
        {
            self.clear_preview_selection();
            self.render_preview();
        }
    }

    pub(super) fn show_side(&mut self, tx: &mut Tx) {
        if !self.visible || self.preview.is_none() || self.in_panel() {
            return;
        }
        if self.side.handle.is_some() {
            self.follow_side();
            return;
        }
        let Some(next) = self.desired_side() else {
            self.side.fallback = true;
            return;
        };
        let [x, y, w, h] = next.frame;
        let options = WindowOptions::default()
            .borderless(true)
            .transparent(true)
            .resizable(true)
            .always_on_top(cfg!(target_os = "windows"))
            .min_size((MIN[0], MIN[1]))
            .macos(|native| native.nonactivating_panel(true).shadow(true))
            .windows(|native| {
                native
                    .tool_window(true)
                    .skip_taskbar(true)
                    .no_activate(true)
            })
            .linux(|native| native.skip_taskbar(true));
        let spec = SharedWindowSpec::new(
            format!("clipboard-preview-{}", self.serial),
            "ArcRelay · Clipboard Preview",
            (w, h),
            view::side_window,
        )
        .options(options)
        .logical_position((x.into(), y.into()))
        .open_inactive()
        .on_key(State::key)
        .on_focus(|s, focused, _| s.panel_focus(true, focused))
        .on_close_request(|s, _| {
            s.close_preview();
            CloseResponse::Defer
        })
        .on_open_failed(|s, _, _| s.fallback_side());
        #[cfg(target_os = "macos")]
        let spec = {
            let picker = self.host.native.borrow().clone();
            spec.on_ready(move |preview| {
                if let Some(picker) = &picker {
                    macos::attach(picker, preview);
                }
            })
        };
        let handle = tx.open_shared_window(spec);
        handle.set_size_limits(Some((MIN[0], MIN[1])), Some(next.limit.into()));
        #[cfg(target_os = "macos")]
        {
            self.side.movement = self
                .host
                .native
                .borrow()
                .clone()
                .and_then(|picker| macos::Movement::observe(picker, handle.clone(), next));
        }
        self.side.handle = Some(handle);
        self.set_side(next);
    }

    fn fallback_side(&mut self) {
        self.drop_side();
        self.side.fallback = true;
        self.reflow_preview();
    }

    #[cfg(target_os = "macos")]
    pub(super) fn sync_side_direction(&mut self) -> bool {
        let (Some(movement), Some(place)) = (&self.side.movement, &mut self.side.placement) else {
            return false;
        };
        let left = movement.left();
        if place.left == left {
            return false;
        }
        place.left = left;
        true
    }

    pub(super) fn check_side_bounds(&mut self) -> bool {
        // The native observer handles live flips. Defer size changes and
        // text reflow until release, especially on narrow displays.
        #[cfg(target_os = "macos")]
        if self.side.handle.as_ref().is_some_and(macos::tracking) {
            return false;
        }
        self.follow_side()
    }

    pub(super) fn follow_side(&mut self) -> bool {
        let Some(handle) = &self.side.handle else {
            return false;
        };
        if handle.is_closed() {
            self.fallback_side();
            return true;
        }
        let Some(next) = self.desired_side() else {
            self.fallback_side();
            return true;
        };
        let old = self.side.placement;
        if old == Some(next) {
            return false;
        }
        if old.map(|p| p.limit) != Some(next.limit) {
            handle.set_size_limits(Some((MIN[0], MIN[1])), Some(next.limit.into()));
        }
        // A native child has already translated with its parent. Don't enqueue
        // a stale absolute position during the next UI turn.
        if old.map(|p| p.frame) != Some(next.frame) && !already_placed(handle, next.frame) {
            handle.set_frame(next.frame, None);
        }
        self.set_side(next);
        true
    }

    // A left-hand grip moves the window origin as well as changing its size.
    // Global pointer coordinates keep the drag anchored through either change.
    pub(super) fn resize_side_drag(&mut self, drag: &mut rune::Drag) {
        let Some(place) = self.side.placement else {
            return;
        };
        let scale = self.scale.max(1.);
        let (x, y) = drag.screen_point().map_or((drag.dx, drag.dy), |(x, y)| {
            (x as f32 / scale, y as f32 / scale)
        });
        if drag.phase == rune::Phase::Down {
            drag.set_data_rect([x, y, place.frame[2], place.frame[3]]);
            return;
        }
        let [start_x, start_y, w, h] = drag.data_rect();
        let (dx, dy) = if drag.cancelled() {
            (0., 0.)
        } else {
            (x - start_x, y - start_y)
        };
        self.side_resized(
            (w + if place.left { -dx } else { dx }).clamp(MIN[0], place.limit[0]),
            (h + dy).clamp(MIN[1], place.limit[1]),
        );
    }

    pub(super) fn side_resized(&mut self, width: f32, height: f32) {
        let Some(old) = self.side.placement else {
            return;
        };
        if width < MIN[0] - 1. || height < MIN[1] - 1. {
            return;
        }
        let [_, _, w, h] = old.frame;
        if (width - w).abs() < 1. && (height - h).abs() < 1. {
            return;
        }
        let mut size = self.side.preferred.unwrap_or(DEFAULT);
        if (width - w).abs() >= 1. {
            size[0] = width.round();
        }
        if (height - h).abs() >= 1. {
            size[1] = height.round();
        }
        self.side.preferred = Some(size);
        self.side.resized = true;
        self.follow_side();
    }

    pub(super) fn drop_side(&mut self) {
        if self.side.resized
            && let Some([width, height]) = self.side.preferred
        {
            self.host.call(
                "preview-size",
                "native_clipboard_preview_size",
                json!({ "width":width, "height":height }),
            );
        }
        self.side.resized = false;
        #[cfg(target_os = "macos")]
        {
            self.side.movement = None;
        }
        self.side.placement = None;
        self.side.fallback = false;
        if let Some(handle) = self.side.handle.take() {
            if self.side.focus
                && self.visible
                && let Some(parent) = self.host.native.borrow().as_ref()
            {
                parent.focus();
            }
            self.side.focus = false;
            #[cfg(target_os = "macos")]
            macos::detach(&handle);
            handle.close();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn switch_only_when_the_current_side_runs_out_of_space() {
        let screen = [0., 30., 1920., 962.];
        let at = |x, left| place([x, 80., 540., 760.], screen, 150., DEFAULT, Some(left)).unwrap();
        assert!(!at(712., false).left);
        let flipped = at(713., false);
        assert!(flipped.left);
        assert_eq!(flipped.frame[0], 53.);
        assert!(at(668., true).left);
        assert!(!at(667., true).left);
        assert_eq!(at(667., true).frame[0], 1207.);
        assert!(!choose_left(601., 599., 660., Some(false)));
        assert!(choose_left(599., 601., 660., Some(true)));
        assert!(choose_left(620., 580., 660., Some(false)));
        assert!(choose_left(450., 444., 660., Some(false)));
    }

    #[test]
    fn anchor_moves_before_window_moves_and_stays_in_work_area() {
        let screen = [0., 32., 1920., 944.];
        let panel = [64., 50., 540., 820.];
        let top = place(panel, screen, 160., DEFAULT, None).unwrap();
        let next = place(panel, screen, 260., DEFAULT, None).unwrap();
        assert!(!top.left);
        assert_eq!(top.frame[0], 604.);
        assert_eq!(top.frame, next.frame);
        assert_eq!(top.arrow + 100., next.arrow);
        let bottom = place(panel, screen, 730., DEFAULT, None).unwrap();
        assert_eq!(bottom.frame[1] + bottom.arrow, 780.);
        assert!(bottom.frame[1] + bottom.frame[3] <= 968.);
    }

    #[test]
    fn left_display_and_constrained_space_do_not_overwrite_size_preference() {
        let screen = [-1440., -100., 1440., 860.];
        let panel = [-624., -80., 540., 800.];
        let saved = [880., 910.];
        let left = place(panel, screen, 142., saved, None).unwrap();
        assert!(left.left);
        assert_eq!(left.frame, [-1432., -92., 808., 844.]);
        assert_eq!(left.frame[0] + left.frame[2], panel[0]);
        assert_eq!(
            place(panel, [-1920., -100., 1920., 1080.], 142., saved, None)
                .unwrap()
                .frame[2..],
            saved
        );
        assert!(
            place(
                [330., 0., 540., 700.],
                [0., 0., 1200., 800.],
                150.,
                DEFAULT,
                None
            )
            .is_none()
        );
    }

    #[test]
    fn focus_moves_between_surfaces_without_losing_clipboard_focus() {
        let (sender, receiver) = std::sync::mpsc::channel();
        let mut s = State::default();
        s.host.requests = Some(sender);
        s.panel_focus(false, true);
        s.panel_focus(true, true);
        s.panel_focus(false, false);
        s.panel_focus(true, false);
        let states: Vec<_> = receiver
            .try_iter()
            .map(|event| {
                let crate::protocol::Request::Focus { focused, .. } = event else {
                    panic!("expected focus")
                };
                focused
            })
            .collect();
        assert_eq!(states, [true, true, true, false]);
    }
}
