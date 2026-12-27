use super::{
    Action, Completion, Filter, Item, Kind, LIST_KEY, MenuPage, SEARCH_KEY, ScrollRequest, State,
    TimelineRequest, code_like, collection_view, icons::icon, toggle,
};
use crate::motion::MotionExt;
use chrono::{Local, TimeZone};
use rune::{
    Color, Cx, El, Key, ScrollSpec, SurfaceFit, TextEdit, TextStyle, Tx, col, el, row, text,
    text_input,
};
use serde_json::json;
use std::time::{Duration, Instant};

const UI_FONT: rune::Family = if cfg!(target_os = "macos") {
    rune::Family::Named(".SF NS")
} else if cfg!(target_os = "windows") {
    rune::Family::Named("Segoe UI, Microsoft YaHei UI")
} else {
    rune::Family::Named("Noto Sans, Noto Sans CJK SC")
};
const MONO_FONT: rune::Family = if cfg!(target_os = "macos") {
    rune::Family::Named("Menlo")
} else if cfg!(target_os = "windows") {
    rune::Family::Named("Consolas")
} else {
    rune::Family::Named("Liberation Mono")
};

#[derive(Clone, Copy)]
pub(super) struct Palette {
    pub text: Color,
    pub secondary: Color,
    pub muted: Color,
    pub accent: Color,
    pub accent_strong: Color,
    pub accent_soft: Color,
    pub border: Color,
    pub strong_border: Color,
    pub surface: Color,
    pub raised: Color,
    pub soft: Color,
    pub sunken: Color,
    pub hover: Color,
    pub danger: Color,
    pub danger_soft: Color,
    pub overlay: Color,
    pub dark: bool,
}

impl Palette {
    fn new(dark: bool) -> Self {
        let pick = |light, dark_color| color(if dark { dark_color } else { light });
        Self {
            text: pick("#24262d", "#f3f4f8"),
            secondary: pick("#636675", "#b8bbc7"),
            muted: pick("#6a6e7c", "#9296a5"),
            accent: pick("#5b5ff0", "#7c82ff"),
            accent_strong: pick("#4f53e8", "#a7aaff"),
            accent_soft: pick("#f0f0ff", "#292b52"),
            border: pick("#e8e9f0", "#30333d"),
            strong_border: pick("#dedfe7", "#444854"),
            surface: pick("#ffffff", "#1c1e24"),
            raised: pick("#ffffff", "#21242b"),
            soft: pick("#f8f9fc", "#181a20"),
            sunken: pick("#f7f7fa", "#15171c"),
            hover: pick("#f2f2f7", "#292c34"),
            danger: pick("#c53642", "#ff7474"),
            danger_soft: pick("#fff2f2", "#38242b"),
            overlay: pick("#f7f7fa", "#15171c").alpha(0.68),
            dark,
        }
    }
}

pub(super) fn color(hex: &str) -> Color {
    rune::hex(hex).unwrap_or(Color::TRANSPARENT)
}

pub(super) fn label(value: impl Into<String>, size: f32, weight: f32, ink: Color) -> El {
    text(value.into())
        .font(TextStyle::new(size, weight).family(UI_FONT))
        .color(ink)
}

pub(super) fn button(
    p: Palette,
    caption: impl Into<String>,
    primary: bool,
    enabled: bool,
    action: impl Fn(&mut State) + 'static,
) -> El {
    let caption = caption.into();
    let element = row()
        .min_w(74.0)
        .h(36.0)
        .px(14.0)
        .center()
        .radius(9.0)
        .fill(if primary { p.accent } else { p.raised })
        .border(1.0, if primary { p.accent } else { p.strong_border })
        .hover(if primary { p.accent_strong } else { p.hover })
        .label(caption.clone())
        .child(label(
            caption,
            13.0,
            550.0,
            if primary { Color::WHITE } else { p.text },
        ))
        .on_press(action);
    element
        .jelly()
        .disabled(!enabled)
        .opacity(if enabled { 1.0 } else { 0.48 })
}

pub(super) fn icon_button(
    p: Palette,
    name: &'static str,
    caption: impl Into<String>,
    size: f32,
    glyph: f32,
    action: impl Fn(&mut State) + 'static,
) -> El {
    icon_control(p, name, caption, size, glyph, false).on_press(action)
}

fn icon_control(
    p: Palette,
    name: &'static str,
    caption: impl Into<String>,
    size: f32,
    glyph: f32,
    active: bool,
) -> El {
    let caption = caption.into();
    el().size(size, size)
        .center()
        .radius(9.0)
        .label(caption.clone())
        .help(caption)
        .fill(if active {
            p.accent_soft
        } else {
            Color::TRANSPARENT
        })
        .hover(p.hover)
        .child(icon(
            name,
            glyph,
            if active { p.accent_strong } else { p.secondary },
        ))
}

pub(super) fn field(
    s: &State,
    p: Palette,
    key: impl Into<String>,
    value: &str,
    placeholder: &str,
    on_change: impl Fn(&mut State, String) + 'static,
) -> El {
    edit_field(s, p, key, value, placeholder, false, on_change)
        .single_line()
        .align_y(rune::Align::Center)
}

pub(super) fn edit_field(
    s: &State,
    p: Palette,
    key: impl Into<String>,
    value: &str,
    placeholder: &str,
    secure: bool,
    on_change: impl Fn(&mut State, String) + 'static,
) -> El {
    let key = key.into();
    let is_search = key == SEARCH_KEY;
    let initial = value.to_owned();
    let default = if secure {
        TextEdit::new(value).secure()
    } else {
        TextEdit::new(value)
    };
    let shown = s.inputs.get(&key).unwrap_or(&default);
    let edit_key = key.clone();
    let change_key = key.clone();
    let mount_key = key.clone();
    let mount_text = initial.clone();
    text_input(shown, TextStyle::new(14.0, 400.0).family(UI_FONT))
        .key(key)
        .w_full()
        .min_w(0.0)
        .color(p.text)
        .placeholder(placeholder, p.muted)
        .caret(p.text, p.accent.alpha(0.25))
        .on_mount(move |state: &mut State, _| {
            let edit = state
                .inputs
                .entry(mount_key.clone())
                .or_insert_with(|| TextEdit::new(&mount_text));
            if edit.is_secure() != secure {
                edit.set_secure(secure);
            }
        })
        .on_focus_change(move |state: &mut State, focused, _| state.input_focus(is_search, focused))
        .on_edit(move |state: &mut State| {
            let edit = state
                .inputs
                .entry(edit_key.clone())
                .or_insert_with(|| TextEdit::new(&initial));
            if edit.is_secure() != secure {
                edit.set_secure(secure);
            }
            edit
        })
        .on_input_change(move |state: &mut State, tx| {
            if let Some(edit) = state.inputs.get(&change_key) {
                let value = edit.text.clone();
                on_change(state, value);
                if is_search && state.search_due.is_some() {
                    tx.wake_after_key(super::SEARCH_WAKE, super::SEARCH_DEBOUNCE);
                }
            }
        })
}

pub fn view(s: &State, cx: &mut Cx<State>) -> El {
    let env = cx.env();
    let dark =
        s.theme == "dark" || ((s.theme == "system" || s.theme.is_empty()) && env.system_dark);
    let p = Palette::new(dark);
    cx.focus_ring(2.0, 2.0, p.accent.alpha(0.38));
    cx.press_cursor(rune::Cursor::Pointer);
    let overlay = (s.preview.is_some() && s.in_panel())
        || s.labeling.is_some()
        || s.editing_html.is_some()
        || s.pending_delete;
    let theatre = s.collection.capture.is_some()
        || s.collection.draft.is_some()
        || s.collection.templates.is_some()
        || s.collection.sync;
    let chrome = if theatre {
        collection_view::view(s, p)
    } else {
        let main = col()
            .transition(rune::Transition::none())
            .w_full()
            .h_full()
            .child(header(s, p))
            .child(filters(s, p))
            .child(navigation(s, p));
        if s.filter == Filter::Collections {
            main.child(collection_view::view(s, p))
        } else {
            main.child(history(s, p, env)).child(footer(s, p))
        }
    };
    let (window_width, window_height) = cx.window_size();
    let root_border = if dark {
        Color::WHITE.alpha(0.12)
    } else {
        color("#151823").alpha(0.12)
    };
    let mut root = col()
        .key("clipboard-root")
        .w_full()
        .h_full()
        .radius(14.0)
        .border(1.0, root_border)
        .fill(p.surface)
        .clip_rounded(14.0)
        .border_layout()
        .child(
            el().key(format!(
                "clipboard-layout-{}-{}-{}-{}",
                window_width as u32,
                window_height as u32,
                env.scale.to_bits(),
                env.system_dark
            ))
            .absolute(0.0, 0.0)
            .size(0.0, 0.0)
            .on_mount(move |s: &mut State, _| {
                if window_width > 0.0 && window_height > 168.0 {
                    s.viewport_changed(
                        window_width - 2.0,
                        window_height - 168.0,
                        env.scale,
                        env.system_dark,
                    );
                }
            }),
        )
        .on_key_preview(|s: &mut State, ev, tx| {
            if s.menu.is_some() {
                return s.key(ev, tx);
            }
            let space = ev.key == Key::Text(" ".into());
            let empty_search = s.search.is_empty() && tx.focused() == Some(SEARCH_KEY);
            if ev.mods.is_empty()
                && ((space && empty_search)
                    || (s.preview.is_some()
                        && (space || matches!(ev.key, Key::Up | Key::Down | Key::Escape))))
            {
                return s.key(ev, tx);
            }
            false
        })
        .child(if overlay || s.menu.is_some() {
            chrome.inert()
        } else {
            chrome
        });
    if s.focus_search_pending && !theatre {
        root = root.child(
            el().key(format!("clipboard-focus-request-{}", s.focus_epoch))
                .size(0.0, 0.0)
                .on_mount(|s: &mut State, tx| {
                    s.focus_search_pending = false;
                    tx.focus_when_shown(SEARCH_KEY, false);
                }),
        );
    }
    if s.label_menu && !theatre && s.filter != Filter::Collections {
        root = root.child(label_dropdown(s, p));
    }
    if !s.multi.is_empty() && !theatre && s.filter != Filter::Collections {
        root = root.child(multi_tools(s, p)).child(selection_status(s, p));
    }
    if !s.notice.is_empty() {
        root = root.child(
            row()
                .key("clipboard-notice")
                .sheet_in()
                .pin(Some(14.0), None, Some(14.0), Some(60.0))
                .center()
                .child(
                    row()
                        .h(38.0)
                        .px(16.0)
                        .center_y()
                        .gap(8.0)
                        .radius(10.0)
                        .fill(p.text)
                        .child(icon("check", 18.0, p.surface))
                        .child(label(&s.notice, 13.0, 550.0, p.surface)),
                ),
        );
    }
    if s.drag_busy() || !s.drag_error.is_empty() {
        let caption = if !s.drag_error.is_empty() {
            s.drag_error.as_str()
        } else if s.drag.as_ref().is_some_and(|drag| drag.token.is_some()) {
            s.tr("正在拖放…", "Dragging…")
        } else {
            s.tr("正在准备拖放…", "Preparing drag…")
        };
        root = root.child(
            row()
                .pin(Some(14.0), None, Some(14.0), Some(58.0))
                .padding(9.0)
                .center_y()
                .radius(8.0)
                .fill(p.raised)
                .border(1.0, p.strong_border)
                .child(label(caption, 12.0, 400.0, p.text).grow(1.0).wrap())
                .child(icon_button(
                    p,
                    "close",
                    s.tr("关闭", "Close"),
                    25.0,
                    15.0,
                    |s| s.drag_error.clear(),
                )),
        );
    }
    if let Some(preview) = &s.preview {
        if s.in_panel() {
            root = root.child(preview_dialog(s, p, preview, None));
        } else {
            root = root.child(
                el().key(format!("preview-anchor-{}", preview.item.id))
                    .absolute(0., 0.)
                    .size(0., 0.)
                    .on_mount(State::show_side),
            );
        }
    }
    if s.labeling.is_some() {
        root = root.child(label_dialog(s, p));
    }
    if let Some(id) = s.editing_html {
        root = root.child(dialog(p, col().w(390.0).max_w((s.list_width() - 48.0).max(260.0)).padding(22.0).gap(14.0)
            .child(label(s.tr("编辑纯文本副本？", "Edit a Plain Text Copy?"), 17.0, 650.0, p.text))
            .child(label(s.tr("富文本样式、链接格式和嵌入图片不会保留。保存将新增一条纯文本记录，原记录仍会保留。",
                "Rich styling, link formatting, and embedded images will be lost. Saving creates a plain text record and keeps the original."),
                14.0, 400.0, p.secondary).w_full().wrap())
            .child(row().w_full().justify_end().gap(9.0)
                .child(button(p, s.tr("取消", "Cancel"), false, true, |s| s.editing_html = None))
                .child(button(p, s.tr("编辑纯文本副本", "Edit Plain Text Copy"), true, true, move |s| s.edit(id, true)))),
            |s| s.editing_html = None));
    }
    if s.pending_delete {
        let caption = if s.tr("zh", "en") == "zh" {
            format!("删除 {} 项？", s.multi.len())
        } else {
            format!("Delete {} items?", s.multi.len())
        };
        root = root.child(dialog(
            p,
            col()
                .w(360.0)
                .max_w((s.list_width() - 48.0).max(240.0))
                .padding(22.0)
                .gap(18.0)
                .child(label(caption, 17.0, 650.0, p.text))
                .child(
                    row()
                        .justify_end()
                        .gap(9.0)
                        .child(button(p, s.tr("取消", "Cancel"), false, true, |s| {
                            s.pending_delete = false
                        }))
                        .child(button(
                            p,
                            s.tr("删除所选", "Delete Selected"),
                            true,
                            true,
                            State::delete_selected,
                        )),
                ),
            |s| s.pending_delete = false,
        ));
    }
    if s.menu.is_some() {
        root = root.child(context_menu(s, p));
    }
    root
}

fn header(s: &State, p: Palette) -> El {
    let pin = icon_control(
        p,
        if s.pinned { "pin-fill" } else { "pin" },
        s.tr(
            if s.pinned {
                "取消锁定窗口"
            } else {
                "锁定窗口"
            },
            if s.pinned {
                "Unpin Window"
            } else {
                "Pin Window"
            },
        ),
        34.0,
        18.0,
        s.pinned,
    )
    .jelly()
    .tint_motion()
    .on_press(State::toggle_pinned);
    row()
        .key("clipboard-header")
        .w_full()
        .h(60.0)
        .center_y()
        .gap(6.0)
        .px(12.0)
        .border_sides([0.0, 0.0, 1.0, 0.0], p.border)
        .window_drag_only()
        .child(pin)
        .child(
            row()
                .grow(1.0)
                .min_w(0.0)
                .h(38.0)
                .px(10.0)
                .center_y()
                .gap(4.0)
                .radius(10.0)
                .fill(p.raised)
                .box_shadow(rune::Shadow {
                    spread: 3.0,
                    color: p.accent.alpha(if s.keyboard_search { 0.08 } else { 0.0 }),
                    ..Default::default()
                })
                .border(
                    1.0,
                    if s.keyboard_search {
                        p.accent.alpha(0.55)
                    } else {
                        p.strong_border
                    },
                )
                .child(
                    field(
                        s,
                        p,
                        SEARCH_KEY,
                        &s.search,
                        s.tr("输入开始搜索…", "Type to search…"),
                        State::query,
                    )
                    .grow(1.0)
                    .h(24.0)
                    .px(2.0)
                    .label(s.tr("搜索", "Search"))
                    .on_input_key(|s: &mut State, ev, tx| s.key(ev, tx)),
                )
                .child(label(
                    if cfg!(target_os = "macos") {
                        "⌘F"
                    } else {
                        "Ctrl+F"
                    },
                    11.0,
                    400.0,
                    p.muted,
                )),
        )
        .child(
            icon_control(p, "search", s.tr("搜索", "Search"), 34.0, 20.0, false)
                .fill(p.soft)
                .jelly()
                .border(1.0, p.border)
                .on_press(|s: &mut State, tx: &mut Tx| {
                    s.focus_search(Some(tx), false);
                }),
        )
        .child(el().size(30.0, 34.0).center().child(brand()))
}

fn brand() -> El {
    thread_local! {
        static BRAND: std::cell::OnceCell<rune::Pixels> = const { std::cell::OnceCell::new() };
    }
    BRAND.with(|brand| {
        let image = brand.get_or_init(|| {
            let image = image::load_from_memory(include_bytes!("../../../icons/128x128.png"))
                .expect("bundled ArcRelay logo is valid PNG")
                .into_rgba8();
            rune::Pixels::from_rgba(image.width(), image.height(), image.into_raw())
        });
        el().size(23.0, 23.0)
            .pixels_fit(image, SurfaceFit::Fit)
            .label("ArcRelay")
    })
}

fn filters(s: &State, p: Palette) -> El {
    let group = [
        (Filter::All, "refresh", s.tr("最近", "Recents"), 19.0),
        (Filter::Text, "text", s.tr("文本", "Text"), 20.0),
        (Filter::Image, "image", s.tr("图片", "Images"), 20.0),
        (Filter::Files, "files", s.tr("文件", "Files"), 19.0),
        (
            Filter::Collections,
            "collection",
            s.tr("集合", "Collections"),
            20.0,
        ),
        (
            Filter::Favorites,
            "favorite",
            s.tr("收藏", "Favorites"),
            20.0,
        ),
    ];
    const SLOT: f32 = 40.0;
    const INSET: f32 = 3.0;
    let index = group
        .iter()
        .position(|entry| entry.0 == s.filter)
        .unwrap_or_default();
    // Only the highlight stretches. The six hit targets stay put while it travels.
    let choices = row()
        .role("tablist")
        .center_y()
        .padding(INSET)
        .radius(12.0)
        .border(1.0, p.border)
        .fill(p.raised)
        .child(
            el().key("clipboard-filter-highlight")
                .absolute(INSET + SLOT * index as f32, INSET)
                .size(SLOT, SLOT)
                .radius(9.0)
                .fill(p.accent_soft)
                .border(1.0, p.accent.alpha(0.48))
                .lead(rune::Spring::new(0.19, 0.0), rune::Spring::new(0.25, 0.0))
                .a11y_hidden(),
        )
        .children(group.into_iter().map(|(filter, symbol, caption, size)| {
            let active = s.filter == filter;
            icon_control(p, symbol, caption, SLOT, size, active)
                .key(format!("clipboard-filter-{symbol}"))
                .role("tab")
                .checked(active)
                .fill(Color::TRANSPARENT)
                .hover(if active { Color::TRANSPARENT } else { p.hover })
                .jelly()
                .on_press(move |s: &mut State| s.set_filter(filter))
        }));
    let mut bar = row()
        .w_full()
        .h(60.0)
        .center_y()
        .px(10.0)
        .gap(8.0)
        .fill(p.soft)
        .border_sides([0.0, 0.0, 1.0, 0.0], p.border)
        .child(choices)
        .child(el().grow(1.0));
    if s.filter != Filter::Collections {
        let active = s.label.is_some();
        let name = s
            .labels
            .iter()
            .find(|label| Some(&label.id) == s.label.as_ref())
            .map_or(s.tr("全部标签", "All Labels"), |label| {
                label.name.as_str()
            });
        let narrow = s.list_width() <= 460.0;
        let tag_color = if active || s.label_menu {
            p.accent_strong
        } else {
            p.secondary
        };
        let mut tags = row()
            .w(if narrow { 132.0 } else { 168.0 })
            .h(44.0)
            .pl(12.0)
            .pr(9.0)
            .gap(8.0)
            .center_y()
            .radius(12.0)
            .fill(if active || s.label_menu {
                p.accent_soft
            } else {
                p.raised
            })
            .border(
                1.0,
                if active || s.label_menu {
                    p.accent.alpha(0.45)
                } else {
                    p.strong_border
                },
            )
            .hover(p.hover)
            .tint_motion()
            .jelly()
            .label(s.tr("更多标签", "More Labels"))
            .child(icon(
                if active { "label-fill" } else { "label" },
                18.0,
                tag_color,
            ))
            .child(
                label(name, 13.0, 600.0, tag_color)
                    .grow(1.0)
                    .min_w(0.0)
                    .max_lines(1),
            )
            .child(
                icon("down", 13.0, tag_color)
                    .rotate(if s.label_menu {
                        std::f32::consts::PI
                    } else {
                        0.0
                    })
                    .rotate_motion(rune::Spring::new(0.21, 0.08)),
            );
        if !narrow && !s.labels.is_empty() {
            tags = tags.child(
                row()
                    .size(24.0, 24.0)
                    .center()
                    .radius(12.0)
                    .fill(p.accent_soft)
                    .child(label(
                        s.labels.len().to_string(),
                        11.0,
                        700.0,
                        p.accent_strong,
                    )),
            );
        }
        bar = bar.child(el().size(1.0, 32.0).fill(p.strong_border)).child(
            tags.on_press(|s: &mut State, tx: &mut Tx| {
                s.open_label_menu(true);
                if s.label_menu {
                    tx.focus_when_shown("clipboard-label-search", true);
                }
            })
            .on_hover_change(|s: &mut State, hovered, _| {
                if hovered {
                    s.open_label_menu(false);
                } else if !s.label_menu_pinned {
                    s.label_menu_close = Some(Instant::now() + Duration::from_millis(220));
                }
            }),
        );
    }
    bar
}

fn navigation(s: &State, p: Palette) -> El {
    let mut bar = col().w_full();
    if let Some(nearby) = &s.nearby {
        let timestamp = nearby.anchor.sort_at_ms;
        let time = time_label(s, timestamp, true);
        let title = if s.tr("zh", "en") == "zh" {
            format!("{time} 附近")
        } else {
            format!("Near {time}")
        };
        let detail = if nearby.sort == "createdAt" {
            s.tr(
                "按首次记录时间 · 全部类型与标签",
                "First recorded · All types and labels",
            )
        } else {
            s.tr(
                "按最近使用时间 · 全部类型与标签",
                "Last used · All types and labels",
            )
        };
        let mut line = row()
            .w_full()
            .padding(8.0)
            .gap(9.0)
            .center_y()
            .fill(p.soft)
            .child(button(
                p,
                s.tr("返回搜索", "Back to Search"),
                false,
                true,
                State::return_to_search,
            ))
            .child(
                col()
                    .grow(1.0)
                    .gap(3.0)
                    .child(label(title, 12.0, 650.0, p.text))
                    .child(label(detail, 11.0, 400.0, p.muted)),
            );
        if nearby.updated {
            line = line.child(button(
                p,
                s.tr("历史有更新", "History Updated"),
                false,
                !s.loading,
                |s| s.load_timeline(TimelineRequest::Refresh, None),
            ));
        }
        bar = bar.child(line);
    }
    if !s.paste_error.is_empty() && s.preview.is_none() && s.labeling.is_none() {
        bar = bar.child(
            row()
                .w_full()
                .padding(8.0)
                .gap(8.0)
                .center_y()
                .fill(p.danger_soft)
                .child(
                    label(&s.paste_error, 12.0, 400.0, p.danger)
                        .grow(1.0)
                        .wrap(),
                )
                .child(icon_button(
                    p,
                    "close",
                    s.tr("关闭提示", "Dismiss"),
                    27.0,
                    15.0,
                    |s| s.paste_error.clear(),
                )),
        );
    }
    if s.loading && s.pending_snapshot.is_some() {
        bar = bar.child(
            label(
                s.tr("正在定位附近记录…", "Locating nearby records…"),
                12.0,
                400.0,
                p.secondary,
            )
            .padding(8.0),
        );
    }
    bar
}

fn history(s: &State, p: Palette, env: rune::Env) -> El {
    let layout = s.layout();
    let viewport = s.list_height();
    let quick = layout.quick(s.scroll, viewport);
    let mut contents = col().w_full().px(10.0).pt(8.0).pb(12.0).gap(8.0);
    let mut view = col()
        .key(LIST_KEY)
        .transition(rune::Transition::none())
        .on_layout_tx(|s: &mut State, [_, y, _, _], _| {
            s.side.list_y = y;
            s.follow_side();
        })
        .w_full()
        .grow(1.0)
        .min_h(0.0)
        .fill(p.sunken)
        .label(s.tr("剪贴板记录", "Clipboard Records"))
        .scroll(ScrollSpec::default())
        .on_scroll_offset_state(move |s: &mut State, pos, tx| {
            let resized =
                s.viewport_changed(pos.viewport[0], pos.viewport[1], env.scale, env.system_dark);
            if !s.scrolled(pos.offset[1]) && !resized {
                tx.live_only();
            }
        });
    if s.error.is_empty() && layout.len() != 0 {
        // Keep the selected row mounted for keyboard focus and scroll-to-key.
        let range = layout.mounted(s.scroll, viewport);
        let selected = s.selected.and_then(|id| layout.index(id));
        let before = selected.filter(|i| *i < range.start);
        let after = selected.filter(|i| *i >= range.end);
        let spacer = |start, end| {
            el().key(format!("clipboard-unmounted-{}", layout.item(s, start).id))
                .w_full()
                .h(layout.top(end) - layout.top(start) - 8.)
        };
        let mut next = 0;
        for i in before.into_iter().chain(range).chain(after) {
            if i > next {
                contents = contents.child(spacer(next, i));
            }
            let rank = quick.contains(&i).then(|| i - quick.start + 1);
            contents = contents.child(history_row(s, p, layout.item(s, i), rank));
            next = i + 1;
        }
        if next < layout.len() {
            contents = contents.child(spacer(next, layout.len()));
        }
    } else {
        let text = if !s.error.is_empty() {
            s.error.as_str()
        } else if s.loading {
            s.tr("正在读取剪贴板…", "Loading clipboard…")
        } else {
            s.tr("没有找到剪贴板记录", "No clipboard records found")
        };
        let selected_label = s
            .labels
            .iter()
            .find(|label| Some(&label.id) == s.label.as_ref());
        let mut state = col().w_full().min_h(220.0).center().gap(9.0);
        if let Some(filter) = selected_label
            .filter(|_| !s.loading && s.search.trim().is_empty() && s.error.is_empty())
        {
            state = state
                .child(
                    el().size(54.0, 54.0)
                        .radius(16.0)
                        .center()
                        .fill(p.accent_soft)
                        .child(icon("label", 30.0, color(&filter.color))),
                )
                .child(label(
                    if s.tr("zh", "en") == "zh" {
                        format!("“{}”标签下暂无内容", filter.name)
                    } else {
                        format!("No records tagged “{}”", filter.name)
                    },
                    14.0,
                    650.0,
                    p.text,
                ))
                .child(
                    label(
                        s.tr(
                            "可以切换其他标签，或返回查看全部剪贴板记录。",
                            "Choose a different label or return to all clipboard records.",
                        ),
                        12.0,
                        400.0,
                        p.secondary,
                    )
                    .max_w(330.0)
                    .wrap(),
                )
                .child(button(
                    p,
                    s.tr("清除标签筛选", "Clear Label Filter"),
                    false,
                    true,
                    |s| s.filter_label(None),
                ));
        } else {
            state = state.child(
                label(
                    text,
                    13.0,
                    400.0,
                    if s.error.is_empty() {
                        p.muted
                    } else {
                        p.danger
                    },
                )
                .wrap(),
            );
        }
        contents = contents.child(state);
    }
    if s.loading && !s.items.is_empty() && s.nearby.is_some() {
        contents = contents.child(
            label(
                s.tr("正在读取附近记录…", "Loading nearby records…"),
                12.0,
                400.0,
                p.muted,
            )
            .padding(8.0),
        );
    }
    if let Some(request) = s.scroll_request {
        let epoch = s.scroll_epoch;
        contents = contents.child(
            el().key(format!("clipboard-scroll-request-{epoch}"))
                .h(0.0)
                .on_mount(move |s: &mut State, tx| {
                    if s.scroll_epoch != epoch {
                        return;
                    }
                    s.scroll_request = None;
                    match request {
                        ScrollRequest::Offset(offset) => tx.scroll_to_y(LIST_KEY, offset),
                        ScrollRequest::Reveal(id) => {
                            tx.scroll_into_view_in(LIST_KEY, format!("clipboard-row-{id}"))
                        }
                        ScrollRequest::Center(id) => {
                            tx.scroll_center_in_instant(LIST_KEY, format!("clipboard-row-{id}"))
                        }
                        ScrollRequest::Page(page) => tx.scroll_page(LIST_KEY, page),
                    }
                }),
        );
    }
    view = view.child(contents);
    view
}

fn history_row(s: &State, p: Palette, item: &Item, rank: Option<usize>) -> El {
    let id = item.id;
    let selected = s.selected == Some(id);
    let selected_order = s.multi.iter().position(|current| *current == id);
    let multi = !s.multi.is_empty();
    let content_height = s.row_height(item) - 44.0;
    let border = if selected || selected_order.is_some() {
        p.accent.alpha(0.83)
    } else {
        p.border
    };
    let mut content = row()
        .w_full()
        .h(content_height)
        .min_w(0.0)
        .clip_soft(0.0)
        .fill(if selected_order.is_some() {
            p.accent_soft
        } else {
            p.raised
        });
    if multi {
        content = content.child(col().w(32.0).pt(8.0).items_center().child(
            if let Some(index) = selected_order {
                el().size(24.0, 24.0)
                    .radius(12.0)
                    .fill(p.accent)
                    .center()
                    .child(label((index + 1).to_string(), 11.0, 750.0, Color::WHITE))
            } else {
                icon("empty", 22.0, p.muted)
            },
        ));
    }
    content = content.child(row_content(s, p, item, content_height));
    let meta_fill = if selected_order.is_some() {
        p.accent_soft
    } else if selected {
        if p.dark {
            color("#212338")
        } else {
            color("#f4f4fe")
        }
    } else {
        p.soft
    };
    let mut meta = row()
        .w_full()
        .h(34.0)
        .px(10.0)
        .center_y()
        .gap(8.0)
        .fill(meta_fill)
        .border_sides([1.0, 0.0, 0.0, 0.0], p.border);
    if multi {
        meta = meta.child(el().w(28.0));
    } else {
        meta = meta.child(
            el().size(24.0, 22.0)
                .radius(6.0)
                .center()
                .fill(if rank.is_some() { p.sunken } else { meta_fill })
                .child(label(
                    rank.map(|n| n.to_string()).unwrap_or_default(),
                    12.0,
                    400.0,
                    p.secondary,
                )),
        );
    }
    if s.timeline_target == Some(id) {
        meta = meta.child(chip(
            s.tr("定位记录", "Located Record"),
            p.accent_strong,
            p.accent_soft,
        ));
    }
    meta = meta.child(
        label(
            item.source_app
                .as_deref()
                .unwrap_or_else(|| s.tr("此电脑", "This Computer")),
            13.0,
            520.0,
            p.text,
        )
        .max_w(155.0)
        .max_lines(1)
        .min_w(0.0),
    );
    if s.origins.contains_key(&id) {
        meta = meta.child(chip(
            s.tr("已编辑", "Edited"),
            p.accent_strong,
            p.accent_soft,
        ));
    }
    if !multi && item.kind != Kind::Files {
        meta = meta.child(
            icon_button(p, "edit", s.tr("编辑", "Edit"), 21.0, 15.0, move |s| {
                s.edit(id, false)
            })
            .disabled(!item.available),
        );
    }
    if let Some(device) = &item.source_device_name {
        meta = meta.child(
            el().size(20.0, 20.0)
                .radius(6.0)
                .center()
                .fill(p.accent_soft)
                .help(device.clone())
                .child(icon("device", 15.0, p.accent_strong)),
        );
    }
    if s.app_pin_ids.contains(&id) {
        meta = meta.child(icon("pin", 15.0, p.accent));
    }
    if item.favorite {
        meta = meta.child(icon("favorite", 14.0, p.accent));
    }
    for tag in item.labels.iter().take(2) {
        meta = meta.child(chip(
            &tag.name,
            color(&tag.color),
            color(&tag.color).alpha(0.11),
        ));
    }
    if item.labels.len() > 2 {
        meta = meta.child(chip(
            format!("+{}", item.labels.len() - 2),
            p.muted,
            p.sunken,
        ));
    }
    meta = meta
        .child(el().grow(1.0))
        .child(label(size_label(s, item), 11.0, 400.0, p.muted))
        .child(label(
            time_label(s, item_timestamp(s, item), s.nearby.is_some()),
            11.0,
            400.0,
            p.muted,
        ));
    let name = item.source_app.as_deref().unwrap_or("Clipboard");
    let card = drag_handle(
        col()
            .key(format!("clipboard-row-{id}"))
            .w_full()
            .h(content_height + 36.0)
            .radius(10.0)
            .clip_rounded(10.0)
            .border(1.0, border)
            .border_layout()
            .fill(p.raised)
            .hover_border(if selected { border } else { p.strong_border })
            .opacity(if item.available { 1.0 } else { 0.55 })
            .label(format!(
                "{name}, {}",
                s.tr("双击插入", "double click to insert")
            ))
            .focusable(true)
            .control_click_presses()
            .on_press(move |s: &mut State, tx: &mut Tx| {
                let mods = tx.mods();
                s.select(id, mods.cmd || mods.ctrl);
            })
            .on_double_press(move |s: &mut State, tx: &mut Tx| {
                if !s.multi.is_empty() {
                    s.paste_selected(false);
                } else {
                    s.paste_item(
                        id,
                        if tx.mods().shift {
                            "plain_text"
                        } else {
                            "source"
                        },
                    );
                }
            })
            .on_secondary_press(move |s: &mut State, pointer, _| {
                s.open_menu(id, pointer.x, pointer.y)
            })
            .on_key(|s: &mut State, ev, tx| tx.key_on_focused() && s.key(ev, tx))
            .on_focus_change(move |s: &mut State, focus, _| {
                if focus && s.multi.is_empty() {
                    s.selected = Some(id);
                    s.search_focus(false);
                }
            })
            .child(content)
            .child(meta),
        id,
        "auto",
        false,
    );
    col()
        .key(format!("clipboard-card-{id}"))
        .w_full()
        .h(content_height + 36.0)
        .radius(10.0)
        .fill(p.raised)
        .shadow(
            if selected { 4.0 } else { 3.0 },
            if selected { 14.0 } else { 10.0 },
            p.text.alpha(if selected { 0.07 } else { 0.04 }),
        )
        .child(card)
}

fn row_content(s: &State, p: Palette, item: &Item, height: f32) -> El {
    if item.sensitive {
        return col()
            .grow(1.0)
            .h(height)
            .center()
            .gap(5.0)
            .fill(p.danger_soft)
            .child(icon("lock", 21.0, p.danger))
            .child(label(
                s.tr("敏感内容已隐藏", "Sensitive Content Hidden"),
                12.0,
                400.0,
                p.danger,
            ));
    }
    let assets = s.row_assets.get(&item.id);
    match item.kind {
        Kind::Image => {
            if let Some(image) = assets.and_then(|value| value.image.as_ref()) {
                el().grow(1.0)
                    .h(height)
                    .fill(p.soft)
                    .pixels_fit(&image.pixels, SurfaceFit::Fit)
            } else {
                let dimensions = match (item.width, item.height) {
                    (Some(w), Some(h)) => format!("{w} × {h}"),
                    _ => s.tr("图片", "Image").into(),
                };
                col()
                    .grow(1.0)
                    .h(height)
                    .center()
                    .gap(5.0)
                    .fill(p.soft)
                    .child(icon("image", 30.0, p.muted))
                    .child(label(dimensions, 12.0, 400.0, p.muted))
            }
        }
        Kind::Files if assets.is_some_and(|asset| asset.file_error) => row()
            .w_full()
            .center_y()
            .px(14.0)
            .gap(8.0)
            .child(label(
                s.tr("无法读取文件列表", "Could not read the file list"),
                12.0,
                400.0,
                p.secondary,
            ))
            .child(button(p, s.tr("重试", "Retry"), false, true, {
                let id = item.id;
                move |s| {
                    s.row_assets.remove(&id);
                    s.prefetch();
                }
            })),
        Kind::Files => files(s, p, item, assets.map_or(&[], |asset| &asset.files), false).grow(1.0),
        Kind::Html => {
            let body = if let Some(html) = s.rendered_rows.get(&item.id) {
                el().grow(1.0)
                    .h(html.height.min(70.0))
                    .pixels_fit(&html.pixels, SurfaceFit::Stretch)
            } else {
                label(&item.preview, 14.0, 400.0, p.text)
                    .wrap()
                    .max_lines(3)
            };
            row().grow(1.0).min_w(0.0).px(14.0).py(10.0).child(body)
        }
        Kind::Text if code_like(&item.preview) => row()
            .grow(1.0)
            .min_w(0.0)
            .px(14.0)
            .py(10.0)
            .fill(color("#262931"))
            .child(
                label(&item.preview, 12.0, 400.0, color("#e7e9ef"))
                    .font(TextStyle::new(12.0, 400.0).family(MONO_FONT))
                    .wrap()
                    .max_lines(3),
            ),
        Kind::Text => {
            let link = item.preview.trim().starts_with("https://")
                || item.preview.trim().starts_with("http://");
            let mut view = row().grow(1.0).min_w(0.0).px(14.0).pt(10.0).gap(8.0);
            if link {
                view = view.child(icon("link", 19.0, p.accent_strong));
            }
            view.child(
                label(
                    &item.preview,
                    14.0,
                    400.0,
                    if link { p.accent_strong } else { p.text },
                )
                .grow(1.0)
                .wrap()
                .max_lines(2),
            )
        }
    }
}

fn chip(caption: impl Into<String>, ink: Color, fill: Color) -> El {
    row()
        .h(18.0)
        .px(6.0)
        .radius(9.0)
        .center()
        .fill(fill)
        .border(1.0, ink.alpha(0.38))
        .child(label(caption, 10.0, 600.0, ink).max_w(84.0).max_lines(1))
}

fn size_label(s: &State, item: &Item) -> String {
    let bytes = item.size_bytes as f64;
    if item.kind.is_text() {
        let n = item.character_count.unwrap_or_default();
        if s.tr("zh", "en") == "zh" {
            format!("{n} 个字符")
        } else {
            format!("{n} chars")
        }
    } else if bytes < 1024.0 {
        format!("{bytes:.0} B")
    } else if bytes < 1024.0 * 1024.0 {
        format!("{:.2} KB", bytes / 1024.0)
    } else {
        format!("{:.2} MB", bytes / (1024.0 * 1024.0))
    }
}

fn item_timestamp(s: &State, item: &Item) -> i64 {
    let sort = s
        .nearby
        .as_ref()
        .map_or(s.sort.as_str(), |nearby| nearby.sort.as_str());
    if sort == "createdAt" {
        item.first_captured_at_ms
    } else {
        item.updated_at_ms
    }
}

fn time_label(s: &State, ms: i64, exact: bool) -> String {
    let Some(time) = Local.timestamp_millis_opt(ms).single() else {
        return String::new();
    };
    if exact {
        return time.format("%m/%d %H:%M").to_string();
    }
    let delta = Local::now().timestamp_millis() - ms;
    let zh = s.tr("zh", "en") == "zh";
    match delta {
        i64::MIN..=59_999 => s.tr("刚刚", "just now").into(),
        60_000..=3_599_999 if zh => format!("{}分钟前", delta / 60_000),
        60_000..=3_599_999 => format!("{} min ago", delta / 60_000),
        3_600_000..=86_399_999 if zh => format!("{}小时前", delta / 3_600_000),
        3_600_000..=86_399_999 => format!("{} hr ago", delta / 3_600_000),
        86_400_000..=172_799_999 => s.tr("昨天", "yesterday").into(),
        _ => time.format("%m/%d").to_string(),
    }
}

fn footer(s: &State, p: Palette) -> El {
    let selected = s
        .labels
        .iter()
        .find(|label| Some(&label.id) == s.label.as_ref());
    let total = s.total.unwrap_or(s.items.len() as u64);
    let caption = if s.ocr_pasting {
        s.tr("正在识别图片文字…", "Recognizing image text…")
            .to_owned()
    } else if let Some(tag) = selected {
        format!("{} · {} {}", tag.name, total, s.tr("条", "records"))
    } else if s.tr("zh", "en") == "zh" {
        format!("共 {total} 条")
    } else {
        format!("{total} records")
    };
    let mut count = row().center().gap(1.0).child(label(
        caption,
        13.0,
        620.0,
        if s.ocr_pasting {
            p.accent_strong
        } else {
            p.text
        },
    ));
    if selected.is_some() && !s.ocr_pasting {
        count = count.child(icon_button(
            p,
            "close",
            s.tr("清除标签筛选", "Clear Label Filter"),
            24.0,
            13.0,
            |s| s.filter_label(None),
        ));
    }
    row()
        .key("clipboard-footer")
        .w_full()
        .h(48.0)
        .px(10.0)
        .center_y()
        .fill(p.soft)
        .window_drag_only()
        .border_sides([1.0, 0.0, 0.0, 0.0], p.border)
        .child(el().grow(1.0))
        .child(count)
        .child(el().grow(1.0))
        .child(
            row()
                .center_y()
                .gap(6.0)
                .pin(None, None, Some(10.0), Some(7.0))
                .child(
                    icon_button(p, "refresh", s.tr("刷新", "Refresh"), 34.0, 22.0, |s| {
                        s.load(false, true)
                    })
                    .disabled(s.drag_busy()),
                )
                .child(el().size(1.0, 24.0).fill(p.strong_border))
                .child(
                    icon_button(p, "close", s.tr("隐藏", "Hide"), 34.0, 22.0, |s| {
                        s.host.hide()
                    })
                    .disabled(s.drag_busy()),
                ),
        )
}

fn files(s: &State, p: Palette, item: &Item, names: &[String], detailed: bool) -> El {
    let id = item.id;
    let title = if s.tr("zh", "en") == "zh" {
        format!("{} 个文件", item.item_count)
    } else {
        format!(
            "{} {}",
            item.item_count,
            if item.item_count == 1 {
                "file"
            } else {
                "files"
            }
        )
    };
    let mut header = row()
        .center_y()
        .gap(5.0)
        .child(label(title, 14.0, 650.0, p.text));
    if detailed {
        header = header.child(label(
            format!("· {}", size_label(s, item)),
            12.0,
            400.0,
            p.secondary,
        ));
    }
    let mut list = col()
        .w_full()
        .min_w(0.0)
        .gap(if detailed { 8.0 } else { 5.0 })
        .px(if detailed { 20.0 } else { 14.0 })
        .py(if detailed { 16.0 } else { 10.0 })
        .child(header);
    if names.is_empty() {
        let caption = if item.item_count == 0 {
            s.tr("文件列表为空", "No files")
        } else {
            s.tr("正在读取文件信息", "Reading file information…")
        };
        return list.child(label(caption, 12.0, 400.0, p.muted));
    }
    let total = if detailed {
        names.len()
    } else {
        names.len().min(2)
    };
    for name in names.iter().take(total) {
        let ext = name
            .rsplit_once('.')
            .map(|(_, extension)| extension.to_uppercase())
            .unwrap_or_default();
        let mut title = col().grow(1.0).min_w(0.0).gap(2.0).child(
            label(name, 13.0, 400.0, p.text)
                .max_lines(1)
                .help_when_truncated(name),
        );
        if detailed {
            title = title.child(label(
                if ext.is_empty() {
                    s.tr("文件", "File").to_owned()
                } else {
                    format!("{ext} {}", s.tr("文件", "File"))
                },
                12.0,
                400.0,
                p.secondary,
            ));
        }
        list = list.child(
            row()
                .w_full()
                .min_w(0.0)
                .center_y()
                .gap(9.0)
                .child(
                    el().size(
                        if detailed { 34.0 } else { 21.0 },
                        if detailed { 38.0 } else { 21.0 },
                    )
                    .radius(5.0)
                    .fill(p.accent_soft)
                    .center()
                    .child(icon(
                        "files",
                        if detailed { 24.0 } else { 16.0 },
                        p.accent_strong,
                    )),
                )
                .child(title),
        );
    }
    let more = item.item_count.saturating_sub(total as u32);
    if more > 0 && !detailed {
        list = list.child(
            label(
                format!("+{more} {}", s.tr("个文件", "files")),
                12.0,
                400.0,
                p.accent_strong,
            )
            .on_press(move |s: &mut State| s.open_preview(id)),
        );
    }
    list
}

fn multi_tools(s: &State, p: Palette) -> El {
    let (available, combined) = s.multi_availability();
    type ToolAction<'a> = (&'static str, &'a str, Color, Color, bool, fn(&mut State));
    let actions: [ToolAction<'_>; 5] = [
        (
            "insert",
            s.tr("粘贴", "Paste"),
            Color::WHITE,
            p.accent,
            available && !s.pasting,
            |s| s.paste_selected(false),
        ),
        (
            "continuous",
            s.tr("连续粘贴", "Continuous Paste"),
            p.text,
            p.hover,
            !s.pasting,
            State::continuous,
        ),
        (
            "collect",
            s.tr("保存为集合", "Save as Collection"),
            p.accent_strong,
            p.accent_soft,
            combined && s.multi.len() <= 64 && !s.pasting,
            |s| s.capture_collection(s.multi.clone(), false),
        ),
        (
            "delete",
            s.tr("删除所选", "Delete Selected"),
            p.danger,
            p.danger_soft,
            !s.pasting,
            |s| s.pending_delete = true,
        ),
        (
            "close",
            s.tr("取消选择", "Clear Selection"),
            p.text,
            p.hover,
            true,
            State::clear_selection,
        ),
    ];
    let mut tools = col()
        .key("clipboard-selection-tools")
        .sheet_in()
        .pin(None, None, Some(14.0), Some(58.0))
        .w(132.0)
        .padding(8.0)
        .gap(8.0)
        .radius(17.0)
        .backdrop_blur(16.0)
        .fill(p.raised.alpha(0.94))
        .border(1.0, p.strong_border)
        .label(s.tr("多选操作", "Selection Actions"));
    for (i, (symbol, caption, ink, fill, enabled, callback)) in actions.into_iter().enumerate() {
        if i == 3 {
            tools = tools.child(el().w_full().h(1.0).fill(p.strong_border));
        }
        tools = tools.child(
            row()
                .w_full()
                .min_h(40.0)
                .px(8.0)
                .center_y()
                .gap(8.0)
                .radius(10.0)
                .fill(fill)
                .hover(fill.alpha(0.8))
                .jelly()
                .label(caption)
                .child(icon(symbol, 21.0, ink))
                .child(label(caption, 12.0, 650.0, ink).min_w(0.0).wrap())
                .on_press(callback)
                .disabled(!enabled)
                .opacity(if enabled { 1.0 } else { 0.55 }),
        );
    }
    tools
}

fn selection_status(s: &State, p: Palette) -> El {
    let len = s.multi.len();
    let caption = if s.tr("zh", "en") == "zh" {
        format!("已选 {len} 项 · 按 1 → {len} 处理")
    } else {
        format!("{len} selected · In order 1 → {len}")
    };
    row()
        .key("clipboard-selection-count")
        .sheet_in()
        .pin(Some(14.0), None, None, Some(64.0))
        .h(30.0)
        .center_y()
        .px(11.0)
        .radius(10.0)
        .fill(p.raised)
        .border(1.0, p.accent.alpha(0.24))
        .child(label(caption, 11.0, 650.0, p.secondary))
}

fn layer() -> El {
    // Animate the panel only. A dismissed preview must leave with its backdrop.
    col()
        .pin(Some(0.0), Some(0.0), Some(0.0), Some(0.0))
        .transition(rune::Transition::none())
}

fn dialog(p: Palette, content: El, on_close: impl Fn(&mut State) + 'static) -> El {
    layer()
        .center()
        .child(
            layer()
                .backdrop_blur(3.0)
                .fill(p.overlay)
                .on_background_press(on_close),
        )
        .child(
            content
                .sheet_in()
                .fill(p.raised)
                .radius(14.0)
                .border(1.0, p.strong_border)
                .border_layout()
                .clip_rounded(14.0)
                .shadow(
                    16.0,
                    42.0,
                    color("#181b26").alpha(if p.dark { 0.42 } else { 0.20 }),
                )
                .role("dialog"),
        )
}

fn label_dropdown(s: &State, p: Palette) -> El {
    let options = s.matching_labels();
    let all = s.label_search.trim().is_empty();
    let mut list = col()
        .w_full()
        .max_h(238.0)
        .gap(3.0)
        .scroll(ScrollSpec::default());
    if all {
        list = list.child(label_option(
            s,
            p,
            s.tr("全部标签", "All Labels"),
            None,
            None,
            0,
            s.label.is_none(),
        ));
    }
    for (index, item) in options.iter().enumerate() {
        list = list.child(label_option(
            s,
            p,
            &item.name,
            Some(item.id.clone()),
            Some(color(&item.color)),
            index + usize::from(all),
            s.label.as_ref() == Some(&item.id),
        ));
    }
    if options.is_empty() {
        list = list.child(
            col()
                .w_full()
                .padding(8.0)
                .gap(5.0)
                .child(label(
                    s.tr("没有匹配的标签", "No matching labels"),
                    12.0,
                    650.0,
                    p.text,
                ))
                .child(label(
                    s.tr("输入其他名称试试", "Try another label name"),
                    11.0,
                    400.0,
                    p.muted,
                )),
        );
    }
    layer()
        .child(layer().on_background_press(|s: &mut State| {
            s.label_menu = false;
            s.label_menu_pinned = false;
        }))
        .child(
            col()
                .key("clipboard-label-dropdown")
                .sheet_in()
                .pin(None, Some(119.0), Some(10.0), None)
                .w(310.0)
                .padding(12.0)
                .gap(8.0)
                .radius(12.0)
                .fill(p.raised)
                .border(1.0, p.strong_border)
                .shadow(16.0, 42.0, p.text.alpha(0.20))
                .label(s.tr("更多标签", "More Labels"))
                .on_hover_change(|s: &mut State, hovering, _| {
                    if hovering {
                        s.label_menu_close = None;
                    } else if !s.label_menu_pinned {
                        s.label_menu_close = Some(Instant::now() + Duration::from_millis(220));
                    }
                })
                .child(label(s.tr("全部标签", "All Labels"), 13.0, 650.0, p.text))
                .child(
                    row()
                        .w_full()
                        .h(36.0)
                        .center_y()
                        .gap(7.0)
                        .px(9.0)
                        .radius(9.0)
                        .border(1.0, p.border)
                        .child(icon("search", 15.0, p.muted))
                        .child(
                            field(
                                s,
                                p,
                                "clipboard-label-search",
                                &s.label_search,
                                s.tr("搜索标签", "Search labels"),
                                |s, value| {
                                    s.label_search = value;
                                    s.active_label = 0;
                                },
                            )
                            .grow(1.0)
                            .h(24.0)
                            .on_input_key(|s: &mut State, ev, tx| s.key(ev, tx)),
                        ),
                )
                .child(list)
                .child(label(
                    s.tr(
                        "↑↓  选择     Enter  确认     Esc  关闭",
                        "↑↓  Select     Enter  Confirm     Esc  Close",
                    ),
                    10.0,
                    500.0,
                    p.muted,
                ))
                .child(button(
                    p,
                    s.tr("管理标签", "Manage Labels"),
                    false,
                    true,
                    |s| s.open_labels(None),
                )),
        )
}

fn label_option(
    s: &State,
    p: Palette,
    caption: &str,
    id: Option<String>,
    dot: Option<Color>,
    index: usize,
    selected: bool,
) -> El {
    let mut option = row()
        .key(format!("clipboard-label-option-{index}"))
        .w_full()
        .h(40.0)
        .px(8.0)
        .center_y()
        .gap(7.0)
        .radius(7.0)
        .fill(if s.active_label == index {
            p.accent_soft
        } else {
            p.raised
        })
        .hover(p.accent_soft)
        .on_hover_change(move |s: &mut State, hovering, _| {
            if hovering {
                s.active_label = index;
            }
        })
        .label(caption)
        .child(dot.map_or_else(
            || icon("label", 15.0, p.secondary),
            |dot| el().size(9.0, 9.0).radius(5.0).fill(dot),
        ))
        .child(label(caption, 12.0, 500.0, p.text).grow(1.0).max_lines(1))
        .on_press(move |s: &mut State| s.filter_label(id.clone()));
    if selected {
        option = option.child(icon("check", 14.0, p.accent_strong));
    }
    option
}

fn label_dialog(s: &State, p: Palette) -> El {
    let labels = s.labeling.as_ref().expect("label dialog is open");
    let manager = labels.item.is_none();
    let mut list = col()
        .w_full()
        .max_h(241.0)
        .gap(5.0)
        .scroll(ScrollSpec::default());
    for tag in &s.labels {
        let id = tag.id.clone();
        let remove = id.clone();
        let active = labels.selected.contains(&id);
        let mut select = row()
            .grow(1.0)
            .h(32.0)
            .center_y()
            .gap(7.0)
            .px(6.0)
            .radius(6.0);
        if !manager {
            select = select
                .child(
                    el().size(15.0, 15.0)
                        .center()
                        .radius(4.0)
                        .border(1.0, p.strong_border)
                        .fill(if active { p.accent } else { p.raised })
                        .child(icon(if active { "check" } else { "" }, 12.0, Color::WHITE)),
                )
                .on_press(move |s: &mut State| {
                    if let Some(dialog) = &mut s.labeling {
                        toggle(&mut dialog.selected, id.clone());
                    }
                });
        }
        list = list.child(
            row()
                .w_full()
                .center_y()
                .radius(7.0)
                .fill(if active { p.accent_soft } else { p.soft })
                .child(
                    select
                        .child(el().size(9.0, 9.0).radius(5.0).fill(color(&tag.color)))
                        .child(label(&tag.name, 13.0, 550.0, p.text)),
                )
                .child(icon_button(
                    p,
                    "delete",
                    s.tr("删除标签", "Delete Label"),
                    27.0,
                    14.0,
                    move |s| {
                        s.action(
                            "clipboard_delete_label",
                            json!({"labelId": remove}),
                            Completion::LabelDeleted(remove.clone()),
                        );
                    },
                )),
        );
    }
    if s.labels.is_empty() {
        list = list.child(
            col()
                .w_full()
                .h(75.0)
                .center()
                .gap(4.0)
                .fill(p.soft)
                .radius(8.0)
                .child(icon("label", 22.0, p.muted))
                .child(label(
                    s.tr("还没有标签", "No labels yet"),
                    12.0,
                    650.0,
                    p.text,
                ))
                .child(label(
                    s.tr("在下方创建第一个标签。", "Create your first label below."),
                    11.0,
                    400.0,
                    p.secondary,
                )),
        );
    }
    let mut create = col()
        .w_full()
        .padding(9.0)
        .gap(7.0)
        .radius(9.0)
        .fill(p.soft)
        .child(label(s.tr("新建标签", "New Label"), 12.0, 650.0, p.text))
        .child(
            row()
                .w_full()
                .center_y()
                .gap(7.0)
                .child(
                    row()
                        .grow(1.0)
                        .min_w(95.0)
                        .px(6.0)
                        .h(34.0)
                        .center_y()
                        .gap(4.0)
                        .radius(8.0)
                        .border(1.0, p.border)
                        .fill(p.raised)
                        .child(icon("label", 15.0, p.muted))
                        .child(
                            field(
                                s,
                                p,
                                "clipboard-new-label",
                                &labels.name,
                                s.tr("标签名称", "Label name"),
                                |s, value| {
                                    if let Some(dialog) = &mut s.labeling {
                                        dialog.name = value.chars().take(32).collect();
                                    }
                                },
                            )
                            .grow(1.0)
                            .h(25.0)
                            .on_input_key(|s: &mut State, ev, _| {
                                if ev.key == Key::Enter {
                                    s.create_label();
                                    true
                                } else {
                                    false
                                }
                            }),
                        ),
                )
                .child(
                    el().size(38.0, 36.0)
                        .center()
                        .radius(9.0)
                        .border(1.0, p.strong_border)
                        .fill(p.raised)
                        .child(el().size(27.0, 25.0).radius(6.0).fill(color(&labels.color)))
                        .label(s.tr("标签颜色", "Label Color"))
                        .on_press(|s: &mut State| {
                            if let Some(dialog) = &mut s.labeling {
                                dialog.color_picker = !dialog.color_picker;
                            }
                        }),
                )
                .child(button(
                    p,
                    s.tr("添加", "Add"),
                    true,
                    !labels.name.trim().is_empty(),
                    State::create_label,
                )),
        );
    if labels.color_picker {
        let kit = rune_kit::Kit::neutral(p.dark);
        let hues = [
            "#5B5FF0", "#3E63DD", "#2F9668", "#D28932", "#CF4560", "#7C55C7", "#687386",
        ]
        .into_iter()
        .filter_map(rune_kit::Hsv::from_hex);
        let hsv = labels
            .hsv
            .or_else(|| rune_kit::Hsv::from_hex(&labels.color))
            .unwrap_or_default();
        let palette = rune_kit::ColorPicker::new(hsv)
            .label(s.tr("标签颜色", "Label Color"))
            .size(240.0, 125.0)
            .swatches(hues)
            .on_change(|s: &mut State, hsv, _| {
                if let Some(dialog) = &mut s.labeling {
                    dialog.hsv = Some(hsv);
                    dialog.color = hsv.hex();
                }
            })
            .build(&kit);
        create = create.child(palette).child(
            row()
                .w_full()
                .center_y()
                .gap(8.0)
                .child(
                    field(
                        s,
                        p,
                        "clipboard-label-color",
                        &labels.color,
                        "#5B5FF0",
                        |s, value| {
                            if let Some(dialog) = &mut s.labeling
                                && let Some(hsv) = rune_kit::Hsv::from_hex(&value)
                            {
                                dialog.hsv = Some(hsv);
                                dialog.color = hsv.hex();
                            }
                        },
                    )
                    .w(90.0)
                    .h(28.0)
                    .px(4.0)
                    .border(1.0, p.border)
                    .radius(7.0),
                )
                .child(button(p, s.tr("完成", "Done"), false, true, |s| {
                    s.inputs.remove("clipboard-label-color");
                    if let Some(dialog) = &mut s.labeling {
                        dialog.color_picker = false;
                    }
                })),
        );
    }
    let title = if manager {
        s.tr("管理标签", "Manage Labels")
    } else {
        s.tr("添加到标签", "Add to Labels")
    };
    let description = if manager {
        s.tr(
            "创建或删除用于整理剪贴板记录的标签。",
            "Create or remove labels for organizing clipboard records.",
        )
    } else {
        s.tr(
            "选择已有标签，或在这里直接新建。",
            "Select labels or create a new one here.",
        )
    };
    let mut actions = row().w_full().justify_end().gap(9.0);
    if !manager {
        actions = actions.child(button(p, s.tr("取消", "Cancel"), false, true, |s| {
            s.labeling = None
        }));
    }
    actions = actions.child(button(
        p,
        if manager {
            s.tr("完成", "Done")
        } else {
            s.tr("保存", "Save")
        },
        true,
        true,
        State::save_labels,
    ));
    let mut panel = col()
        .w(420.0)
        .max_w((s.list_width() - 32.0).max(275.0))
        .padding(20.0)
        .gap(11.0)
        .child(
            row()
                .gap(9.0)
                .center_y()
                .child(
                    el().size(32.0, 32.0)
                        .center()
                        .radius(9.0)
                        .fill(p.accent_soft)
                        .child(icon("label-fill", 18.0, p.accent_strong)),
                )
                .child(
                    col()
                        .grow(1.0)
                        .min_w(0.0)
                        .gap(3.0)
                        .child(label(title, 17.0, 650.0, p.text))
                        .child(label(description, 12.0, 400.0, p.secondary).wrap()),
                ),
        )
        .child(
            row()
                .w_full()
                .justify_between()
                .child(label(
                    s.tr("已有标签", "Existing Labels"),
                    12.0,
                    650.0,
                    p.text,
                ))
                .child(label(
                    if manager {
                        s.labels.len().to_string()
                    } else {
                        format!("{} / {}", labels.selected.len(), s.labels.len())
                    },
                    11.0,
                    500.0,
                    p.muted,
                )),
        )
        .child(list)
        .child(create);
    if !s.paste_error.is_empty() {
        panel = panel.child(label(&s.paste_error, 12.0, 400.0, p.danger).wrap());
    }
    dialog(p, panel.child(actions), |s| {
        s.labeling = None;
        s.paste_error.clear();
    })
}

fn context_menu(s: &State, p: Palette) -> El {
    let menu = s.menu.as_ref().expect("context menu open");
    let Some(item) = s.record(menu.id) else {
        return el();
    };
    let entries = s.menu_entries(menu.page, item);
    let nested = menu.page != MenuPage::Root;
    let title = match menu.page {
        MenuPage::Root => s.tr("剪贴板操作", "Clipboard Actions"),
        MenuPage::Paste => s.tr("粘贴为", "Paste As"),
        MenuPage::Labels => s.tr("添加到标签", "Add to Label"),
        MenuPage::Send => s.tr("发送到", "Send To"),
    };
    let window_height = (s.list_height() + 168.0).max(340.0);
    let window_width = s.list_width().max(280.0);
    let width = (window_width - 16.0).min(260.0);
    let estimated_height = 12.0
        + if nested { 42.0 } else { 0.0 }
        + entries
            .iter()
            .map(|entry| if entry.label.is_empty() { 9.0 } else { 34.0 })
            .sum::<f32>();
    let height = estimated_height.min(window_height - 16.0);
    let x = menu.x.clamp(8.0, window_width - width - 8.0);
    let y = menu.y.clamp(8.0, (window_height - height - 8.0).max(8.0));
    let background = if p.dark { color("#25262e") } else { p.surface };
    let separator = || {
        col()
            .w_full()
            .h(9.0)
            .center()
            .px(4.0)
            .child(el().w_full().h(1.0).fill(p.text.alpha(0.15)))
    };
    let mut panel = col()
        .key(format!("clipboard-menu-{:?}", menu.page))
        .sheet_in()
        .absolute(x, y)
        .w(width)
        .max_h(window_height - 16.0)
        .padding(5.0)
        .radius(10.0)
        .fill(background)
        .border(1.0, p.border)
        .border_layout()
        .shadow(10.0, 30.0, Color::BLACK.alpha(0.2))
        .scroll(ScrollSpec::default())
        .role("menu")
        .label(title);
    if nested {
        panel = panel
            .child(
                row()
                    .w_full()
                    .h(33.0)
                    .center_y()
                    .px(10.0)
                    .gap(12.0)
                    .radius(5.0)
                    .hover(p.accent_soft)
                    .child(icon("caret-back", 15.0, p.text))
                    .child(label(title, 13.0, 600.0, p.text))
                    .on_press(State::menu_back)
                    .role("menuitem"),
            )
            .child(separator());
    }
    for (index, entry) in entries.into_iter().enumerate() {
        if entry.label.is_empty() {
            panel = panel.child(separator());
            continue;
        }
        let enabled = entry.action.is_some();
        let ink = if entry.destructive { p.danger } else { p.text };
        let submenu = matches!(entry.action, Some(Action::Submenu(_)));
        let mut option = row()
            .w_full()
            .min_h(34.0)
            .px(10.0)
            .py(7.0)
            .center_y()
            .gap(12.0)
            .radius(5.0)
            .tint_motion()
            .fill(if enabled && index == menu.active {
                p.accent_soft
            } else {
                Color::TRANSPARENT
            })
            .label(entry.label.clone())
            .child(icon(
                if entry.checked { "check" } else { entry.icon },
                16.0,
                ink,
            ))
            .child(
                label(entry.label, 13.0, 400.0, ink)
                    .grow(1.0)
                    .min_w(0.0)
                    .wrap(),
            );
        if submenu {
            option = option.child(icon("right", 14.0, ink));
        }
        if let Some(action) = entry.action {
            option = option
                .on_press(move |s: &mut State| s.menu_action(action.clone()))
                .on_hover(move |s: &mut State| {
                    if let Some(menu) = &mut s.menu {
                        menu.active = index;
                    }
                });
        } else {
            option = option.disabled(true).opacity(0.4);
        }
        panel = panel.child(option.role("menuitem"));
    }
    layer()
        .child(layer().on_background_press(State::close_menu))
        .child(panel)
}

pub(super) fn side_window(s: &State, cx: &mut Cx<State>) -> El {
    let (Some(preview), Some(place)) = (&s.preview, s.side.placement) else {
        return el();
    };
    let (width, height) = cx.window_size();
    let p = Palette::new(s.dark());
    let tip = super::side::TIP;
    let x = if place.left { 0. } else { tip };
    let edge = if place.left { width - tip } else { tip };
    let body = (width - tip).max(1.);
    let content = preview_dialog(s, p, preview, Some([body, height]))
        .absolute(x, 0.)
        .size(body, height)
        .radius(14.)
        .clip_rounded(14.)
        .fill(p.raised)
        .border(1., p.strong_border)
        .border_layout();
    let arrow = el()
        .absolute(edge - 8., place.arrow - 8.)
        .size(16., 16.)
        .rotate(std::f32::consts::FRAC_PI_4)
        .fill(p.raised)
        .border_sides(
            if place.left {
                [1., 1., 0., 0.]
            } else {
                [0., 0., 1., 1.]
            },
            p.strong_border,
        );
    let corner = if place.left {
        rune::Cursor::ResizeNesw
    } else {
        rune::Cursor::ResizeNwse
    };
    let mut grip = el()
        .absolute(if place.left { 0. } else { width - 19. }, height - 19.)
        .size(19., 19.)
        .cursor(corner)
        .label(s.tr("调整预览大小", "Resize Preview"))
        .on_drag(|s: &mut State, drag, _| s.resize_side_drag(drag));
    for i in 0..3 {
        let offset = 4. * i as f32;
        grip = grip.child(
            el().absolute(
                if place.left {
                    5. + offset
                } else {
                    11. - offset
                },
                5. + offset,
            )
            .size(2.5, 2.5)
            .radius(1.25)
            .fill(p.muted.alpha(0.72)),
        );
    }
    col()
        .key("clipboard-preview-window")
        .w_full()
        .h_full()
        .on_layout_tx(|s: &mut State, [_, _, w, h], _| s.side_resized(w, h))
        .on_key_preview(|s: &mut State, ev, tx| {
            ev.mods.is_empty()
                && (matches!(ev.key, Key::Up | Key::Down | Key::Escape)
                    || ev.key == Key::Text(" ".into()))
                && s.key(ev, tx)
        })
        .child(content)
        .child(arrow)
        .child(grip)
}

fn preview_dialog(s: &State, p: Palette, preview: &super::Preview, side: Option<[f32; 2]>) -> El {
    let item = &preview.item;
    let id = item.id;
    let dimensions = s.list_width().max(340.0);
    let image_ready = item.kind == Kind::Image && preview.image.is_some();
    let width = if let Some([width, _]) = side {
        width
    } else if image_ready {
        (dimensions - 20.0).min(960.0)
    } else {
        (dimensions - 28.0).min(760.0)
    };
    let mut content = col()
        .w(width)
        .max_h(side.map_or((s.list_height() + 139.0).max(440.0), |size| size[1]))
        .label(s.tr("剪贴板预览", "Clipboard Preview"));
    if !image_ready {
        let time = time_label(s, item_timestamp(s, item), true);
        let description = format!(
            "{} · {time}",
            item.source_app
                .as_deref()
                .unwrap_or_else(|| s.tr("此电脑", "This Computer"))
        );
        let caption = if side.is_some() {
            label(description, 13., 550., p.secondary).max_lines(1)
        } else {
            col()
                .gap(4.)
                .child(label(
                    s.tr("剪贴板预览", "Clipboard Preview"),
                    17.,
                    650.,
                    p.text,
                ))
                .child(label(description, 12., 400., p.secondary))
        };
        let mut toolbar = row()
            .w_full()
            .h(if side.is_some() { 48. } else { 68. })
            .px(16.)
            .center_y()
            .gap(5.)
            .border_sides([0., 0., 1., 0.], p.border)
            .child(caption.grow(1.).min_w(0.));
        if item.kind != Kind::Files {
            toolbar = toolbar.child(
                button(
                    p,
                    if item.kind == Kind::Html {
                        s.tr("编辑纯文本副本", "Edit Plain Text Copy")
                    } else {
                        s.tr("编辑", "Edit")
                    },
                    side.is_none(),
                    item.available && !preview.loading,
                    move |s| s.edit(id, false),
                )
                .h(if side.is_some() { 30. } else { 36. }),
            );
        }
        content = content.child(toolbar.child(icon_button(
            p,
            "close",
            s.tr("关闭", "Close"),
            28.0,
            17.0,
            State::close_preview,
        )));
    }
    if preview.loading || preview.text.is_none() && !preview.error.is_empty() && !image_ready {
        let status = if preview.loading {
            s.tr("正在读取完整内容…", "Loading full content…")
        } else {
            &preview.error
        };
        let mut status = col()
            .w_full()
            .h(160.0)
            .grow(if side.is_some() { 1. } else { 0. })
            .center()
            .gap(8.0)
            .fill(p.sunken)
            .child(
                label(
                    status,
                    13.0,
                    400.0,
                    if preview.loading { p.muted } else { p.danger },
                )
                .wrap(),
            );
        if !preview.loading && item.kind == Kind::Files {
            status = status.child(button(p, s.tr("重试", "Retry"), false, true, move |s| {
                s.open_preview(id)
            }));
        }
        content = content.child(status);
    } else if item.sensitive {
        content = content.child(row_content(s, p, item, 160.0).w_full());
    } else if image_ready {
        content = content.child(image_detail(s, p, preview, width, side));
    } else if item.kind == Kind::Files {
        content = content.child(
            col()
                .w_full()
                .grow(if side.is_some() { 1. } else { 0. })
                .max_h(side.map_or((s.list_height() - 16.0).max(205.0), |size| size[1] - 136.))
                .min_h(68.0)
                .scroll(ScrollSpec::default())
                .child(files(s, p, item, &preview.files, true)),
        );
    } else if preview.text.is_some() {
        content = content.child(text_detail(s, p, preview, side));
        return if side.is_some() {
            content
        } else {
            dialog(p, content, State::close_preview)
        };
    }
    if !s.paste_error.is_empty() {
        content = content.child(
            label(&s.paste_error, 12.0, 400.0, p.danger)
                .wrap()
                .padding(9.0)
                .fill(p.danger_soft),
        );
    }
    if !image_ready {
        let paste = if item.kind == Kind::Files && item.item_count > 1 {
            if s.tr("zh", "en") == "zh" {
                format!("插入全部 {} 个文件", item.item_count)
            } else {
                format!("Insert All {} Files", item.item_count)
            }
        } else if item.kind.is_text() {
            s.tr("粘贴全文", "Paste All").into()
        } else {
            s.tr("插入", "Insert").into()
        };
        content = content.child(
            row()
                .w_full()
                .px(20.0)
                .py(12.0)
                .justify_end()
                .gap(9.0)
                .border_sides([1.0, 0.0, 0.0, 0.0], p.border)
                .child(button(
                    p,
                    s.tr("返回", "Back"),
                    false,
                    true,
                    State::close_preview,
                ))
                .child(button(
                    p,
                    paste,
                    true,
                    item.available
                        && !s.pasting
                        && (item.kind != Kind::Files || item.item_count > 0),
                    move |s| s.paste_item(id, "source"),
                )),
        );
    }
    if side.is_some() {
        content
    } else {
        dialog(p, content, State::close_preview)
    }
}

fn text_detail(s: &State, p: Palette, preview: &super::Preview, side: Option<[f32; 2]>) -> El {
    let Some(model) = &preview.text else {
        return el();
    };
    let item = &preview.item;
    let id = item.id;
    let serial = preview.serial;
    let limited = model.render_limited;
    let source_mode = preview.source_mode || limited;
    let selected = !preview.selection.is_empty();
    let mut view = col()
        .w_full()
        .min_h(0.0)
        .grow(if side.is_some() { 1. } else { 0. });
    let format = |format: &str| match format {
        "html" => "HTML",
        "markdown" => "Markdown",
        _ => s.tr("普通文本", "Plain Text"),
    };
    let mut toolbar = row()
        .w_full()
        .px(16.0)
        .py(8.0)
        .center_y()
        .gap(6.0)
        .fill(p.raised)
        .child(button(
            p,
            s.tr("预览", "Preview"),
            !preview.source_mode,
            !limited,
            |s| s.preview_source(false),
        ))
        .child(button(
            p,
            s.tr("源文本", "Source"),
            preview.source_mode,
            true,
            |s| s.preview_source(true),
        ))
        .child(el().grow(1.0));
    if preview.format_menu {
        for kind in ["text", "html", "markdown"] {
            toolbar = toolbar.child(
                button(p, format(kind), model.format == kind, true, move |s| {
                    s.preview_format(kind)
                })
                .min_w(0.0)
                .px(9.0),
            );
        }
    } else {
        toolbar = toolbar.child(button(p, format(&model.format), false, true, |s| {
            if let Some(preview) = &mut s.preview {
                preview.format_menu = true;
            }
        }));
    }
    view = view.child(toolbar);
    if limited {
        view = view.child(label(s.tr("内容较长，已显示完整源文本。插入全部仍使用完整内容。",
            "This item is long. The full source is shown and will be used when you insert all."), 12.0, 450.0, p.secondary).padding(8.0).wrap());
    }
    if !preview.error.is_empty() {
        view = view.child(
            label(&preview.error, 12.0, 450.0, p.danger)
                .padding(8.0)
                .wrap(),
        );
    }
    let scroller = col()
        .w_full()
        .key(format!("preview-body-{serial}"))
        .min_h(if side.is_some() { 0. } else { 165. })
        .grow(if side.is_some() { 1. } else { 0. })
        .max_h(side.map_or((s.list_height() - 60.0).max(210.0), |size| size[1]))
        .padding(14.0)
        .fill(if side.is_some() { p.raised } else { p.sunken })
        .scroll(ScrollSpec::default());
    let body = if !source_mode && let Some(image) = &s.preview_pixels {
        let key = s.html_preview_tag(serial);
        let word_key = key.clone();
        let pointer_key = key.clone();
        let mut body = col().size(image.width, image.height).child(
            el().key("clipboard-html-source")
                .size(image.width, image.height)
                .pixels_fit(&image.pixels, SurfaceFit::Stretch)
                .focusable(true)
                .label(s.tr(
                    "拖动选择内容，双击选择词汇",
                    "Drag to select content, double click to select a word",
                ))
                .on_drag(move |s: &mut State, drag, _| {
                    if drag.cancelled() {
                        return;
                    }
                    if drag.phase == rune::Phase::Up
                        && drag.clicks == 2
                        && drag.dx.hypot(drag.dy) < 4.0
                    {
                        if let Some(preview) = &mut s.preview {
                            preview.selection_region =
                                Some([drag.x - 15.0, drag.y - 8.0, 30.0, 16.0]);
                        }
                        s.host.select_html_word(word_key.clone(), (drag.x, drag.y));
                    } else if matches!(drag.phase, rune::Phase::Move | rune::Phase::Up) {
                        if drag.phase == rune::Phase::Up
                            && let Some(preview) = &mut s.preview
                        {
                            preview.selection_region = if drag.dx.hypot(drag.dy) < 2.0 {
                                None
                            } else {
                                let multiline = (drag.y - drag.start_y).abs() > 9.0;
                                let left = if multiline {
                                    0.0
                                } else {
                                    drag.start_x.min(drag.x)
                                };
                                let width = if multiline {
                                    drag.w
                                } else {
                                    drag.dx.abs().max(4.0)
                                };
                                Some([
                                    left,
                                    drag.start_y.min(drag.y) - 8.0,
                                    width,
                                    drag.dy.abs() + 16.0,
                                ])
                            };
                        }
                        s.host.select_html(
                            key.clone(),
                            (drag.start_x, drag.start_y),
                            (drag.x, drag.y),
                        );
                    }
                }),
        );
        if !preview.selection.is_empty()
            && let Some([x, y, width, height]) = preview.selection_region
        {
            body = body.child(drag_handle(
                el().absolute(x.max(0.0), y.max(0.0))
                    .size(width, height)
                    .focusable(false)
                    .label(s.tr("拖出选择", "Drag Selection"))
                    .on_press(move |s: &mut State| {
                        if let Some(preview) = &mut s.preview {
                            preview.selection.clear();
                            preview.selection_region = None;
                        }
                        s.host.select_html(pointer_key.clone(), (x, y), (x, y));
                    }),
                id,
                "plain_text",
                true,
            ));
        }
        body
    } else {
        let source = &model.source;
        let default = TextEdit::new(source);
        let edit = s
            .inputs
            .get("clipboard-preview-source")
            .filter(|value| value.text == *source)
            .unwrap_or(&default);
        let initial = source.clone();
        text_input(edit, TextStyle::new(13.0, 400.0).family(MONO_FONT))
            .key("clipboard-preview-source")
            .w_full()
            .min_h(140.0)
            .color(p.text)
            .read_only(true)
            .on_edit(move |s: &mut State| {
                let edit = s
                    .inputs
                    .entry("clipboard-preview-source".into())
                    .or_insert_with(|| TextEdit::new(&initial));
                if edit.text != initial {
                    *edit = TextEdit::new(&initial);
                }
                edit
            })
            .on_input_selection(|s: &mut State, _| {
                if let Some(preview) = &mut s.preview {
                    preview.selection = s
                        .inputs
                        .get("clipboard-preview-source")
                        .map_or("", TextEdit::selected)
                        .to_owned();
                }
            })
    };
    view = view.child(scroller.child(body));
    let mut actions = row()
        .w_full()
        .px(12.0)
        .py(12.0)
        .center_y()
        .gap(5.0)
        .border_sides([1.0, 0.0, 0.0, 0.0], p.border);
    let enabled = !s.pasting && !s.drag_busy() && item.available;
    let has_source = !model.source.is_empty();
    let drag_caption = match preview.drag_mode {
        "plain_text" => s.tr("纯文本", "Plain Text"),
        "rich_text" => s.tr("富文本", "Rich Text"),
        "text_file" => "TXT",
        _ => s.tr("自动格式", "Auto Format"),
    };
    actions = actions.child(
        label(
            if selected {
                s.tr("已选择部分内容", "Text selected")
            } else {
                s.tr("拖动选择内容", "Drag to select")
            },
            11.0,
            400.0,
            p.muted,
        )
        .grow(1.0)
        .wrap(),
    );
    actions = actions.child(
        button(p, drag_caption, false, enabled, |s| {
            if let Some(preview) = &mut s.preview {
                preview.drag_menu = !preview.drag_menu;
            }
        })
        .min_w(0.0)
        .px(8.0),
    );
    actions = actions.child(drag_handle(
        icon_control(p, "drag", s.tr("拖出", "Drag Out"), 31.0, 17.0, false),
        id,
        preview.drag_mode,
        true,
    ));
    actions = actions.child(
        button(
            p,
            if selected {
                s.tr("复制选择", "Copy Selection")
            } else {
                s.tr("复制全部", "Copy All")
            },
            false,
            enabled && has_source,
            move |s| preview_action(s, id, false),
        )
        .min_w(0.0)
        .px(8.0),
    );
    actions = actions.child(
        button(
            p,
            if selected {
                s.tr("粘贴选择", "Paste Selection")
            } else {
                s.tr("粘贴全部", "Paste All")
            },
            true,
            enabled && has_source,
            move |s| preview_action(s, id, true),
        )
        .min_w(0.0)
        .px(8.0),
    );
    if preview.drag_menu {
        let choices = [
            ("auto", s.tr("自动格式", "Auto Format")),
            ("plain_text", s.tr("纯文本", "Plain Text")),
            ("rich_text", s.tr("富文本", "Rich Text")),
            ("text_file", "TXT"),
        ];
        view = view.child(
            row().w_full().padding(7.0).gap(6.0).children(
                choices
                    .into_iter()
                    .filter(|(mode, _)| item.kind == Kind::Html || *mode != "rich_text")
                    .map(|(mode, caption)| {
                        button(p, caption, preview.drag_mode == mode, true, move |s| {
                            if let Some(preview) = &mut s.preview {
                                preview.drag_mode = mode;
                                preview.drag_menu = false;
                            }
                        })
                    }),
            ),
        );
    }
    view.child(actions)
}

pub(super) fn preview_action(s: &mut State, id: u64, paste: bool) {
    let Some(preview) = &s.preview else {
        return;
    };
    if preview.item.id != id
        || preview.loading
        || !preview.item.available
        || s.pasting
        || s.drag_busy()
    {
        return;
    }
    if !preview.selection.is_empty() {
        let text = preview.selection.clone();
        if paste {
            s.paste_text(text);
        } else {
            s.copy_text(text);
        }
    } else if preview.source_mode
        || preview
            .text
            .as_ref()
            .is_some_and(|text| text.render_limited)
    {
        let text = preview
            .text
            .as_ref()
            .map(|text| text.source.clone())
            .unwrap_or_default();
        if paste {
            s.paste_text(text);
        } else {
            s.copy_text(text);
        }
    } else if paste {
        s.paste_item(id, "source");
    } else {
        s.action(
            "clipboard_copy_record",
            json!({"id": id}),
            Completion::ClosePreview,
        );
    }
}

fn drag_handle(element: El, id: u64, mode: &'static str, uses_selection: bool) -> El {
    element
        .drag_threshold(6.0)
        .on_drag_payload(move |s: &State| {
            (!s.pasting && !s.drag_busy() && s.record(id).is_some_and(|item| item.available))
                .then(|| rune::DragPayload::new(id))
        })
        .on_payload_drag_start(move |s: &mut State, _, _| {
            let selected = if uses_selection {
                s.preview
                    .as_ref()
                    .filter(|preview| !preview.selection.is_empty())
                    .map(|preview| preview.selection.clone())
            } else {
                None
            };
            let mode = if selected.is_some() && mode != "text_file" {
                "plain_text"
            } else {
                mode
            };
            s.begin_drag(id, mode, selected);
        })
        .on_payload_drag_end(|s: &mut State, outcome, _| {
            if !matches!(outcome, rune::PayloadDragOutcome::HandedOff) && !s.native_drag_active {
                s.cancel_drag();
            }
        })
        .on_drag_end(|s: &mut State, outcome, _| s.native_drag_finished(outcome))
}

fn image_detail(
    s: &State,
    p: Palette,
    preview: &super::Preview,
    width: f32,
    side: Option<[f32; 2]>,
) -> El {
    let Some(image) = &preview.image else {
        return el();
    };
    let id = preview.item.id;
    let canvas_h = side.map_or((s.list_height() * 0.78).clamp(215.0, 560.0), |size| {
        size[1] - 45.
    });
    let quarter_turn = preview.rotation.rem_euclid(2) != 0;
    let (fit_w, fit_h) = if quarter_turn {
        (image.height, image.width)
    } else {
        (image.width, image.height)
    };
    let fit = (width / fit_w).min(canvas_h / fit_h);
    let image_w = image.width * fit * preview.zoom;
    let image_h = image.height * fit * preview.zoom;
    let center = [
        width / 2.0 + preview.pan[0],
        canvas_h / 2.0 + preview.pan[1],
    ];
    let x = center[0] - image_w / 2.0;
    let y = center[1] - image_h / 2.0;
    let rotation = preview.rotation as f32 * std::f32::consts::FRAC_PI_2;
    let mut canvas = col()
        .w_full()
        .h(canvas_h)
        .clip_soft(0.0)
        .fill(p.sunken)
        .child(
            el().absolute(x, y)
                .size(image_w, image_h)
                .rotate(rotation)
                .pixels_fit(&image.pixels, SurfaceFit::Stretch),
        )
        .on_magnify(|s: &mut State, gesture, _| {
            if let Some(preview) = &mut s.preview
                && !gesture.cancelled
            {
                zoom_image(preview, preview.zoom * (1.0 + gesture.delta));
                return true;
            }
            false
        })
        .on_wheel(move |s: &mut State, wheel, _| {
            if let Some(preview) = &mut s.preview {
                if wheel.mods.cmd || wheel.mods.ctrl {
                    zoom_image(
                        preview,
                        preview.zoom * (wheel.dy.clamp(-50.0, 50.0) * 0.004).exp(),
                    );
                    return true;
                }
                if preview.zoom > 1.0 {
                    let max_x = ((fit_w * fit * preview.zoom - width) / 2.0).max(0.0);
                    let max_y = ((fit_h * fit * preview.zoom - canvas_h) / 2.0).max(0.0);
                    preview.pan = [
                        (preview.pan[0] + wheel.dx).clamp(-max_x, max_x),
                        (preview.pan[1] + wheel.dy).clamp(-max_y, max_y),
                    ];
                    return true;
                }
            }
            false
        });
    let chars = if preview.ocr_visible {
        preview
            .ocr
            .as_ref()
            .map_or_else(Vec::new, super::Ocr::characters)
    } else {
        Vec::new()
    };
    let source_w = preview.item.width.unwrap_or(image.width as u32).max(1) as f32;
    let source_h = preview.item.height.unwrap_or(image.height as u32).max(1) as f32;
    let (sin, cos) = rotation.sin_cos();
    let boxes: Vec<_> = chars
        .iter()
        .map(|character| {
            let points = character.points.map(|point| {
                let dx = point.x as f32 * image_w / source_w - image_w / 2.0;
                let dy = point.y as f32 * image_h / source_h - image_h / 2.0;
                (
                    center[0] + dx * cos - dy * sin,
                    center[1] + dx * sin + dy * cos,
                )
            });
            let left = points.iter().map(|p| p.0).fold(f32::INFINITY, f32::min);
            let right = points.iter().map(|p| p.0).fold(f32::NEG_INFINITY, f32::max);
            let top = points.iter().map(|p| p.1).fold(f32::INFINITY, f32::min);
            let bottom = points.iter().map(|p| p.1).fold(f32::NEG_INFINITY, f32::max);
            [left, top, right, bottom]
        })
        .collect();
    if let Some((first, last)) = preview.ocr_range {
        for &[left, top, right, bottom] in boxes
            .iter()
            .skip(first.min(last))
            .take(first.abs_diff(last))
        {
            canvas = canvas.child(
                el().absolute(left, top)
                    .size((right - left).max(2.0), (bottom - top).max(2.0))
                    .radius(2.0)
                    .border(1.0, p.accent.alpha(0.42))
                    .fill(p.accent.alpha(0.34)),
            );
        }
    }
    if !chars.is_empty() || preview.zoom > 1.0 {
        let boxes = std::rc::Rc::new(boxes);
        canvas = canvas.on_drag(move |s: &mut State, drag, _| {
            let Some(preview) = &mut s.preview else {
                return;
            };
            if drag.phase == rune::Phase::Down {
                let start = nearest_character(&boxes, drag.x, drag.y, 7.0);
                drag.data = start.map_or(-1.0, |index| index as f32);
                drag.data_xy = preview.pan;
                if start.is_none() {
                    preview.selection.clear();
                    preview.ocr_range = None;
                }
            }
            if drag.cancelled() {
                return;
            }
            if drag.data < 0.0 {
                if preview.zoom > 1.0 && drag.phase == rune::Phase::Move {
                    let max_x = ((fit_w * fit * preview.zoom - width) / 2.0).max(0.0);
                    let max_y = ((fit_h * fit * preview.zoom - canvas_h) / 2.0).max(0.0);
                    preview.pan = [
                        (drag.data_xy[0] + drag.dx).clamp(-max_x, max_x),
                        (drag.data_xy[1] + drag.dy).clamp(-max_y, max_y),
                    ];
                }
                return;
            }
            let first = drag.data as usize;
            let Some(last) = nearest_character(&boxes, drag.x, drag.y, f32::INFINITY) else {
                return;
            };
            let range = if drag.clicks == 2 {
                word_range(&chars, first)
            } else if drag.dx.hypot(drag.dy) >= 2.0 {
                (first.min(last), first.max(last) + 1)
            } else {
                (first, first)
            };
            preview.ocr_range = Some(range);
            let mut selection = String::new();
            let mut block = None;
            for character in &chars[range.0..range.1] {
                if block.is_some_and(|previous| previous != character.block) {
                    selection.push('\n');
                }
                block = Some(character.block);
                selection.push_str(&character.text);
            }
            preview.selection = selection;
        });
    } else {
        canvas = drag_handle(canvas, id, "auto", false);
    }
    let mut toolbar = row()
        .w_full()
        .h(43.0)
        .px(9.0)
        .gap(5.0)
        .center_y()
        .fill(p.raised)
        .border_sides([0.0, 0.0, 1.0, 0.0], p.border)
        .child(icon_button(
            p,
            "zoom-out",
            s.tr("缩小", "Zoom Out"),
            28.0,
            17.0,
            |s| {
                if let Some(preview) = &mut s.preview {
                    zoom_image(preview, preview.zoom - 0.25);
                }
            },
        ))
        .child(label(
            format!("{}%", (preview.zoom * 100.0).round() as i32),
            11.0,
            550.0,
            p.secondary,
        ))
        .child(icon_button(
            p,
            "zoom-in",
            s.tr("放大", "Zoom In"),
            28.0,
            17.0,
            |s| {
                if let Some(preview) = &mut s.preview {
                    zoom_image(preview, preview.zoom + 0.25);
                }
            },
        ))
        .child(el().size(1.0, 21.0).fill(p.strong_border))
        .child(icon_button(
            p,
            "rotate-left",
            s.tr("向左旋转", "Rotate Left"),
            28.0,
            17.0,
            |s| {
                if let Some(preview) = &mut s.preview {
                    preview.rotation = (preview.rotation - 1).rem_euclid(4);
                    preview.pan = [0.0; 2];
                }
            },
        ))
        .child(icon_button(
            p,
            "rotate-right",
            s.tr("向右旋转", "Rotate Right"),
            28.0,
            17.0,
            |s| {
                if let Some(preview) = &mut s.preview {
                    preview.rotation = (preview.rotation + 1).rem_euclid(4);
                    preview.pan = [0.0; 2];
                }
            },
        ))
        .child(
            icon_button(
                p,
                "sync",
                s.tr("复位图片", "Reset Image"),
                28.0,
                17.0,
                |s| {
                    if let Some(preview) = &mut s.preview {
                        preview.zoom = 1.0;
                        preview.rotation = 0;
                        preview.pan = [0.0; 2];
                    }
                },
            )
            .disabled(preview.zoom == 1.0 && preview.rotation == 0),
        )
        .child(el().grow(1.0));
    if preview.ocr_visible && preview.ocr.is_none() {
        let caption = if preview.ocr_error {
            s.tr("文字识别不可用", "Text recognition unavailable")
        } else {
            s.tr("正在识别文字…", "Recognizing text…")
        };
        toolbar = toolbar.child(
            label(caption, 10.0, 500.0, p.muted)
                .max_w(100.0)
                .max_lines(1),
        );
    }
    toolbar = toolbar.child(drag_handle(
        icon_control(
            p,
            "drag",
            s.tr("拖出原图", "Drag Original"),
            30.0,
            17.0,
            false,
        ),
        id,
        "auto",
        false,
    ));
    if side.is_some() {
        toolbar = toolbar.child(icon_button(
            p,
            "close",
            s.tr("关闭", "Close"),
            28.,
            17.,
            State::close_preview,
        ));
    }
    let mut view = col().w_full().child(toolbar).child(canvas);
    if !preview.error.is_empty() {
        view = view.child(
            label(&preview.error, 12.0, 450.0, p.danger)
                .wrap()
                .padding(8.0),
        );
    }
    if !preview.selection.is_empty() {
        let copy = preview.selection.clone();
        let paste = copy.clone();
        let selection_tools = row()
            .pin(None, None, Some(14.0), Some(14.0))
            .center_y()
            .gap(3.0)
            .padding(4.0)
            .radius(10.0)
            .fill(p.raised)
            .border(1.0, p.strong_border)
            .shadow(6.0, 18.0, p.text.alpha(0.18))
            .child(
                button(p, s.tr("复制", "Copy"), false, !s.pasting, move |s| {
                    s.copy_text(copy.clone())
                })
                .min_w(0.0),
            )
            .child(
                button(p, s.tr("插入", "Insert"), true, !s.pasting, move |s| {
                    s.paste_text(paste.clone())
                })
                .min_w(0.0),
            );
        view = view.child(selection_tools);
    }
    view
}

fn zoom_image(preview: &mut super::Preview, requested: f32) {
    let zoom = ((requested * 100.0).round() / 100.0).clamp(0.25, 4.0);
    if zoom != preview.zoom {
        preview.zoom = zoom;
        preview.pan = [0.0; 2];
    }
}

fn nearest_character(boxes: &[[f32; 4]], x: f32, y: f32, tolerance: f32) -> Option<usize> {
    boxes
        .iter()
        .enumerate()
        .map(|(index, &[left, top, right, bottom])| {
            let dx = (left - x).max(x - right).max(0.0);
            let dy = (top - y).max(y - bottom).max(0.0);
            (index, dx.hypot(dy))
        })
        .filter(|(_, distance)| *distance <= tolerance)
        .min_by(|(_, a), (_, b)| a.total_cmp(b))
        .map(|(index, _)| index)
}

fn word_range(characters: &[super::model::ImageCharacter], index: usize) -> (usize, usize) {
    let chosen = &characters[index];
    let is_word = |character: &super::model::ImageCharacter| {
        character.block == chosen.block
            && character
                .text
                .chars()
                .all(|c| c.is_alphanumeric() || c == '_')
    };
    if !is_word(chosen) {
        return (index, index + 1);
    }
    let start = characters[..index]
        .iter()
        .rev()
        .take_while(|character| is_word(character))
        .count();
    let end = characters[index + 1..]
        .iter()
        .take_while(|character| is_word(character))
        .count();
    (index - start, index + 1 + end)
}
