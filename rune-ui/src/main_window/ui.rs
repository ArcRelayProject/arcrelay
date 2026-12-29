use super::State;
use crate::motion::{self, MotionExt};
use base64::Engine;
use rune::tok::TextStyle;
use rune::{
    Color, El, ScrollSpec, TextEdit, Tx, VectorFit, VectorScene, VectorShape, col, el, row, text,
    text_input,
};
use serde_json::Value;
use std::sync::OnceLock;

#[derive(Clone, Copy)]
pub(super) struct Theme {
    pub width: f32,
    pub height: f32,
    pub surface: Color,
    pub sidebar: Color,
    pub raised: Color,
    pub table_header: Color,
    pub selected_row: Color,
    pub sunken: Color,
    pub hover: Color,
    pub text: Color,
    pub secondary: Color,
    pub muted: Color,
    pub border: Color,
    pub strong_border: Color,
    pub accent: Color,
    pub accent_text: Color,
    pub accent_soft: Color,
    pub success: Color,
    pub danger: Color,
    pub compact: bool,
    pub narrow: bool,
    pub short: bool,
    pub sidebar_width: f32,
    pub detail_width: f32,
    pub page_padding: f32,
}

fn color(value: &str) -> Color {
    rune::hex(value).expect("valid drawing color")
}

impl Theme {
    pub fn new(dark: bool, width: f32, height: f32) -> Self {
        let compact = width <= 1240.0;
        let narrow = width <= 1040.0;
        let short = height <= 760.0;
        let sidebar_width = if width <= 920.0 { 184.0 } else { 220.0 };
        let detail_width = if narrow {
            272.0
        } else if compact {
            286.0
        } else {
            (width * 0.24).clamp(300.0, 350.0)
        };
        let page_padding = if compact { 20.0 } else { 32.0 };
        let palette = if dark {
            [
                "#1c1e24", "#15171c", "#21242b", "#181a20", "#272a32", "#f3f4f8", "#b8bbc7",
                "#9296a5", "#30333d", "#444854", "#7c82ff", "#a7aaff", "#292b52", "#52c981",
                "#ff7474",
            ]
        } else {
            [
                "#ffffff", "#f8f9fc", "#ffffff", "#f3f4f8", "#f7f7fa", "#20222a", "#636675",
                "#6a6e7c", "#e9e9ef", "#dedfe7", "#5b5ff0", "#4f53e8", "#f0f0ff", "#16814b",
                "#c53642",
            ]
        };
        let [
            surface,
            sidebar,
            raised,
            sunken,
            hover,
            text,
            secondary,
            muted,
            border,
            strong_border,
            accent,
            accent_text,
            accent_soft,
            success,
            danger,
        ] = palette.map(color);
        Self {
            width,
            height,
            table_header: if dark { color("#24272e") } else { sunken },
            selected_row: color(if dark { "#2e314a" } else { "#f1f2ff" }),
            surface,
            sidebar,
            raised,
            sunken,
            hover,
            text,
            secondary,
            muted,
            border,
            strong_border,
            accent,
            accent_text,
            accent_soft,
            success,
            danger,
            compact,
            narrow,
            short,
            sidebar_width,
            detail_width,
            page_padding,
        }
    }
}

const EN: &str = include_str!("../../../frontend/src/locales/en.json");
const CATALOGS: [(&str, &str); 7] = [
    ("en", EN),
    ("ja", include_str!("../../../frontend/src/locales/ja.json")),
    ("ko", include_str!("../../../frontend/src/locales/ko.json")),
    ("de", include_str!("../../../frontend/src/locales/de.json")),
    ("fr", include_str!("../../../frontend/src/locales/fr.json")),
    ("es", include_str!("../../../frontend/src/locales/es.json")),
    ("pt", include_str!("../../../frontend/src/locales/pt.json")),
];

fn catalog() -> &'static [(String, Value)] {
    static TRANSLATIONS: OnceLock<Vec<(String, Value)>> = OnceLock::new();
    TRANSLATIONS.get_or_init(|| {
        CATALOGS
            .into_iter()
            .map(|(language, json)| {
                (
                    language.to_owned(),
                    serde_json::from_str(json).expect("application localization catalog"),
                )
            })
            .collect()
    })
}

impl State {
    pub(super) fn tr(&self, source: &str) -> String {
        let pref = str_at(self.datum("settings"), "language");
        let language = match pref {
            "" | "system" => system_language(),
            "zhCn" => "zh",
            "jaJp" => "ja",
            "koKr" => "ko",
            "deDe" => "de",
            "frFr" => "fr",
            "esEs" => "es",
            "ptBr" => "pt",
            _ => "en",
        };
        let english = &catalog()[0].1;
        let key = if english.get(source).is_some() {
            source
        } else {
            english
                .as_object()
                .and_then(|entries| {
                    entries
                        .iter()
                        .find(|(_, value)| value.as_str() == Some(source))
                        .map(|(key, _)| key.as_str())
                })
                .unwrap_or(source)
        };
        if language == "zh" {
            return key.to_owned();
        }
        catalog()
            .iter()
            .find(|(code, _)| code == language)
            .and_then(|(_, catalog)| catalog[key].as_str())
            .or_else(|| english[key].as_str())
            .unwrap_or(source)
            .to_owned()
    }
}

fn system_language() -> &'static str {
    static LANGUAGE: OnceLock<String> = OnceLock::new();
    LANGUAGE.get_or_init(|| {
        sys_locale::get_locale()
            .unwrap_or_default()
            .split(['_', '-', '.'])
            .next()
            .unwrap_or("en")
            .to_owned()
    })
}

pub(super) fn str_at<'a>(value: &'a Value, key: &str) -> &'a str {
    value[key].as_str().unwrap_or("")
}

pub(super) fn flag(value: &Value, key: &str) -> bool {
    value[key].as_bool().unwrap_or(false)
}

pub(super) fn list(value: &Value) -> &[Value] {
    value.as_array().map_or(&[], Vec::as_slice)
}

pub(super) fn id(value: &Value) -> String {
    str_at(value, "id").to_owned()
}

pub(super) fn num(value: &Value, key: &str) -> u64 {
    value[key].as_u64().unwrap_or_default()
}

pub(super) fn compact(value: &Value) -> String {
    match value {
        Value::Null => "—".to_owned(),
        Value::String(s) => s.clone(),
        _ => value.to_string(),
    }
}

pub(super) fn bytes(size: u64) -> String {
    for (unit, scale) in [
        ("TB", 1_u64 << 40),
        ("GB", 1 << 30),
        ("MB", 1 << 20),
        ("KB", 1 << 10),
    ] {
        if size >= scale {
            return format!("{:.1} {unit}", size as f64 / scale as f64);
        }
    }
    format!("{size} B")
}

pub(super) fn time(value: &Value, key: &str) -> String {
    let millis = value[key].as_i64().unwrap_or(0);
    chrono::DateTime::from_timestamp_millis(millis)
        .filter(|_| millis > 0)
        .map(|time| {
            time.with_timezone(&chrono::Local)
                .format("%Y-%m-%d %H:%M")
                .to_string()
        })
        .unwrap_or_else(|| "—".to_owned())
}

pub(super) fn label_text(label: impl Into<String>, size: f32, weight: f32, color: Color) -> El {
    text(label.into())
        .font(TextStyle::new(size, weight))
        .color(color)
}

pub(super) fn heading(t: Theme, label: impl Into<String>, size: f32) -> El {
    text(label.into())
        .font(TextStyle::new(size, 700.0).tracking(-0.035 * size))
        .color(t.text)
        .role("heading")
        .level(if size >= 24.0 { 1 } else { 2 })
}

pub(super) fn copy(t: Theme, label: impl Into<String>) -> El {
    label_text(label, 13.0, 400.0, t.secondary).wrap()
}

pub(super) fn strong(t: Theme, label: impl Into<String>) -> El {
    label_text(label, 14.0, 650.0, t.text)
}

pub(super) fn icon(name: &str, size: f32, color: Color, filled: bool) -> El {
    let mut scene = VectorScene::new(256.0, 256.0);
    for path in super::icons::paths(name, filled) {
        scene = scene.shape(VectorShape::svg(path).fill_color(color));
    }
    el().size(size, size)
        .shape(scene.sample_shape_in([size, size], 0.0, VectorFit::Contain))
}

pub(super) fn logo(size: f32) -> El {
    thread_local! {
        static LOGO: rune::Pixels = {
            let image = image::load_from_memory(crate::product_icon(include_bytes!("../../../icons/128x128.png")))
                .expect("desktop icon is valid PNG").into_rgba8();
            rune::Pixels::from_rgba(image.width(),image.height(),image.into_raw())
        };
    }
    LOGO.with(|pixels| {
        el().size(size, size)
            .pixels_fit(pixels, rune::SurfaceFit::Fit)
    })
}

pub(super) fn data_image(url: &str, size: [f32; 2]) -> Option<El> {
    let (prefix, encoded) = url.split_once(',')?;
    if !prefix.starts_with("data:image/")
        || !prefix.ends_with(";base64")
        || encoded.len() > 8_000_000
    {
        return None;
    }
    let data = base64::engine::general_purpose::STANDARD
        .decode(encoded)
        .ok()?;
    let mut reader = image::ImageReader::new(std::io::Cursor::new(data))
        .with_guessed_format()
        .ok()?;
    let mut limits = image::Limits::default();
    limits.max_image_width = Some(4096);
    limits.max_image_height = Some(4096);
    limits.max_alloc = Some(64 * 1024 * 1024);
    reader.limits(limits);
    let image = reader.decode().ok()?.into_rgba8();
    let pixels = rune::Pixels::from_rgba(image.width(), image.height(), image.into_raw());
    Some(
        el().size(size[0], size[1])
            .pixels_fit(&pixels, rune::SurfaceFit::Fit),
    )
}

pub(super) fn svg_icon(source: &str, tint: Color, size: f32) -> Option<El> {
    let normalized = source.to_ascii_lowercase();
    if source.len() > 16 * 1024
        || !normalized.trim_start().starts_with("<svg")
        || [
            "<!doctype",
            "<!entity",
            "href=",
            "url(",
            "<image",
            "<style",
            "<script",
            "foreignobject",
        ]
        .iter()
        .any(|token| normalized.contains(token))
    {
        return None;
    }
    thread_local! {
        static ICONS:rune::ImageCache=rune::ImageCache::new(std::sync::Arc::new(||{}));
    }
    let source = source.replace("currentColor", &tint.hex());
    ICONS.with(|cache| {
        let bytes: std::sync::Arc<[u8]> = source.into_bytes().into();
        let image = cache.load_scaled(bytes, size, 2.0);
        image.wait().ok()?;
        Some(
            el().size(size, size)
                .pixels_fit(image.pixels(), rune::SurfaceFit::Fit),
        )
    })
}

// Only the marker moves between rows. Keep text, hit targets and scroll geometry fixed.
pub(super) fn selection_rail(t: Theme, selected: bool, name: &'static str) -> El {
    let rail = el().absolute(0.0, 0.0);
    if selected {
        rail.key(name)
            .w(3.0)
            .h_full()
            .radius(1.5)
            .fill(t.accent)
            .matched(name)
            .matched_in_place()
            .matched_motion(rune::Spring::new(0.22, 0.08))
    } else {
        rail
    }
}

pub(super) fn line(t: Theme) -> El {
    el().w_full().h(1.0).fill(t.border)
}

pub(super) fn dot(color: Color) -> El {
    el().size(8.0, 8.0).radius(4.0).fill(color)
}

pub(super) fn chip(t: Theme, label: impl Into<String>) -> El {
    row()
        .h(22.0)
        .center_y()
        .px(7.0)
        .radius(6.0)
        .fill(t.accent_soft)
        .child(label_text(label, 11.0, 650.0, t.accent_text))
}

#[derive(Clone, Copy)]
pub(super) enum Button {
    Primary,
    Secondary,
    Outline,
    Quiet,
    Danger,
}

fn button_base(t: Theme, label: String, kind: Button, symbol: Option<&str>) -> El {
    let (background, foreground, border, hover) = match kind {
        Button::Primary => {
            let fill = if t.surface == Color::WHITE {
                t.accent_text
            } else {
                color("#5559dc")
            };
            (fill, Color::WHITE, fill, fill.mix(Color::BLACK, 0.08))
        }
        Button::Secondary => (t.raised, t.secondary, t.strong_border, t.hover),
        Button::Outline => (t.raised, t.accent_text, t.accent, t.accent_soft),
        Button::Quiet => (Color::TRANSPARENT, t.secondary, Color::TRANSPARENT, t.hover),
        Button::Danger => (
            t.danger.alpha(0.06),
            t.danger,
            t.danger.alpha(0.32),
            t.danger.alpha(0.13),
        ),
    };
    let mut item = row()
        .center_y()
        .justify_center()
        .gap(6.0)
        .h(37.0)
        .px(11.0)
        .radius(9.0)
        .fill(background)
        .border(1.0, border)
        .hover(hover)
        .press(Color::BLACK.alpha(0.065))
        .jelly()
        .focus_ring(1.5, 2., t.accent)
        .focus_border(t.accent)
        .role("button")
        .label(label.clone());
    if matches!(kind, Button::Primary) {
        item = item
            .gradient(Color::WHITE.alpha(0.065), Color::TRANSPARENT)
            .shadow(2., 5., background.alpha(0.16));
    }
    if let Some(symbol) = symbol {
        item = item.child(icon(symbol, 17.0, foreground, symbol == "Play"));
    }
    if !label.is_empty() {
        item = item.child(label_text(label, 14.0, 610.0, foreground));
    }
    item
}

pub(super) fn button(
    t: Theme,
    label: impl Into<String>,
    kind: Button,
    handler: impl Fn(&mut State) + 'static,
) -> El {
    button_base(t, label.into(), kind, None).on_press(handler)
}

pub(super) fn button_icon(
    t: Theme,
    label: impl Into<String>,
    kind: Button,
    symbol: &str,
    handler: impl Fn(&mut State) + 'static,
) -> El {
    button_base(t, label.into(), kind, Some(symbol)).on_press(handler)
}

pub(super) fn icon_button(
    t: Theme,
    label: impl Into<String>,
    symbol: &str,
    handler: impl Fn(&mut State) + 'static,
) -> El {
    button_base(t, String::new(), Button::Quiet, Some(symbol))
        .label(label.into())
        .on_press(handler)
}

pub(super) fn button_tx(
    t: Theme,
    label: impl Into<String>,
    kind: Button,
    handler: impl Fn(&mut State, &mut Tx) + 'static,
) -> El {
    button_base(t, label.into(), kind, None).on_press(handler)
}

pub(super) fn field(
    s: &State,
    t: Theme,
    key: &'static str,
    placeholder: impl Into<String>,
    multiline: bool,
) -> El {
    let empty = TextEdit::new("");
    let placeholder = placeholder.into();
    let field = text_input(
        s.fields.get(key).unwrap_or(&empty),
        TextStyle::new(14.0, 400.0),
    )
    .key(key)
    .label(placeholder.clone())
    .placeholder(placeholder, t.muted)
    .color(t.text)
    .min_w(0.0)
    .px(11.0)
    .radius(9.0)
    .fill(t.raised)
    .border(1.0, t.strong_border)
    .focus_border(t.accent)
    .hover_border(t.accent.mix(t.strong_border, 0.72))
    .on_edit(rune::edit_access(move |s: &mut State| {
        s.fields
            .entry(key.to_owned())
            .or_insert_with(|| TextEdit::new(""))
    }));
    if multiline {
        field.h(108.0).py(7.0).wrap()
    } else {
        field.single_line().align_y(rune::Align::Center).h(37.0)
    }
}

pub(super) fn search(s: &State, t: Theme, key: &'static str, label: &str) -> El {
    row()
        .gap(8.0)
        .center_y()
        .h(40.0)
        .px(10.0)
        .radius(9.0)
        .border(1.0, t.strong_border)
        .focus_within_ring(1.5, 0., t.accent)
        .child(icon("MagnifyingGlass", 19.0, t.muted, false))
        .child(
            field(s, t, key, s.tr(label), false)
                .grow(1.0)
                .px(0.0)
                .border(0.0, t.border),
        )
        .child(
            row()
                .h(23.0)
                .center_y()
                .px(6.0)
                .radius(5.0)
                .fill(t.sunken)
                .border(1.0, t.border)
                .child(label_text(
                    if cfg!(target_os = "macos") {
                        "⌘ K"
                    } else {
                        "Ctrl K"
                    },
                    11.0,
                    400.0,
                    t.secondary,
                )),
        )
}

pub(super) fn segment(
    t: Theme,
    label: impl Into<String>,
    active: bool,
    handler: impl Fn(&mut State) + 'static,
) -> El {
    let label = label.into();
    col()
        .radius(8.0)
        .px(11.0)
        .py(8.0)
        .fill(if active {
            t.accent_soft
        } else {
            Color::TRANSPARENT
        })
        .tint_motion()
        .hover(if active {
            t.accent.alpha(0.04)
        } else {
            t.hover
        })
        .focus_ring(1.5, 2., t.accent)
        .jelly()
        .role("button")
        .label(label.clone())
        .on_press(handler)
        .child(label_text(
            label,
            13.0,
            if active { 650.0 } else { 500.0 },
            if active { t.accent_text } else { t.secondary },
        ))
}

pub(super) fn switch(
    t: Theme,
    label: impl Into<String>,
    value: bool,
    handler: impl Fn(&mut State) + 'static,
) -> El {
    let track = if value {
        t.accent
    } else if t.surface == Color::WHITE {
        color("#b8b9c0")
    } else {
        t.strong_border
    };
    row()
        .size(44.0, 24.0)
        .center_y()
        .px(2.0)
        .radius(12.0)
        .fill(track)
        .tint_motion()
        .jelly()
        .hover(Color::BLACK.alpha(0.045))
        .focus_ring(1.5, 2., t.accent)
        .role("switch")
        .checked(value)
        .label(label.into())
        .on_press(handler)
        .child(motion::liquid_thumb(value))
}

pub(super) fn toggle_row(
    t: Theme,
    label: impl Into<String>,
    description: impl Into<String>,
    value: bool,
    handler: impl Fn(&mut State) + 'static,
) -> El {
    let label = label.into();
    item_row(
        t,
        label.clone(),
        description,
        switch(t, label, value, handler),
    )
}

pub(super) fn item_row(
    t: Theme,
    label: impl Into<String>,
    description: impl Into<String>,
    control: El,
) -> El {
    let description = description.into();
    let mut col = col()
        .gap(4.0)
        .grow(1.0)
        .min_w(0.0)
        .child(strong(t, label).wrap());
    if !description.is_empty() {
        col = col.child(copy(t, description));
    }
    row()
        .w_full()
        .center_y()
        .gap(14.0)
        .px(15.0)
        .py(12.0)
        .min_h(48.0)
        .child(col)
        .child(control)
}

pub(super) fn panel_shadow(t: Theme) -> rune::Shadow {
    let alpha = if t.surface == color("#ffffff") {
        0.045
    } else {
        0.16
    };
    rune::Shadow {
        y: 10.0,
        blur: 28.0,
        color: color("#232637").alpha(alpha),
        ..Default::default()
    }
}

pub(super) fn card(t: Theme) -> El {
    col()
        .w_full()
        .radius(14.0)
        .border(1.0, t.border)
        .fill(t.raised)
}

pub(super) fn section(t: Theme, title: impl Into<String>, body: El) -> El {
    col()
        .w_full()
        .gap(10.0)
        .child(heading(t, title, 16.0))
        .child(body)
}

pub(super) fn header(
    t: Theme,
    title: impl Into<String>,
    description: impl Into<String>,
    controls: El,
) -> El {
    let description = description.into();
    let mut info = col().grow(1.0).min_w(0.0).gap(5.0).child(heading(
        t,
        title,
        if t.short { 25.0 } else { 28.0 },
    ));
    if !description.is_empty() {
        info = info.child(copy(t, description));
    }
    row()
        .w_full()
        .center_y()
        .gap(14.0)
        .child(info)
        .child(controls)
}

pub(super) fn scroller(content: El) -> El {
    col()
        .w_full()
        .min_h(0.0)
        .scroll(ScrollSpec::default())
        .child(content)
}

pub(super) fn empty(
    t: Theme,
    symbol: &str,
    title: impl Into<String>,
    description: impl Into<String>,
) -> El {
    col()
        .w_full()
        .items_center()
        .justify_center()
        .gap(9.0)
        .py(24.0)
        .px(10.0)
        .min_h(130.0)
        .child(
            el().size(44., 44.)
                .radius(14.)
                .center()
                .fill(t.accent_soft)
                .child(icon(symbol, 25., t.accent_text, false))
                .sheet_in(),
        )
        .child(strong(t, title))
        .child(copy(t, description))
}

pub(super) fn detail(
    t: Theme,
    title: impl Into<String>,
    close_label: impl Into<String>,
    content: El,
    footer: El,
    close: impl Fn(&mut State) + 'static,
) -> El {
    col()
        .fold_in()
        .w(t.detail_width)
        .h_full()
        .min_h(0.0)
        .fill(t.raised)
        .child(
            row()
                .w_full()
                .h(if t.short { 58.0 } else { 64.0 })
                .px(18.0)
                .center_y()
                .gap(8.0)
                .fill(t.surface)
                .child(strong(t, title).grow(1.0).min_w(0.0))
                .child(icon_button(t, close_label, "X", close)),
        )
        .child(line(t))
        .child(
            scroller(
                col()
                    .padding(if t.short { 12.0 } else { 16.0 })
                    .w_full()
                    .child(content),
            )
            .grow(1.0),
        )
        .child(footer)
}

pub(super) fn modal(
    t: Theme,
    title: impl Into<String>,
    body: El,
    dismiss: impl Fn(&mut State) + 'static,
) -> El {
    let title = title.into();
    col()
        .key(format!("main-window-dialog-{title}"))
        .transition(rune::Transition::none())
        .absolute(0.0, 0.0)
        .w_full()
        .h_full()
        .fill(color("#1c1e25").alpha(0.34))
        .items_center()
        .justify_center()
        .child(
            col()
                .sheet_in()
                .shadow(16., 46., Color::BLACK.alpha(0.16))
                .w(572.0)
                .max_w(760.0)
                .max_h(610.0)
                .min_h(0.0)
                .radius(18.0)
                .padding(22.0)
                .border(1.0, t.strong_border)
                .fill(t.raised)
                .gap(14.0)
                .role("dialog")
                .label(title.clone())
                .modal_trap()
                .child(
                    row()
                        .w_full()
                        .center_y()
                        .gap(8.0)
                        .child(heading(t, title, 22.0).min_w(0.0).grow(1.0))
                        .child(icon_button(t, "Close", "X", dismiss)),
                )
                .child(scroller(body).shrink()),
        )
}

pub(super) fn drawer(
    t: Theme,
    title: impl Into<String>,
    body: El,
    dismiss: impl Fn(&mut State) + 'static,
) -> El {
    let title = title.into();
    row()
        .key("main-drawer")
        .transition(rune::Transition::none())
        .absolute(0.0, 0.0)
        .w_full()
        .h_full()
        .justify_end()
        .fill(color("#1c1e25").alpha(0.34))
        .child(
            col()
                .fold_in()
                .shadow(0., 28., Color::BLACK.alpha(0.13))
                .w(420.0)
                .h_full()
                .modal_trap()
                .role("dialog")
                .label(title.clone())
                .fill(t.raised)
                .child(
                    row()
                        .h(70.0)
                        .px(24.0)
                        .center_y()
                        .gap(8.0)
                        .child(heading(t, title, 20.0).grow(1.0))
                        .child(icon_button(t, "Close", "X", dismiss)),
                )
                .child(line(t))
                .child(scroller(col().w_full().padding(24.0).child(body)).grow(1.0)),
        )
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum Feedback {
    Info,
    Success(u64),
    Error,
}

pub(super) fn toast(t: Theme, message: &str, kind: Feedback, close: &str) -> El {
    let (color, mark) = match kind {
        Feedback::Info => (t.accent_text, icon("Info", 19., t.accent_text, false)),
        Feedback::Error => (t.danger, icon("WarningCircle", 19., t.danger, false)),
        Feedback::Success(id) => (
            t.success,
            motion::sparkle(icon("CheckCircle", 19., t.success, false), 19., t.success)
                .key(format!("toast-success-{id}"))
                .transition(rune::Transition::none()),
        ),
    };
    let width = (t.width - t.sidebar_width - 2.0 * t.page_padding).clamp(0.0, 480.0);
    row()
        .key("main-toast")
        .sheet_in()
        .role(if kind == Feedback::Error {
            "alert"
        } else {
            "status"
        })
        .absolute((t.width + t.sidebar_width - width) * 0.5, 46.0)
        .w(width)
        .min_h(52.0)
        .px(14.0)
        .py(5.0)
        .center_y()
        .gap(12.0)
        .radius(12.0)
        .shadow(6., 22., Color::BLACK.alpha(0.15))
        .border(1.0, t.strong_border)
        .fill(t.raised)
        .child(
            row()
                .size(30., 30.)
                .shrink_by(0.)
                .radius(15.)
                .fill(color.alpha(0.1))
                .center_y()
                .justify_center()
                .child(mark),
        )
        .child(
            label_text(message, 14., 500., t.text)
                .wrap()
                .selectable(true)
                .min_w(0.)
                .grow(1.0),
        )
        .child(
            icon_button(t, close, "X", |s| s.toast = None)
                .key("main-toast-close")
                .shrink_by(0.),
        )
}
