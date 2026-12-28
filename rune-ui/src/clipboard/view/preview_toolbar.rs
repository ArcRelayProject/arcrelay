//! The same commands stay at the right edge across record types and window sizes.
use super::{
    El, MotionExt, Palette, State, col, drag_handle, el, icon, icon_button, icon_control,
    item_timestamp, label, layer, preview_action, row, size_label, time_label,
};
use crate::clipboard::{Kind, Preview, PreviewMenu};
use rune::Color;

pub(super) const HEIGHT: f32 = 60.;

fn caption<'a>(s: &'a State, value: &str) -> &'a str {
    match value {
        "html" => "HTML",
        "markdown" => "Markdown",
        "source" => s.tr("源文本", "Source text"),
        "auto" => s.tr("自动格式", "Auto Format"),
        "plain_text" => s.tr("纯文本", "Plain Text"),
        "rich_text" => s.tr("富文本", "Rich Text"),
        "text_file" => "TXT",
        _ => s.tr("普通文本", "Plain Text"),
    }
}

fn metadata(s: &State, preview: &Preview, width: f32) -> String {
    let item = &preview.item;
    let time = time_label(s, item_timestamp(s, item), true);
    if item.sensitive || item.kind == Kind::Files {
        return time;
    }
    if !preview.selection.is_empty() {
        let count = preview.selection.chars().count();
        return if s.tr("zh", "en") == "zh" {
            format!("已选 {count} 个字符")
        } else {
            format!("{count} characters selected")
        };
    }
    if preview.ocr_visible && preview.ocr.is_none() && preview.image.is_some() {
        return if preview.ocr_error {
            s.tr("文字识别不可用", "Text recognition unavailable")
        } else {
            s.tr("正在识别文字…", "Recognizing text…")
        }
        .into();
    }
    let mut details = Vec::new();
    if let Some(text) = &preview.text {
        details.push(
            caption(
                s,
                if preview.showing_source() {
                    "source"
                } else {
                    &text.format
                },
            )
            .to_owned(),
        );
    }
    if let (Some(w), Some(h)) = (item.width, item.height) {
        details.push(format!("{w} × {h}"));
    }
    if !item.kind.is_text() || item.character_count.is_some() {
        details.push(size_label(s, item));
    }
    if width >= 560. || details.is_empty() {
        details.push(time);
    }
    details.join("  ·  ")
}

pub(super) fn toolbar(s: &State, p: Palette, preview: &Preview, width: f32) -> El {
    let item = &preview.item;
    let id = item.id;
    let compact = width < 460.;
    let size = if compact { 29. } else { 33. };
    let glyph = if compact { 17. } else { 18. };
    let selected = !preview.selection.is_empty();
    let busy = s.pasting || s.drag_busy() || preview.loading;
    let enabled = super::preview_enabled(s, preview);
    let mut bar = row()
        .key("preview-toolbar")
        .w_full()
        .h(HEIGHT)
        .px(if compact { 10. } else { 16. })
        .center_y()
        .gap(if compact { 2. } else { 5. })
        .fill(p.soft)
        .border_sides([0., 0., 1., 0.], p.border);
    let source = item
        .source_app
        .as_deref()
        .filter(|src| !src.trim().is_empty())
        .unwrap_or_else(|| s.tr("此电脑", "This Computer"));
    let meta = metadata(s, preview, width);
    let detail = if width < 560. && !item.sensitive {
        format!(
            "{source} · {}",
            time_label(s, item_timestamp(s, item), true)
        )
    } else {
        source.to_owned()
    };
    let mut identity = row().grow(1.).min_w(0.).center_y().gap(10.);
    if !compact {
        let kind = match item.kind {
            _ if item.sensitive => "lock",
            Kind::Image => "image",
            Kind::Files => "files",
            _ => "text",
        };
        identity = identity.child(
            el().size(34., 34.)
                .center()
                .radius(10.)
                .fill(p.accent_soft)
                .child(icon(kind, 20., p.accent_strong)),
        );
    }
    bar = bar.child(
        identity.child(
            col()
                .grow(1.)
                .min_w(0.)
                .gap(3.)
                .child(
                    label(source, 14., 600., p.text)
                        .w_full()
                        .max_lines(1)
                        .help(detail),
                )
                .child(
                    label(
                        &meta,
                        11.5,
                        400.,
                        if selected {
                            p.accent_strong
                        } else {
                            p.secondary
                        },
                    )
                    .w_full()
                    .max_lines(1)
                    .help_when_truncated(meta),
                ),
        ),
    );
    let text = preview.text.is_some() && !preview.loading;
    if !item.sensitive {
        let drag_label = if item.kind == Kind::Image {
            s.tr("拖出原图", "Drag Original").to_owned()
        } else if text {
            format!(
                "{} · {}\n{}",
                s.tr("拖出", "Drag Out"),
                caption(s, preview.current_choice(PreviewMenu::Drag)),
                s.tr("点击更改拖出格式", "Click to change the drag format")
            )
        } else {
            s.tr("拖出", "Drag Out").to_owned()
        };
        let mut grip = icon_control(p, "drag", drag_label, size, glyph, false).key("preview-drag");
        if text {
            grip = grip.on_press(|s: &mut State| {
                if let Some(preview) = &mut s.preview {
                    preview.open_menu(PreviewMenu::Drag);
                }
            });
        }
        bar = bar.child(drag_handle(grip, id, preview.drag_mode, text).disabled(!enabled));
    }
    if text || preview.image.is_some() {
        let (menu, title) = if text {
            (PreviewMenu::Format, s.tr("预览格式", "Preview Format"))
        } else {
            (PreviewMenu::Image, s.tr("图片工具", "Image Tools"))
        };
        bar = bar.child(
            icon_control(
                p,
                "sliders",
                title,
                size,
                glyph,
                preview.showing_source() || preview.menu.is_some_and(|(m, _)| m == menu),
            )
            .key("preview-format")
            .jelly()
            .on_press(move |s: &mut State| {
                if let Some(preview) = &mut s.preview {
                    preview.open_menu(menu);
                }
            }),
        );
    }
    if item.kind != Kind::Files {
        let edit = if item.kind == Kind::Html {
            s.tr("编辑纯文本副本", "Edit Plain Text Copy")
        } else {
            s.tr("编辑", "Edit")
        };
        bar = bar.child(
            icon_button(p, "edit", edit, size, glyph, move |s| s.edit(id, false))
                .key("preview-edit")
                .jelly()
                .disabled(!item.available || busy),
        );
    }
    let copy = if selected {
        s.tr("复制选择", "Copy Selection")
    } else {
        s.tr("复制全部", "Copy All")
    };
    let paste = if selected {
        s.tr("粘贴选择", "Paste Selection")
    } else {
        s.tr("粘贴全部", "Paste All")
    };
    if !item.sensitive {
        bar = bar.child(
            icon_button(p, "copy", copy, size, glyph, move |s| {
                preview_action(s, id, false)
            })
            .key("preview-copy")
            .jelly()
            .disabled(!enabled),
        );
    }
    bar.child(
        el().key("preview-paste")
            .size(size, size)
            .center()
            .radius(9.)
            .fill(if p.dark { p.accent } else { p.accent_strong })
            .hover(if p.dark { p.accent_strong } else { p.accent })
            .child(icon(
                "insert",
                glyph,
                if p.dark { p.sunken } else { Color::WHITE },
            ))
            .label(paste)
            .help(paste)
            .jelly()
            .on_press(move |s: &mut State| preview_action(s, id, true))
            .disabled(!enabled)
            .opacity(if enabled { 1. } else { 0.45 }),
    )
    .child(
        row()
            .w(if compact { 9. } else { 16. })
            .center()
            .child(el().size(1., 18.).fill(p.strong_border)),
    )
    .child(
        icon_button(
            p,
            "close",
            s.tr("关闭", "Close"),
            size,
            glyph,
            State::close_preview,
        )
        .key("preview-close")
        .jelly(),
    )
}

pub(super) fn menu(
    s: &State,
    p: Palette,
    preview: &Preview,
    menu: PreviewMenu,
    active: usize,
    width: f32,
) -> El {
    let overlay = layer().child(layer().on_background_press(State::close_preview_menu));
    if menu == PreviewMenu::Image {
        let mut tools = row()
            .key("preview-image-tools")
            .sheet_in()
            .pin(None, Some(50.), Some((width - 252.).clamp(10., 96.)), None)
            .center_y()
            .padding(5.)
            .gap(3.)
            .radius(11.)
            .fill(p.raised)
            .border(1., p.strong_border)
            .shadow(8., 24., Color::BLACK.alpha(0.16));
        for (i, &name) in preview.choices(menu).iter().enumerate() {
            let help = match name {
                "zoom-out" => s.tr("缩小", "Zoom Out"),
                "zoom-in" => s.tr("放大", "Zoom In"),
                "rotate-left" => s.tr("向左旋转", "Rotate Left"),
                "rotate-right" => s.tr("向右旋转", "Rotate Right"),
                _ => s.tr("复位图片", "Reset Image"),
            };
            if name == "zoom-in" {
                tools = tools.child(label(
                    format!("{:.0}%", preview.zoom * 100.),
                    12.,
                    500.,
                    p.secondary,
                ));
            }
            if name == "rotate-left" {
                tools = tools.child(el().size(1., 18.).fill(p.strong_border));
            }
            tools = tools.child(
                icon_control(p, name, help, 31., 17., i == active)
                    .key(name)
                    .on_press(move |s: &mut State| s.choose_preview_option(i)),
            );
        }
        return overlay.child(tools);
    }
    let format = menu == PreviewMenu::Format;
    let title = if format {
        s.tr("预览格式", "Preview Format")
    } else {
        s.tr("拖出格式", "Drag Format")
    };
    let mut panel = col()
        .key("preview-menu")
        .sheet_in()
        .pin(
            None,
            Some(50.),
            Some((width - 206.).clamp(10., if format { 122. } else { 158. })),
            None,
        )
        .w(190.)
        .padding(5.)
        .radius(11.)
        .fill(p.raised)
        .border(1., p.strong_border)
        .shadow(8., 24., Color::BLACK.alpha(0.16))
        .role("menu")
        .label(title)
        .child(label(title, 11., 550., p.secondary).px(10.).py(6.));
    for (i, &value) in preview.choices(menu).iter().enumerate() {
        let checked = preview.current_choice(menu) == value;
        if value == "source" {
            panel = panel.child(
                col()
                    .h(7.)
                    .w_full()
                    .center()
                    .child(el().w_full().h(1.).fill(p.border)),
            );
        }
        let title = caption(s, value);
        panel = panel.child(
            row()
                .w_full()
                .h(32.)
                .px(10.)
                .center_y()
                .radius(6.)
                .role("menuitem")
                .key(format!("preview-option-{value}"))
                .fill(if i == active {
                    p.accent_soft
                } else {
                    Color::TRANSPARENT
                })
                .label(title)
                .checked(checked)
                .child(label(title, 13., 450., p.text).grow(1.).max_lines(1))
                .child(icon(
                    if checked { "check" } else { "" },
                    16.,
                    p.accent_strong,
                ))
                .on_hover(move |s: &mut State| {
                    if let Some(preview) = &mut s.preview {
                        preview.menu = Some((menu, i));
                    }
                })
                .on_press(move |s: &mut State| s.choose_preview_option(i)),
        );
    }
    overlay.child(panel)
}
