//! A secondary Rune surface shares the picker's selection, previews and input state.
//! All placement calculations are in top-down logical desktop points.
#[cfg(target_os = "macos")]
mod macos;

use super::{Item, Kind, State, view};
#[cfg(target_os = "windows")]
use crate::protocol::Request as HostRequest;
use rune::{CloseResponse, SharedWindowSpec, Tx, WindowHandle, WindowOptions, WindowPlacement};
use serde_json::json;
#[cfg(target_os = "windows")]
use std::sync::{Arc, mpsc::Sender};

const GAP: f32 = 8.;
const MARGIN: f32 = 8.;
const MIN: [f32; 2] = [352., 284.];
const DEFAULT: [f32; 2] = [660., 580.];

#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) struct Placement {
    pub frame: [f32; 4],
    pub left: bool,
    scale: f32,
    limit: [f32; 2],
}

impl Placement {
    fn physical_bounds(self) -> ((i32, i32), (u32, u32)) {
        let [x, y, w, h] = self.frame.map(|v| (v * self.scale).round());
        ((x as i32, y as i32), (w as u32, h as u32))
    }

    fn matches(self, pos: WindowPlacement) -> bool {
        let (origin, size) = self.physical_bounds();
        pos.content_position == origin && pos.content_size == size
    }

    fn apply(self, handle: &WindowHandle) {
        if cfg!(target_os = "windows")
            && handle
                .scale()
                .is_some_and(|scale| scale as f32 != self.scale)
        {
            // set_frame uses the window's current scale. Move in physical
            // pixels first; on_placement finishes the resize at the new DPI.
            handle.set_position(self.physical_bounds().0);
        } else {
            handle.set_frame(self.frame, None);
        }
    }
}

fn preferred_size(item: &Item, saved: Option<[f32; 2]>) -> [f32; 2] {
    if let Some(saved) = saved {
        return saved;
    }
    // Use the history metadata so the window opens at its final height,
    // even while the full document or file list is still loading.
    let height = match item.kind {
        _ if item.sensitive => MIN[1],
        Kind::Text | Kind::Html if item.character_count.is_some_and(|n| n <= 160) => 320.,
        Kind::Files => (180. + item.item_count as f32 * 46.).clamp(MIN[1], DEFAULT[1]),
        _ => DEFAULT[1],
    };
    [DEFAULT[0], height]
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
    scale: f32,
    preferred: [f32; 2],
    current: Option<bool>,
) -> Option<Placement> {
    let [x, y, w, _] = panel;
    let [sx, sy, sw, sh] = screen;
    let left_edge = (x - GAP).min(sx + sw - MARGIN);
    let right_edge = (x + w + GAP).max(sx + MARGIN);
    let before = left_edge - sx - MARGIN;
    let after = sx + sw - right_edge - MARGIN;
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
    let px = if left { left_edge - width } else { right_edge };
    let py = sy + (y - sy).clamp(MARGIN, sh - height - MARGIN);
    Some(Placement {
        frame: [px, py, width, height],
        left,
        scale,
        limit,
    })
}

fn place_for_window(
    pos: WindowPlacement,
    preferred: [f32; 2],
    current: Option<bool>,
) -> Option<Placement> {
    // Take both rectangles from one native snapshot. In particular, Windows
    // desktop origins are physical pixels even on a mixed-DPI desktop.
    let ((sx, sy), (sw, sh)) = pos.work_area?;
    let scale = pos.scale as f32;
    if !scale.is_finite() || scale <= 0. {
        return None;
    }
    let (x, y) = pos.content_position;
    let (w, h) = pos.content_size;
    let panel = [x as f32, y as f32, w as f32, h as f32].map(|v| v / scale);
    let screen = [sx as f32, sy as f32, sw as f32, sh as f32].map(|v| v / scale);
    place(panel, screen, scale, preferred, current)
}

#[derive(Default)]
pub(super) struct Side {
    #[cfg(target_os = "macos")]
    movement: Option<macos::Movement>,
    #[cfg(target_os = "windows")]
    registration: Option<Arc<Sender<HostRequest>>>,
    handle: Option<WindowHandle>,
    preferred: Option<[f32; 2]>,
    resized: bool,
    pub placement: Option<Placement>,
    pub fallback: bool,
    picker_focus: bool,
    focus: bool,
}

fn preview_window(
    product: crate::Product,
    serial: u64,
    size: (f32, f32),
) -> SharedWindowSpec<State> {
    SharedWindowSpec::new(
        format!("clipboard-preview-{serial}"),
        format!("{} · Clipboard Preview", product.name()),
        size,
        view::side_window,
    )
    .open_inactive()
    .poll(|s, _, tx| s.handoff_native_drag(tx))
    .on_key(State::key)
    .on_focus(|s, focused, _| s.panel_focus(true, focused))
    .on_close_request(|s, _| {
        s.close_preview();
        CloseResponse::Defer
    })
    .on_open_failed(|s, _, _| s.fallback_side())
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
        let item = &self.preview.as_ref()?.item;
        let pos = self.host.native.borrow().as_ref()?.placement()?;
        let current = self.side.placement.map(|place| place.left);
        #[cfg(target_os = "macos")]
        let current = self
            .side
            .movement
            .as_ref()
            .map(macos::Movement::left)
            .or(current);
        place_for_window(pos, preferred_size(item, self.side.preferred), current)
    }

    fn set_side(&mut self, next: Placement) {
        #[cfg(target_os = "macos")]
        if let Some(movement) = &self.side.movement {
            movement.update(next.left);
        }
        let previous = self.side.placement.replace(next);
        if previous.map(|p| p.frame[2]) != Some(next.frame[2]) {
            self.reflow_preview();
        }
    }

    fn reflow_preview(&mut self) {
        if self.preview.as_ref().is_some_and(|p| {
            !p.showing_source() && p.text.as_ref().is_some_and(|t| t.safe_html.is_some())
        }) {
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
            // Only the outside grip can resize this anchored window.
            .resizable(false)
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
        let spec = preview_window(self.host.product, self.serial, (w, h));
        let spec = if cfg!(target_os = "windows") {
            // Initial logical positions resolve at the default display's DPI.
            let (origin, size) = next.physical_bounds();
            spec.options(options.position(origin).physical_size(size))
                .on_placement(|s, pos, tx| {
                    // A cross-monitor move may have applied the OS-suggested
                    // frame. Finish the resize once the new DPI is active.
                    if let (Some(handle), Some(target)) = (&s.side.handle, s.side.placement)
                        && tx.window_key() == Some(handle.key())
                        && !target.matches(pos)
                    {
                        target.apply(handle);
                    }
                    false
                })
        } else {
            spec.options(options).logical_position((x.into(), y.into()))
        };
        #[cfg(target_os = "macos")]
        let spec = {
            let picker = self.host.native.borrow().clone();
            spec.on_ready(move |preview| {
                if let Some(picker) = &picker {
                    macos::attach(picker, preview);
                }
            })
        };
        #[cfg(target_os = "windows")]
        let spec = {
            // Register before the first frame. A late creation callback for a
            // dismissed preview must not overwrite its replacement.
            self.side.registration = self.host.requests.clone().map(Arc::new);
            let registration = self.side.registration.as_ref().map(Arc::downgrade);
            spec.on_created(move |preview| {
                let Some(tx) = registration.as_ref().and_then(|r| r.upgrade()) else {
                    return;
                };
                let _ = preview.with_raw_handle(|raw| {
                    if let rune::raw_window_handle::RawWindowHandle::Win32(w) = raw.as_raw() {
                        let _ = tx.send(HostRequest::ClipboardPreview {
                            hwnd: Some(w.hwnd.get()),
                        });
                    }
                });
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
                .and_then(|picker| macos::Movement::observe(picker, handle.clone(), next.left));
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

    pub(crate) fn follow_side(&mut self) -> bool {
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
        // An AppKit child may already have moved with its parent.
        if !(cfg!(target_os = "macos") && handle.placement().is_some_and(|p| next.matches(p))) {
            next.apply(handle);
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
        if drag.phase == rune::Phase::Down {
            let (x, y) = drag.screen_point().unwrap_or_default();
            drag.data = place.scale;
            drag.set_data_xy(self.side.preferred.unwrap_or_default());
            drag.set_data_rect([x as f32, y as f32, place.frame[2], place.frame[3]]);
            return;
        }
        if drag.cancelled() {
            let saved = drag.data_xy();
            self.side.preferred = (saved != [0.; 2]).then_some(saved);
            self.side.resized &= self.side.preferred.is_some();
            self.follow_side();
            return;
        }
        let [start_x, start_y, w, h] = drag.data_rect();
        let (dx, dy) = drag.screen_point().map_or((drag.dx, drag.dy), |(x, y)| {
            (
                (x as f32 - start_x) / drag.data,
                (y as f32 - start_y) / drag.data,
            )
        });
        self.side_resized(
            (w + if place.left { -dx } else { dx }).clamp(MIN[0], place.limit[0]),
            (h + dy).clamp(MIN[1], place.limit[1]),
        );
    }

    fn side_resized(&mut self, width: f32, height: f32) {
        let Some(old) = self.side.placement else {
            return;
        };
        let [_, _, w, h] = old.frame;
        if (width - w).abs() < 1. && (height - h).abs() < 1. {
            return;
        }
        let mut size = self.side.preferred.unwrap_or([w, h]);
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

    #[cfg(target_os = "windows")]
    pub(super) fn order_side(&self, visible: bool) {
        if self.visible
            && let Some(handle) = &self.side.handle
        {
            handle.set_visible(visible);
        }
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
        #[cfg(target_os = "windows")]
        if let Some(tx) = self.side.registration.take() {
            let _ = tx.send(HostRequest::ClipboardPreview { hwnd: None });
        }
        self.side.placement = None;
        self.side.fallback = false;
        if let Some(handle) = self.side.handle.take() {
            if self
                .drag
                .as_ref()
                .is_some_and(|drag| drag.source_window.as_deref() == Some(handle.key()))
            {
                self.cancel_drag();
            }
            if !cfg!(target_os = "windows")
                && self.side.focus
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
mod placement_tests {
    use super::*;

    #[test]
    fn switch_only_when_the_current_side_runs_out_of_space() {
        let screen = [0., 30., 1920., 962.];
        let at = |x, left| place([x, 80., 540., 760.], screen, 1., DEFAULT, Some(left)).unwrap();
        assert!(!at(704., false).left);
        let flipped = at(705., false);
        assert!(flipped.left);
        assert_eq!(flipped.frame[0], 37.);
        assert!(at(676., true).left);
        assert!(!at(675., true).left);
        assert_eq!(at(675., true).frame[0], 1223.);
        assert!(!choose_left(601., 599., 660., Some(false)));
        assert!(choose_left(599., 601., 660., Some(true)));
        assert!(choose_left(620., 580., 660., Some(false)));
        assert!(choose_left(356., 350., 660., Some(false)));
    }

    #[test]
    fn preview_aligns_with_the_picker_and_stays_in_the_work_area() {
        let screen = [0., 32., 1920., 944.];
        let at = |y| place([64., y, 540., 820.], screen, 2., DEFAULT, None).unwrap();
        let top = at(50.);
        assert!(!top.left);
        assert_eq!(top.frame, [612., 50., 660., 580.]);
        assert_eq!(at(10.).frame[1], 40.);
        let bottom = at(730.);
        assert_eq!(bottom.frame[1] + bottom.frame[3], 968.);
    }

    #[test]
    fn physical_placement_uses_the_pickers_dpi_on_either_display() {
        let left = WindowPlacement {
            content_position: (-1110, 90),
            content_size: (810, 1140),
            scale: 1.5,
            work_area: Some(((-2880, 48), (2880, 1392))),
            ..Default::default()
        };
        let first = place_for_window(left, DEFAULT, None).unwrap();
        assert_eq!(first.physical_bounds(), ((-2112, 90), (990, 870)));
        let right = WindowPlacement {
            content_position: (2525, 125),
            content_size: (675, 950),
            scale: 1.25,
            work_area: Some(((2400, 0), (2400, 1350))),
            ..Default::default()
        };
        let moved = place_for_window(right, DEFAULT, Some(first.left)).unwrap();
        assert_eq!(moved.physical_bounds(), ((3210, 125), (825, 725)));
        assert!(moved.matches(WindowPlacement {
            content_position: (3210, 125),
            content_size: (825, 725),
            ..right
        }));
    }

    #[test]
    fn automatic_height_uses_metadata_until_the_user_resizes() {
        let mut item = Item {
            character_count: Some(160),
            ..Item::default()
        };
        assert_eq!(preferred_size(&item, None), [660., 320.]);
        item.character_count = Some(800);
        assert_eq!(preferred_size(&item, None), DEFAULT);
        item.kind = Kind::Image;
        assert_eq!(preferred_size(&item, None), DEFAULT);
        item.kind = Kind::Files;
        item.item_count = 1;
        assert_eq!(preferred_size(&item, None)[1], MIN[1]);
        item.item_count = 5;
        assert_eq!(preferred_size(&item, None)[1], 410.);
        item.item_count = 128;
        assert_eq!(preferred_size(&item, None), DEFAULT);
        item.sensitive = true;
        assert_eq!(preferred_size(&item, None)[1], MIN[1]);
        assert_eq!(preferred_size(&item, Some([426., 388.])), [426., 388.]);
    }

    #[test]
    fn narrow_display_fits_the_minimum_with_a_gap_on_both_edges() {
        let panel = [0., 0., 420., 560.];
        let fit = |width| place(panel, [0., 0., width, 720.], 1., DEFAULT, None);
        assert_eq!(fit(788.).unwrap().frame, [428., 8., 352., 580.]);
        assert!(fit(787.).is_none());
    }

    #[test]
    fn only_a_grip_resize_persists_the_requested_dimensions() {
        let (tx, rx) = std::sync::mpsc::channel();
        let mut state = State::default();
        state.host.requests = Some(tx);
        let short = place(
            [48., 80., 420., 700.],
            [0., 0., 1540., 900.],
            1.,
            [660., 320.],
            None,
        );
        state.side.placement = short;
        state.drop_side();
        assert!(rx.try_recv().is_err());
        state.side.placement = short;
        state.side_resized(520., 320.);
        state.drop_side();
        let crate::protocol::Request::Call { command, args, .. } = rx.try_recv().unwrap() else {
            panic!("expected to save preview dimensions");
        };
        assert_eq!(command, "native_clipboard_preview_size");
        assert_eq!(args, json!({"width": 520., "height": 320.}));
    }

    #[test]
    fn left_display_and_constrained_space_do_not_overwrite_size_preference() {
        let screen = [-1440., -100., 1440., 860.];
        let panel = [-624., -80., 540., 800.];
        let saved = [880., 910.];
        let left = place(panel, screen, 1., saved, None).unwrap();
        assert!(left.left);
        assert_eq!(left.frame, [-1432., -92., 800., 844.]);
        assert_eq!(left.frame[0] + left.frame[2] + GAP, panel[0]);
        assert_eq!(
            place(panel, [-1920., -100., 1920., 1080.], 1., saved, None)
                .unwrap()
                .frame[2..],
            saved
        );
        assert!(
            place(
                [330., 0., 540., 700.],
                [0., 0., 1200., 800.],
                1.,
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

#[cfg(all(test, feature = "headless"))]
mod tests;
