//! Short, renderer-driven feedback. Sequence endpoints are also the poses Rune
//! uses when settling a window or honouring the system's Reduce Motion setting.
use rune::{Anim, Beat, Color, Curve, Easing, El, LoopSpec, Sequence, Spring, Transition, el};

pub(crate) trait MotionExt {
    fn jelly(self) -> Self;
    fn tint_motion(self) -> Self;
    fn sheet_in(self) -> Self;
    fn fold_in(self) -> Self;
    fn progress_motion(self) -> Self;
}

const OUT: Easing = Easing::cubic(0.2, 0.8, 0.2, 1.0);
const FOLD: &[Beat] = &[
    Beat::new(0.0).opacity(0.72).translate(6.0, 0.0),
    Beat::new(0.18).easing(OUT),
];
const SHEET: &[Beat] = &[
    Beat::new(0.0)
        .translate(0.0, 10.0)
        .scale(0.974)
        .opacity(0.55),
    Beat::new(0.185)
        .translate(0.0, -0.8)
        .scale(1.003)
        .easing(OUT),
    Beat::new(0.27),
];

impl MotionExt for El {
    fn jelly(self) -> Self {
        self.press_scale_xy(0.978, 0.94)
            .press_motion(
                Curve::tween(0.065, Easing::EASE_OUT),
                Spring::new(0.265, 0.32),
            )
            .hover_motion(
                Curve::tween(0.11, OUT),
                Curve::tween(0.15, Easing::EASE_OUT),
            )
    }

    fn tint_motion(self) -> Self {
        self.motion(Spring::new(0.16, 0.0))
            .frame_motion(Anim::INSTANT)
            .hover_motion(
                Curve::tween(0.105, OUT),
                Curve::tween(0.15, Easing::EASE_OUT),
            )
    }

    fn sheet_in(self) -> Self {
        self.transition(Transition::none())
            .mount_whole()
            .sequence(Sequence::new(SHEET))
    }

    fn fold_in(self) -> Self {
        self.transition(Transition::none())
            .mount_whole()
            .sequence(Sequence::new(FOLD))
    }

    fn progress_motion(self) -> Self {
        // Progress and switch values arrive via host updates. Opt only these
        // leaves into reflow so the rest of an IPC update still lands immediately.
        self.reflow_motion(Curve::tween(0.14, Easing::EASE_OUT))
    }
}

// A small ring of motes, each with its own launch, deceleration and fade.
// Static poses avoid generating randomness and allocating paths on every build.
const fn mote(x: f32, y: f32) -> [Beat; 3] {
    [
        Beat::new(0.0)
            .opacity(0.0)
            .scale(0.45)
            .translate(x * 0.38, y * 0.38),
        Beat::new(0.11)
            .opacity(0.96)
            .translate(x * 0.72, y * 0.72)
            .easing(Easing::EASE_OUT),
        Beat::new(0.405)
            .opacity(0.0)
            .scale(0.18)
            .translate(x, y)
            .easing(Easing::EASE_OUT),
    ]
}
const fn ring(k: f32) -> [[Beat; 3]; 7] {
    [
        mote(-16. * k, -7. * k),
        mote(-5. * k, -18. * k),
        mote(10. * k, -14. * k),
        mote(18. * k, 0.),
        mote(11. * k, 13. * k),
        mote(-4. * k, 17. * k),
        mote(-16. * k, 8. * k),
    ]
}
const MOTES: [[Beat; 3]; 7] = ring(1.);
const LARGE_MOTES: [[Beat; 3]; 7] = ring(2.85);

pub(crate) fn sparkle(icon: El, size: f32, color: Color) -> El {
    const POP: &[Beat] = &[
        Beat::new(0.).scale(0.72),
        Beat::new(0.14).scale(1.09).easing(OUT),
        Beat::new(0.26),
    ];
    let motes = if size > 48. { &LARGE_MOTES } else { &MOTES };
    el().size(size, size)
        .center()
        .child(icon.sequence(Sequence::new(POP)))
        .children(motes.iter().enumerate().map(|(i, beats)| {
            let r = if i % 2 == 0 { 1.55 } else { 1.05 };
            let center = size * 0.5 - r;
            el().absolute(center, center)
                .size(2. * r, 2. * r)
                .radius(r)
                .fill(color)
                .inert()
                .transition(Transition::none())
                .sequence(Sequence::new(beats).delay(0.045 + (i % 3) as f64 * 0.026))
        }))
}

/// First child of a surfaced card. A single sweep leaves a quiet tinted edge.
pub(crate) fn rim(width: f32, radius: f32, base: Color, accent: Color, surface: Color) -> El {
    el().absolute(0., 0.)
        .w_full()
        .h_full()
        .inert()
        .transition(Transition::none())
        .padding(width)
        .radius(radius)
        .conic_gradient(
            [0.5, 0.5],
            0.,
            [
                (0., base),
                (0.38, base),
                (0.57, accent),
                (0.60, accent.mix(Color::WHITE, 0.4)),
                (0.66, base),
                (1., base),
            ],
        )
        .looping(LoopSpec::conic_angle(0.86))
        .loop_times(1)
        .child(
            el().w_full()
                .h_full()
                .radius((radius - width).max(0.))
                .fill(surface),
        )
}

/// The trailing two lobes catch up with the thumb at different rates. They
/// overlap even at peak stretch and disappear inside it when the track rests.
pub(crate) fn liquid_thumb(on: bool) -> El {
    let x = if on { 20. } else { 0. };
    el().size(20., 20.)
        .inert()
        .children(
            [(13., 0.275), (17., 0.215), (20., 0.155)].map(|(size, duration)| {
                let inset = (20. - size) * 0.5;
                el().absolute(inset, inset)
                    .size(size, size)
                    .radius(size * 0.5)
                    .fill(Color::WHITE)
                    .offset(x, 0.)
                    .reflow_motion(Anim::INSTANT)
                    .offset_motion(Spring::new(duration, 0.16))
            }),
        )
}

/// Two drops follow the diagonal of the brand's device link into a single
/// mark. The business surface is usable for the full duration of the reveal.
pub(crate) fn brand(mark: El) -> El {
    const MERGE: &[Beat] = &[
        Beat::new(0.).scale(0.64).opacity(0.0),
        Beat::new(0.11).scale(0.77).opacity(0.05),
        Beat::new(0.29).scale(1.08).easing(OUT),
        Beat::new(0.44),
    ];
    const fn drop(x: f32, y: f32) -> [Beat; 4] {
        [
            Beat::new(0.).translate(x, y).scale(0.68),
            Beat::new(0.13).translate(x * 0.36, y * 0.36).scale(0.93),
            Beat::new(0.21).scale(1.32).easing(Easing::EASE_OUT),
            Beat::new(0.32).opacity(0.).scale(1.0),
        ]
    }
    const DROPS: &[[Beat; 4]] = &[drop(-10., 6.), drop(10., -6.)];
    el().size(24., 24.)
        .inert()
        .children(DROPS.iter().map(|beats| {
            el().absolute(5., 5.)
                .size(14., 14.)
                .radius(7.)
                .linear_gradient(
                    0.85,
                    [(0., Color::srgb(0x17cde6)), (1., Color::srgb(0x6951ff))],
                )
                .sequence(Sequence::new(beats))
        }))
        .child(mark.sequence(Sequence::new(MERGE)))
}

#[cfg(test)]
mod tests {
    use super::*;
    use rune::{Env, Runtime, col};

    #[test]
    fn host_updates_move_only_the_progress_and_thumb_then_come_to_rest() {
        for reduced in [false, true] {
            let mut rt = Runtime::new(
                false,
                |on, _| {
                    col()
                        .w(100.)
                        .child(liquid_thumb(*on))
                        .child(
                            el().key("fill")
                                .w_frac(if *on { 0.8 } else { 0.2 })
                                .h(4.)
                                .progress_motion(),
                        )
                        .child(el().key("sibling").w(if *on { 80. } else { 20. }).h(4.))
                },
                (100., 60.),
                Env::new(false, 1.),
            );
            rt.core_mut().enable_motion_needs_cause();
            rt.set_system_reduced_motion(reduced);
            rt.frame(0.);
            rt.update(|on, _| *on = true);
            rt.frame(0.);
            rt.frame(0.04);
            let elements = rt.elements();
            let width = |key| {
                elements
                    .iter()
                    .find(|e| e.key.as_deref() == Some(key))
                    .unwrap()
                    .rect[2]
            };
            let thumb = elements.iter().find(|e| e.radius == 10.).unwrap().rect[0];
            assert_eq!(width("sibling"), 80.);
            if reduced {
                assert_eq!(width("fill"), 80.);
                assert_eq!(thumb, 20.);
            } else {
                assert!(
                    (20.1..79.9).contains(&width("fill")),
                    "width {}",
                    width("fill")
                );
                assert!((0.1..19.9).contains(&thumb), "thumb {thumb}");
            }
            rt.frame(1.);
            assert!(!rt.animating());
        }
    }
}
