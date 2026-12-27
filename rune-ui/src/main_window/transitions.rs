use super::{Page, State, Theme};
use crate::motion::MotionExt;
use rune::{
    BackdropBlur, Color, ColorMatrix, Easing, El, LoopSpec, Spring, Transition, Tween, col, el,
};
use std::cell::Cell;
use std::f32::consts::{FRAC_PI_2, PI};
use std::time::{Duration, Instant};

/// Only create a track on accepted navigation. A live renderer binding keeps
/// the perspective independent of lists, overlays and incoming IPC updates.
pub(super) struct Turn {
    angle: Tween<f32>,
    hinge: f32,
}

impl Page {
    fn nav_index(self) -> usize {
        Self::NAV
            .iter()
            .position(|(page, ..)| *page == self)
            .expect("page in sidebar")
    }
}

impl Turn {
    pub(super) fn between(from: Page, to: Page) -> Self {
        let forward = from.nav_index() < to.nav_index();
        Self {
            angle: Tween::linear(
                if forward { 0.085 } else { -0.085 },
                0.,
                Duration::from_millis(160),
            ),
            hinge: if forward { 0. } else { 1. },
        }
    }
}

pub(super) fn page(s: &State, t: Theme, body: El, reduced: bool) -> El {
    let mut panel = col()
        .key(format!("page-{:?}", s.page))
        .w_full()
        .h_full()
        .min_w(0.)
        .min_h(0.)
        .fold_in()
        .child(body.grow(1.).min_w(0.).h_full().w_full());
    if reduced {
        // An unbound Tween would start later when Reduce Motion is disabled.
        s.turn.take();
    } else if let Some(turn) = s.turn.borrow().as_ref() {
        panel = panel
            .origin(turn.hinge, 0.5)
            .perspective((t.width * 2.).max(1600.))
            .live_rotate_y(&turn.angle);
    }
    col().grow(1.).min_w(0.).h_full().clip_soft(0.).child(panel)
}

/// A moving plate and a softer trailing pool. They stay behind every label
/// (including intermediate rows) when jumping between distant destinations.
pub(super) fn selection(t: Theme, page: Page, row_height: f32, gap: f32) -> El {
    let y = page.nav_index() as f32 * (row_height + gap);
    el().absolute(0., 0.)
        .w_full()
        .h(row_height)
        .inert()
        .child(
            el().absolute(0., 0.)
                .w_full()
                .h_full()
                .radius(14.)
                .fill(t.accent.alpha(0.052))
                .offset(0., y)
                .offset_motion(Spring::new(0.295, 0.065)),
        )
        .child(
            el().key("nav-selection")
                .absolute(0., 0.)
                .w_full()
                .h_full()
                .radius(12.)
                .linear_gradient(
                    FRAC_PI_2,
                    [
                        (0., t.accent_soft.mix(t.accent, 0.055)),
                        (1., t.accent_soft),
                    ],
                )
                .border(1., t.accent.alpha(0.085))
                .offset(0., y)
                .offset_motion(Spring::new(0.215, 0.06)),
        )
}

const SWEEP: f64 = 0.36;

/// Remember only the effective appearance, never a snapshot of window contents.
#[derive(Default)]
pub(super) struct Mirror {
    dark: Cell<Option<bool>>,
    start: Cell<Option<Instant>>,
}

impl Mirror {
    pub(super) fn reset(&self) {
        self.dark.set(None);
        self.start.set(None);
    }

    pub(super) fn apply(&self, root: El, dark: bool, t: Theme, reduced: bool) -> El {
        if reduced {
            self.reset();
            return root;
        }
        if self.dark.replace(Some(dark)).is_some_and(|old| old != dark) {
            self.start.set(Some(Instant::now()));
        }
        let Some(start) = self.start.get() else {
            return root;
        };
        // Both panes move entirely beyond the clip on Rune's own clock.
        // Retire their nodes on a later rebuild without scheduling a wake.
        if start.elapsed().as_secs_f64() > SWEEP + 0.1 {
            self.start.set(None);
            return root;
        }

        let half = t.width * 0.5;
        let glass = BackdropBlur::new(0.45)
            .color_matrix(ColorMatrix::invert(1.).then(ColorMatrix::hue_rotate(PI)))
            .saturate(0.84);
        let veil = el()
            .key(if dark { "mirror-dark" } else { "mirror-light" })
            .absolute(0., 0.)
            .w_full()
            .h_full()
            .clip_soft(0.)
            .transition(Transition::none())
            .inert()
            .children([-1., 1.].map(|direction| {
                el().absolute(if direction < 0. { 0. } else { half }, 0.)
                    .w(half)
                    .h_full()
                    .backdrop_blur(glass)
                    .linear_gradient(
                        direction * FRAC_PI_2,
                        [
                            (0., Color::WHITE.alpha(0.76)),
                            (0.004, t.accent.alpha(0.38)),
                            (0.065, t.accent.alpha(0.07)),
                            (0.16, Color::TRANSPARENT),
                        ],
                    )
                    .looping(
                        LoopSpec::slide(SWEEP, [0., 0.], [direction * 1.01, 0.])
                            .easing(Easing::cubic(0.34, 0.0, 0.18, 1.0)),
                    )
                    .loop_times(1)
            }));
        root.child(veil)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::main_window::{fixture, view};
    use rune::{Env, Runtime};
    use serde_json::json;

    fn opened(reduced: bool) -> Runtime<State> {
        let mut state = State {
            open: true,
            ..State::default()
        };
        fixture(&mut state);
        state.apply_settings(json!({"language":"zhCn","theme":"light"}));
        let mut rt = Runtime::new(state, view, (1180., 760.), Env::new(false, 1.));
        rt.core_mut().enable_motion_needs_cause();
        rt.set_system_reduced_motion(reduced);
        rt.frame(0.);
        rt.frame(1.);
        rt
    }

    fn wait_for_rest(rt: &mut Runtime<State>) {
        for _ in 0..90 {
            if !rt.frame(1. / 60.) {
                break;
            }
        }
        assert!(!rt.animating());
    }

    fn press(rt: &mut Runtime<State>, key: &str) {
        let (x, y) = rt.find(key).unwrap();
        rt.pointer_move(x, y);
        rt.pointer_down(x, y);
        rt.pointer_up(x, y);
        rt.frame(1. / 60.);
    }

    #[test]
    fn rapid_navigation_keeps_only_the_current_page_and_retargets_the_plate() {
        for reduced in [false, true] {
            let mut rt = opened(reduced);
            for (page, key) in [
                (Page::Settings, "nav-Gear"),
                (Page::Notifications, "nav-Bell"),
                (Page::Transfer, "nav-PaperPlaneTilt"),
            ] {
                press(&mut rt, key);
                assert_eq!(rt.state.page, page);
                let pages: Vec<_> = rt
                    .elements()
                    .into_iter()
                    .filter_map(|e| e.key)
                    .filter(|k| k.starts_with("page-"))
                    .collect();
                assert_eq!(pages, [format!("page-{page:?}")]);
                if reduced {
                    assert!(rt.state.turn.borrow().is_none());
                    assert_eq!(rt.find("nav-selection").unwrap().1, rt.find(key).unwrap().1);
                }
            }
            wait_for_rest(&mut rt);
            assert_eq!(
                rt.find("nav-selection").unwrap().1,
                rt.find("nav-PaperPlaneTilt").unwrap().1
            );
        }
    }

    #[test]
    fn theme_sweep_requires_an_appearance_change_and_never_captures_input() {
        for (reduced, transparent) in [(false, false), (true, false), (false, true)] {
            let mut rt = opened(reduced);
            rt.set_system_reduced_transparency(transparent);
            assert!(rt.find("mirror-light").is_none());
            rt.update(|s, _| s.apply_settings(json!({"theme":"dark","language":"zhCn"})));
            rt.frame(0.);
            let veil = rt
                .elements()
                .into_iter()
                .find(|e| e.key.as_deref() == Some("mirror-dark"));
            assert_eq!(veil.is_some(), !reduced && !transparent);
            assert!(veil.is_none_or(|e| e.inert));
            press(&mut rt, "nav-PaperPlaneTilt");
            assert_eq!(rt.state.page, Page::Transfer);
            wait_for_rest(&mut rt);
            rt.update(|s, _| s.hidden());
            rt.frame(0.);
            assert!(rt.find("mirror-dark").is_none());
        }
    }

    #[test]
    fn only_confirmed_successes_replay_the_particle_mark() {
        let mut rt = opened(false);
        for i in [1, 2] {
            rt.update(|s, _| s.feedback("ok", false));
            rt.frame(0.);
            assert!(rt.find(&format!("toast-success-{i}")).is_some());
        }
        for error in [true, false] {
            rt.update(|s, _| {
                s.event(
                    "desktop-notification",
                    json!({"body":"status","error":error}),
                );
            });
            rt.frame(0.);
            assert!(rt.find("toast-success-2").is_none());
            assert!(rt.find("main-toast-close").is_some());
        }
    }
}
