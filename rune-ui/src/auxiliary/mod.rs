mod editor;
mod gaze;
mod hud;
mod icons;
mod image_editor;
mod permission;
#[cfg(all(test, feature = "headless"))]
mod reference;
mod tray;

use std::sync::OnceLock;

use rune::{Color, Cx, El, KeyEvent, Pixels, SurfaceFit, TextStyle, Tx, el, row, text};
use serde_json::Value;

use crate::Host;
use crate::motion::MotionExt;
use icons::icon;

pub(crate) const EDITOR_BAR_HEIGHT: f32 = 52.0;

#[derive(Default)]
pub struct State {
    pub label: String,
    pub host: Host,
    settings: Settings,
    editor: editor::Editor,
    gaze: gaze::Gaze,
    hud: hud::Hud,
    permission: permission::Permission,
    tray: tray::Tray,
    system_dark: bool,
    visible: bool,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Window {
    Editor,
    Gaze,
    PasteHud,
    Permission,
    Tray,
    Unknown,
}

impl State {
    fn window(&self) -> Window {
        match self.label.as_str() {
            "permission-guide" => Window::Permission,
            "continuous-paste-hud" => Window::PasteHud,
            "tray-transfer" => Window::Tray,
            label if label.starts_with("clipboard-editor-") => Window::Editor,
            label if label.starts_with("gaze-calibration-") => Window::Gaze,
            _ => Window::Unknown,
        }
    }

    pub fn shown(&mut self, payload: Value) {
        self.visible = true;
        let window = self.window();
        if matches!(window, Window::Editor | Window::Permission | Window::Tray) {
            self.host.call("settings", "get_app_settings", Value::Null);
        }
        match window {
            Window::Editor if payload["resume"] != true => self.editor.load(&self.host),
            Window::Editor => self.editor.resume(&self.host),
            Window::Gaze => self.gaze.shown(&self.label, payload),
            Window::PasteHud => self.hud.update(payload),
            Window::Permission => self.permission.shown(&self.host),
            Window::Tray => self.tray.shown(&self.host),
            Window::Unknown => {}
        }
    }

    pub fn hidden(&mut self) {
        self.visible = false;
        match self.window() {
            Window::Editor => self.editor.hidden(),
            Window::PasteHud => self.hud.hidden(),
            _ => {}
        }
    }

    pub fn event(&mut self, name: &str, payload: Value) -> bool {
        match name {
            "native-theme" => {
                if let Some(dark) = payload.as_bool().or_else(|| payload["dark"].as_bool()) {
                    self.system_dark = dark;
                    self.editor.set_dark(self.settings.dark(dark), &self.host);
                }
            }
            "app-settings-changed" => {
                self.settings.update(&payload);
                self.editor
                    .set_dark(self.settings.dark(self.system_dark), &self.host);
            }
            "native-resize" if self.window() == Window::Editor => {
                self.editor.resize(&payload, &self.host)
            }
            "tick" if self.visible => {
                match self.window() {
                    Window::Editor => self.editor.tick(&self.host),
                    Window::Gaze => self.gaze.tick(&self.host),
                    Window::Permission => self.permission.tick(&self.host),
                    _ => {}
                }
                // These timers only issue commands. Responses update the view.
                return false;
            }
            "continuous-paste-changed" if self.window() == Window::PasteHud => {
                self.hud.update(payload)
            }
            "close-requested" => match self.window() {
                Window::Editor => self.editor.request_close(&self.host),
                Window::Gaze => self.gaze.cancel(&self.host),
                Window::PasteHud => self.hud.stop(&self.host),
                Window::Permission => self.permission.close(&self.host),
                Window::Tray => self.tray.hide(&self.host),
                _ => self.host.hide(),
            },
            _ => match self.window() {
                Window::Gaze => self.gaze.event(name, payload),
                Window::Tray => return self.tray.event(name, payload, &self.host),
                _ => return false,
            },
        }
        true
    }

    pub(crate) fn reply_changed(&mut self, tag: String, result: Result<Value, String>) -> bool {
        let changed = match tag.as_str() {
            "editor-access" => self.editor.access_locked != result.is_err(),
            "tray-size" | "tray-hover" => false,
            _ => true,
        };
        self.reply(tag, result);
        self.visible && changed
    }

    pub fn reply(&mut self, tag: String, result: Result<Value, String>) {
        if tag == "settings" {
            if let Ok(settings) = result {
                self.settings.update(&settings);
                self.editor
                    .set_dark(self.settings.dark(self.system_dark), &self.host);
            }
            return;
        }
        match self.window() {
            Window::Editor => self.editor.reply(tag, result, &self.host),
            Window::Gaze if tag == "gaze-cancel" && result.is_ok() => self.host.hide(),
            Window::PasteHud if tag == "hud-stop" => self.hud.stopped(),
            Window::Permission => self.permission.reply(&tag, result, &self.host),
            Window::Tray => self.tray.reply(&tag, result, &self.host),
            _ => {}
        }
    }

    pub fn rendered(&mut self, tag: String, result: Result<crate::Preview, String>) {
        if self.window() == Window::Editor {
            self.editor.painted(tag, result, &self.host);
        }
    }

    pub fn key(&mut self, ev: &KeyEvent, tx: &mut Tx) -> bool {
        match self.window() {
            Window::Editor => self.editor.key(ev, tx, &self.host),
            Window::Gaze if ev.key == rune::Key::Escape => {
                self.gaze.cancel(&self.host);
                true
            }
            Window::Permission if ev.key == rune::Key::Escape => {
                self.permission.close(&self.host);
                true
            }
            Window::Tray if ev.key == rune::Key::Escape => {
                self.tray.hide(&self.host);
                true
            }
            _ => false,
        }
    }
}

pub fn view(s: &State, cx: &mut Cx<State>) -> El {
    let dark = s.settings.dark(cx.system_dark());
    match s.window() {
        Window::Editor => editor::view(s, Palette::new(dark), cx),
        Window::Gaze => gaze::view(s, cx),
        Window::PasteHud => hud::view(s, cx.system_dark()),
        Window::Permission => permission::view(s, cx.system_dark()),
        Window::Tray => tray::view(s, Palette::new(dark)),
        Window::Unknown => el().w_full().h_full(),
    }
}

struct Settings {
    revision: i64,
    language: String,
    theme: String,
}

impl Default for Settings {
    fn default() -> Self {
        Self {
            revision: -1,
            language: "system".into(),
            theme: "system".into(),
        }
    }
}

impl Settings {
    fn update(&mut self, value: &Value) {
        let revision = value["revision"].as_i64().unwrap_or(self.revision);
        if revision < self.revision {
            return;
        }
        self.revision = revision;
        if let Some(language) = value["language"].as_str() {
            self.language = language.into();
        }
        if let Some(theme) = value["theme"].as_str() {
            self.theme = theme.into();
        }
    }

    fn dark(&self, system_dark: bool) -> bool {
        self.theme == "dark" || (self.theme == "system" && system_dark)
    }

    fn tr(&self, source: &str) -> String {
        let system_locale;
        let locale = if self.language == "system" {
            system_locale = sys_locale::get_locale().unwrap_or_default();
            system_locale.as_str()
        } else {
            &self.language
        };
        let dictionary = match locale.get(..2) {
            Some("zh") => return source.into(),
            Some("ja") => {
                JA.get_or_init(|| dictionary(include_str!("../../../frontend/src/locales/ja.json")))
            }
            Some("ko") => {
                KO.get_or_init(|| dictionary(include_str!("../../../frontend/src/locales/ko.json")))
            }
            Some("de") => {
                DE.get_or_init(|| dictionary(include_str!("../../../frontend/src/locales/de.json")))
            }
            Some("fr") => {
                FR.get_or_init(|| dictionary(include_str!("../../../frontend/src/locales/fr.json")))
            }
            Some("es") => {
                ES.get_or_init(|| dictionary(include_str!("../../../frontend/src/locales/es.json")))
            }
            Some("pt") => {
                PT.get_or_init(|| dictionary(include_str!("../../../frontend/src/locales/pt.json")))
            }
            _ => {
                EN.get_or_init(|| dictionary(include_str!("../../../frontend/src/locales/en.json")))
            }
        };
        dictionary
            .get(source)
            .and_then(Value::as_str)
            .unwrap_or(source)
            .to_owned()
    }
}

static EN: OnceLock<Value> = OnceLock::new();
static JA: OnceLock<Value> = OnceLock::new();
static KO: OnceLock<Value> = OnceLock::new();
static DE: OnceLock<Value> = OnceLock::new();
static FR: OnceLock<Value> = OnceLock::new();
static ES: OnceLock<Value> = OnceLock::new();
static PT: OnceLock<Value> = OnceLock::new();

fn dictionary(json: &str) -> Value {
    serde_json::from_str(json).expect("bundled desktop translations are valid JSON")
}

pub(crate) fn c(hex: &str) -> Color {
    rune::hex(hex).expect("valid desktop color")
}

#[derive(Clone, Copy)]
struct Palette {
    dark: bool,
    text: Color,
    secondary: Color,
    muted: Color,
    surface: Color,
    soft: Color,
    sunken: Color,
    hover: Color,
    selected: Color,
    border: Color,
    strong_border: Color,
    accent: Color,
    accent_soft: Color,
    success: Color,
    warning: Color,
    warning_soft: Color,
    danger: Color,
    danger_soft: Color,
    backdrop: Color,
}

impl Palette {
    fn new(dark: bool) -> Self {
        let choose = |light, dark_color| c(if dark { dark_color } else { light });
        Self {
            dark,
            text: choose("#20222a", "#f3f4f8"),
            secondary: choose("#636675", "#b8bbc7"),
            muted: choose("#6a6e7c", "#9296a5"),
            surface: choose("#ffffff", "#1c1e24"),
            soft: choose("#f8f9fc", "#15171c"),
            sunken: choose("#f3f4f8", "#181a20"),
            hover: choose("#f7f7fa", "#272a32"),
            selected: choose("#f1f2ff", "#2c2f4b"),
            border: choose("#e9e9ef", "#30333d"),
            strong_border: choose("#dedfe7", "#444854"),
            accent: choose("#5b5ff0", "#7c82ff"),
            accent_soft: choose("#f0f0ff", "#292b52"),
            success: choose("#16814b", "#52c981"),
            warning: choose("#a96800", "#f0b868"),
            warning_soft: choose("#fff8e8", "#352b20"),
            danger: choose("#c53642", "#ff7474"),
            danger_soft: choose("#fff1f2", "#38242b"),
            backdrop: choose("#1c1e37", "#08090c").alpha(if dark { 0.62 } else { 0.34 }),
        }
    }
}

pub(crate) fn label(value: impl Into<String>, size: f32, weight: f32, color: Color) -> El {
    text(value.into())
        .font(TextStyle::new(size, weight))
        .color(color)
}

#[derive(Clone, Copy)]
enum ButtonStyle {
    Primary,
    Secondary,
    Quiet,
    Danger,
}

fn button(
    caption: impl Into<String>,
    style: ButtonStyle,
    enabled: bool,
    p: Palette,
    action: impl Fn(&mut State) + 'static,
) -> El {
    let caption = caption.into();
    let (fill, hover, border, color) = match style {
        ButtonStyle::Primary => (p.accent, c("#4f53e8"), Color::TRANSPARENT, Color::WHITE),
        ButtonStyle::Secondary => (p.surface, p.hover, p.strong_border, p.text),
        ButtonStyle::Quiet => (Color::TRANSPARENT, p.hover, Color::TRANSPARENT, p.secondary),
        ButtonStyle::Danger => (p.danger_soft, p.hover, Color::TRANSPARENT, p.danger),
    };
    let base = row()
        .h(35.0)
        .px(11.0)
        .center()
        .radius(8.0)
        .fill(fill)
        .border(1.0, border)
        .child(label(caption.clone(), 12.0, 650.0, color))
        .label(caption);
    if enabled {
        base.hover(hover).jelly().on_press(action).focusable(true)
    } else {
        base.disabled(true).opacity(0.48)
    }
}

fn toolbar_button(
    caption: &str,
    symbol: &str,
    symbol_size: f32,
    enabled: bool,
    p: Palette,
    action: impl Fn(&mut State) + 'static,
) -> El {
    let mut control = row().h(30.0).gap(7.0).center().radius(7.0);
    if !symbol.is_empty() {
        control = control.child(icon(symbol, symbol_size, p.secondary));
    }
    control = if caption.is_empty() {
        control.w(30.0)
    } else {
        control
            .px(10.0)
            .label(caption)
            .child(label(caption, 12.0, 400.0, p.secondary))
    };
    if enabled {
        control
            .hover(p.hover)
            .jelly()
            .focusable(true)
            .on_press(action)
    } else {
        control.disabled(true).opacity(0.45)
    }
}

fn picker(
    p: Palette,
    key: &'static str,
    names: &'static [&'static str],
    selected: usize,
    enabled: bool,
    pick: impl Fn(&mut State, usize) + Copy + 'static,
) -> El {
    let caption = names.get(selected).copied().unwrap_or_default();
    let control = button(
        format!("{caption}  ⌄"),
        ButtonStyle::Secondary,
        enabled,
        p,
        |_| {},
    )
    .key(key);
    if enabled {
        control.on_press(move |state: &mut State, tx: &mut Tx| {
            if !rune::popup_menu_supported() {
                pick(state, (selected + 1) % names.len());
                return;
            }
            let items = names
                .iter()
                .enumerate()
                .map(|(index, name)| (index.to_string(), *name));
            tx.popup_menu(
                rune::PopupMenu::picker(items, &selected.to_string()),
                key,
                move |state: &mut State, choice, _| {
                    if let Some(index) = choice
                        .and_then(|id| id.parse::<usize>().ok())
                        .filter(|index| *index < names.len())
                    {
                        pick(state, index);
                    }
                },
            );
        })
    } else {
        control
    }
}

fn from_rgba(img: image::RgbaImage) -> Pixels {
    Pixels::from_rgba(img.width(), img.height(), img.into_raw())
}

fn png(bytes: &[u8]) -> Pixels {
    from_rgba(
        image::load_from_memory_with_format(bytes, image::ImageFormat::Png)
            .expect("bundled desktop asset is valid PNG")
            .into_rgba8(),
    )
}

fn asset(
    bytes: &'static [u8],
    cache: &'static std::thread::LocalKey<std::cell::OnceCell<Pixels>>,
) -> Pixels {
    cache.with(|storage| storage.get_or_init(|| png(bytes)).clone())
}

thread_local! {
    static APP_ICON: std::cell::OnceCell<Pixels> = const { std::cell::OnceCell::new() };
    static GUIDE_ICON: std::cell::OnceCell<Pixels> = const { std::cell::OnceCell::new() };
    static MONITOR: std::cell::OnceCell<Pixels> = const { std::cell::OnceCell::new() };
}

fn app_icon(size: f32) -> El {
    el().size(size, size).shrink_by(0.0).pixels_fit(
        &asset(
            crate::product_icon(include_bytes!("../../../icons/128x128.png")),
            &APP_ICON,
        ),
        SurfaceFit::Fit,
    )
}

pub(crate) fn guide_icon(size: f32) -> El {
    el().size(size, size).shrink_by(0.0).pixels_fit(
        &asset(
            crate::product_icon(include_bytes!("../../../icons/icon-macos-1024.png")),
            &GUIDE_ICON,
        ),
        SurfaceFit::Fit,
    )
}

fn monitor() -> El {
    el().w_full().h(130.0).pixels_fit(
        &asset(
            include_bytes!(
                "../../../frontend/src/assets/illustrations/gaze-calibration-monitor.png"
            ),
            &MONITOR,
        ),
        SurfaceFit::Fit,
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::protocol::Request;
    use serde_json::json;
    use std::sync::mpsc::{self, Receiver};

    pub(super) fn window(label: &str) -> (State, Receiver<Request>) {
        let (requests, received) = mpsc::channel();
        (
            State {
                label: label.into(),
                host: Host {
                    label: label.into(),
                    requests: Some(requests),
                    ..Host::default()
                },
                ..State::default()
            },
            received,
        )
    }

    pub(super) fn call(received: &Receiver<Request>, expected: &str) -> Value {
        for next in received.try_iter() {
            if let Request::Call { command, args, .. } = next
                && command == expected
            {
                return args;
            }
        }
        panic!("missing command {expected}");
    }

    #[test]
    fn editor_access_timer_checks_permissions_but_only_transitions_redraw() {
        let (mut s, requests) = window("clipboard-editor-1");
        s.visible = true;
        assert!(!s.event("tick", Value::Null));
        call(&requests, "clipboard_editor_access");
        assert!(!s.event("tick", Value::Null));
        assert!(requests.try_recv().is_err());
        assert!(!s.reply_changed("editor-access".into(), Ok(Value::Null)));
        assert!(s.reply_changed("editor-access".into(), Err("locked".into())));
        assert!(!s.reply_changed("editor-access".into(), Err("locked".into())));
        assert!(s.reply_changed("editor-access".into(), Ok(Value::Null)));
    }

    #[test]
    fn permission_guide_closes_after_permission_is_granted() {
        let (mut state, received) = window("permission-guide");
        state.shown(Value::Null);
        call(&received, "permission_guide_ready");
        call(&received, "get_application_bundle_path");
        call(&received, "refresh_input_permission");
        state.reply("permission-refresh".into(), Ok(json!("Granted")));
        state.event("tick", Value::Null);
        assert!(received.try_recv().is_err());
        state.permission.test_elapse_success();
        state.event("tick", Value::Null);
        call(&received, "close_input_permission_guide");
    }

    #[test]
    fn gaze_close_cancels_the_current_calibration_session() {
        let (mut state, received) = window("gaze-calibration-2");
        state.shown(Value::Null);
        state.event("gaze-calibration-flow", json!({
            "sessionId":"session-4", "sourceDeviceId":"sender-2", "screenIndex":2, "stage":"paused"
        }));
        state.event("close-requested", Value::Null);
        assert_eq!(
            call(&received, "request_gaze_calibration_cancel"),
            json!({"sessionId":"session-4", "sourceDeviceId":"sender-2"})
        );
    }
}
