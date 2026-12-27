use rune::{Color, El, TextStyle, col, el, row};
use serde::Deserialize;
use serde_json::Value;

use super::{State, c, icon, label};
use crate::Host;
use crate::motion::MotionExt;

#[derive(Default, Deserialize)]
#[serde(default, rename_all = "camelCase")]
struct Model {
    title: String,
    position: String,
    preview: String,
    stop_label: String,
    current: usize,
    total: usize,
    complete: bool,
    theme: String,
}

#[derive(Default)]
pub(super) struct Hud {
    model: Model,
    stopping: bool,
}

impl Hud {
    pub(super) fn update(&mut self, payload: Value) {
        let payload = payload.get("model").cloned().unwrap_or(payload);
        if let Ok(model) = serde_json::from_value(payload) {
            self.model = model;
        }
    }

    pub(super) fn stop(&mut self, host: &Host) {
        if !self.stopping {
            self.stopping = true;
            host.call("hud-stop", "native_stop_continuous_paste", Value::Null);
        }
    }

    pub(super) fn stopped(&mut self) {
        self.stopping = false;
    }

    pub(super) fn hidden(&mut self) {
        *self = Self::default();
    }
}

pub(super) fn view(state: &State, system_dark: bool) -> El {
    let model = &state.hud.model;
    let dark = model.theme == "dark" || (model.theme != "light" && system_dark);
    let surface = if dark { c("#1f2229") } else { c("#fafafc") };
    let text = if dark { c("#f3f4f8") } else { c("#24262d") };
    let secondary = if dark { c("#b8bbc7") } else { c("#737681") };
    let accent = if dark { c("#7c82ff") } else { c("#5b5ff0") };
    let completed = c("#238a58");
    let icon_color = if model.complete { completed } else { accent };
    let track = if dark { c("#444854") } else { c("#e8e9f0") };
    let badge = el()
        .absolute(12.0, 12.0)
        .size(38.0, 38.0)
        .radius(11.0)
        .center()
        .fill(icon_color.alpha(if dark { 0.28 } else { 0.13 }))
        .child(if model.complete {
            icon("Check", 20.0, completed)
                .key("paste-complete")
                .sheet_in()
        } else {
            icon("ClipboardText", 20.0, icon_color)
        });
    let title = label(&model.title, 13.0, 700.0, text)
        .w(208.0)
        .h(18.0)
        .truncate()
        .absolute(60.0, 11.0);
    let preview = label(
        model.preview.lines().next().unwrap_or_default(),
        11.0,
        400.0,
        text,
    )
    .font(TextStyle::new(11.0, 400.0).mono())
    .w(208.0)
    .h(16.0)
    .truncate()
    .absolute(60.0, 49.0);
    let close = el()
        .absolute(278.0, 12.0)
        .size(30.0, 30.0)
        .radius(9.0)
        .center()
        .fill(Color::TRANSPARENT)
        .hover(text.alpha(0.08))
        .jelly()
        .label(&model.stop_label)
        .help(&model.stop_label)
        .disabled(state.hud.stopping)
        .on_press(|s: &mut State| s.hud.stop(&s.host))
        .child(icon("X", 15.0, secondary));
    let mut body = col()
        .key("continuous-paste-hud")
        .w_full()
        .h_full()
        .radius(14.0)
        .fill(surface)
        .border(1.0, if dark { c("#444854") } else { c("#dfe1e7") })
        .child(
            el().pin(Some(0.0), Some(0.0), Some(44.0), Some(0.0))
                .window_drag(),
        )
        .child(badge)
        .child(title)
        .child(preview)
        .child(progress(model, accent, track))
        .child(close);
    if !model.complete {
        body = body.child(
            label(&model.position, 11.0, 600.0, accent)
                .w(208.0)
                .h(14.0)
                .truncate()
                .absolute(60.0, 31.0),
        );
    }
    body
}

fn progress(model: &Model, accent: Color, track: Color) -> El {
    let progress = row().absolute(60.0, 73.0).w(208.0).h(4.0).gap(5.0);
    if cfg!(target_os = "linux") && model.total > 8 {
        let fraction = model.current.min(model.total) as f32 / model.total as f32;
        return progress.fill(track).radius(2.0).child(
            el().w_frac(fraction)
                .h_full()
                .fill(accent)
                .radius(2.0)
                .progress_motion(),
        );
    }
    let count = model.total.clamp(1, 8);
    let width = (208.0 - 5.0 * (count - 1) as f32) / count as f32;
    (0..count).fold(progress, |view, index| {
        view.child(
            el().size(width, 4.0)
                .radius(2.0)
                .fill(if index < model.current { accent } else { track }),
        )
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::auxiliary::tests::{call, window};
    use serde_json::json;

    #[test]
    fn stops_the_displayed_sequence_and_clears_preview_on_hide() {
        let (mut state, received) = window("continuous-paste-hud");
        state.shown(
            json!({"model":{"title":"Paste sequence", "preview":"next", "current":1, "total":3}}),
        );
        state.event(
            "continuous-paste-changed",
            json!({"title":"Paste sequence", "preview":"following", "current":2, "total":3}),
        );
        assert_eq!(state.hud.model.current, 2);
        state.event("close-requested", Value::Null);
        state.event("close-requested", Value::Null);
        call(&received, "native_stop_continuous_paste");
        assert!(received.try_recv().is_err());
        state.hidden();
        assert!(state.hud.model.preview.is_empty());
    }
}
