use std::time::{Duration, Instant};

use rune::{
    Align, Cx, El, Key, KeyEvent, ScrollSpec, TextEdit, TextStyle, Tx, col, el, row, text_input,
};
use rune_kit::{CodeEditor, CodeView, Kit};
use serde::Deserialize;
use serde_json::{Value, json};

use super::{
    ButtonStyle, Palette, State, app_icon, button, c, icon, label, picker, toolbar_button,
};
use crate::motion::MotionExt;
use crate::{Host, Preview};

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Snapshot {
    source_id: u64,
    kind: String,
    text: Option<String>,
    image: Option<String>,
    plain_copy: bool,
}

#[derive(Default, PartialEq, Eq)]
enum Phase {
    #[default]
    Loading,
    Editing,
    Saving,
    Copying,
    SaveFailed,
    CopyFailed,
    Saved,
}

#[derive(Clone, Copy, Default, PartialEq, Eq)]
enum Mode {
    #[default]
    Edit,
    Preview,
    Split,
    Diff,
}

#[derive(Default)]
pub(super) struct Editor {
    snapshot: Option<Snapshot>,
    text: TextEdit,
    pub(super) image: super::image_editor::ImageEditor,
    phase: Phase,
    saved_id: Option<u64>,
    copy_after_save: bool,
    error: String,
    close_confirm: bool,
    pub(super) access_locked: bool,
    access_pending: bool,
    last_access: Option<Instant>,
    closing: bool,
    preview: Option<Preview>,
    preview_source: String,
    preview_generation: u64,
    preview_error: String,
    render_limited: bool,
    preview_width: u32,
    scale: f32,
    dark: bool,
    markdown: bool,
    crlf: bool,
    scroll: [rune::ScrollPos; 3],
    mode: Mode,
    no_wrap: bool,
    ignore_whitespace: bool,
    sync_scroll: bool,
    split_ratio: Option<f32>,
    diff_index: usize,
    show_find: bool,
    find: TextEdit,
    replacement: TextEdit,
}

impl Editor {
    pub(super) fn load(&mut self, host: &Host) {
        self.phase = Phase::Loading;
        self.error.clear();
        self.closing = false;
        host.call("editor-snapshot", "clipboard_editor_snapshot", Value::Null);
    }

    pub(super) fn hidden(&mut self) {
        self.access_locked = true;
        self.preview_generation = self.preview_generation.wrapping_add(1);
        self.preview = None;
        self.image.hidden();
    }

    pub(super) fn resume(&mut self, host: &Host) {
        self.last_access = None;
        self.access_pending = false;
        self.tick(host);
    }

    fn busy(&self) -> bool {
        matches!(self.phase, Phase::Saving | Phase::Copying)
    }

    pub(super) fn frozen(&self) -> bool {
        self.access_locked || self.saved_id.is_some() || self.busy()
    }

    fn dirty(&self) -> bool {
        self.snapshot.as_ref().is_some_and(|snap| {
            if snap.kind == "image" {
                self.image.dirty()
            } else {
                snap.text.as_deref().unwrap_or_default() != self.text.text
            }
        })
    }

    fn has_draft(&self) -> bool {
        self.snapshot.as_ref().is_some_and(|snap| {
            if snap.kind == "image" {
                self.image.loaded()
            } else {
                !self.text.text.is_empty()
            }
        })
    }

    pub(super) fn request_close(&mut self, host: &Host) {
        if self.busy() || self.closing {
            return;
        }
        if self.saved_id.is_none() && self.dirty() {
            self.close_confirm = true;
        } else {
            self.close(host);
        }
    }

    fn close(&mut self, host: &Host) {
        self.closing = true;
        self.close_confirm = false;
        host.call("editor-close", "clipboard_editor_close", Value::Null);
    }

    fn save(&mut self, copy: bool, host: &Host) {
        if self.frozen() || !self.has_draft() {
            return;
        }
        self.error.clear();
        self.copy_after_save = copy;
        self.close_confirm = false;
        self.phase = Phase::Saving;
        if self
            .snapshot
            .as_ref()
            .is_some_and(|snap| snap.kind == "image")
        {
            if let Err(error) = self.image.save(host) {
                self.fail_save(error);
            }
        } else {
            let content = if self.crlf {
                self.text.text.replace("\r\n", "\n").replace('\n', "\r\n")
            } else {
                self.text.text.clone()
            };
            host.call(
                "editor-save",
                "clipboard_editor_save",
                json!({"draft": { "kind":"text", "content": content }}),
            );
        }
    }

    pub(super) fn fail_save(&mut self, error: String) {
        self.phase = Phase::SaveFailed;
        self.error = error;
    }

    fn copy(&mut self, host: &Host) {
        if self.access_locked || self.saved_id.is_none() || self.phase == Phase::Copying {
            return;
        }
        self.error.clear();
        self.phase = Phase::Copying;
        host.call("editor-copy", "clipboard_editor_copy", Value::Null);
    }

    pub(super) fn tick(&mut self, host: &Host) {
        if !self.access_pending
            && self
                .last_access
                .is_none_or(|time| time.elapsed() >= Duration::from_secs(1))
        {
            self.access_pending = true;
            self.last_access = Some(Instant::now());
            host.call("editor-access", "clipboard_editor_access", Value::Null);
        }
        if self.preview_source != self.text.text && matches!(self.mode, Mode::Preview | Mode::Split)
        {
            self.request_preview(host);
        }
    }

    pub(super) fn resize(&mut self, value: &Value, host: &Host) {
        let width = value["width"]
            .as_f64()
            .or_else(|| value["size"][0].as_f64());
        let scale = value["scaleFactor"]
            .as_f64()
            .or_else(|| value["scale"].as_f64());
        if let Some(width) = width.filter(|w| w.is_finite() && *w > 0.0) {
            self.preview_width = width.round() as u32;
            self.scale = scale.filter(|s| s.is_finite() && *s > 0.0).unwrap_or(1.0) as f32;
            self.request_preview(host);
        }
    }

    pub(super) fn set_dark(&mut self, dark: bool, host: &Host) {
        if self.dark != dark {
            self.dark = dark;
            self.request_preview(host);
        }
    }

    fn request_preview(&mut self, host: &Host) {
        if self.access_locked
            || !matches!(self.mode, Mode::Preview | Mode::Split)
            || self.snapshot.is_none()
        {
            return;
        }
        self.preview_generation = self.preview_generation.wrapping_add(1);
        self.preview_source.clone_from(&self.text.text);
        host.call(
            format!("editor-html:{}", self.preview_generation),
            "clipboard_editor_preview",
            json!({
                "source": self.text.text,
                "format": if self.markdown { "markdown" } else { "text" },
            }),
        );
    }

    fn set_mode(&mut self, mode: Mode, host: &Host) {
        self.mode = mode;
        self.diff_index = 0;
        self.request_preview(host);
    }

    pub(super) fn painted(&mut self, tag: String, result: Result<Preview, String>, host: &Host) {
        if tag.starts_with("image-mark:") {
            if let Err(error) = self.image.painted(&tag, result, host) {
                self.fail_save(error);
            }
            return;
        }
        if self.access_locked || generation(&tag, "editor-html:") != Some(self.preview_generation) {
            return;
        }
        match result {
            Ok(preview) => {
                self.preview = Some(preview);
                self.preview_error.clear();
            }
            Err(error) => self.preview_error = error,
        }
    }

    pub(super) fn reply(&mut self, tag: String, result: Result<Value, String>, host: &Host) {
        if let Some(sequence) = generation(&tag, "editor-html:") {
            if sequence != self.preview_generation || self.access_locked {
                return;
            }
            match result {
                Ok(value) => {
                    self.render_limited = value["renderLimited"].as_bool().unwrap_or_default();
                    self.preview_error.clear();
                    if let Some(html) = value["safeHtml"].as_str() {
                        let available = self.preview_width.max(360) as f32;
                        let width = if self.mode == Mode::Split {
                            available * (1.0 - self.split_ratio.unwrap_or(0.5)) - 46.0
                        } else {
                            available - 56.0
                        };
                        host.render_html(
                            tag,
                            html.to_owned(),
                            width.clamp(180.0, 7560.0) as u32,
                            4500,
                            self.dark,
                            self.scale.max(1.0),
                        );
                    } else {
                        self.preview = None;
                    }
                }
                Err(error) => self.preview_error = error,
            }
            return;
        }
        match tag.as_str() {
            "editor-access" => {
                self.access_pending = false;
                let locked = result.is_err();
                if locked && !self.access_locked {
                    self.preview_generation = self.preview_generation.wrapping_add(1);
                    self.preview = None;
                }
                let unlocked = !locked && self.access_locked;
                self.access_locked = locked;
                if unlocked {
                    self.request_preview(host);
                }
            }
            "editor-snapshot" => match result.and_then(|value| {
                serde_json::from_value::<Snapshot>(value).map_err(|err| err.to_string())
            }) {
                Ok(mut snap) => {
                    self.markdown = snap.text.as_ref().is_some_and(|body| {
                        body.lines().any(|line| {
                            line.starts_with("# ")
                                || line.starts_with("## ")
                                || line.starts_with("- ")
                                || line.starts_with("* ")
                                || line.starts_with("```")
                        })
                    });
                    if let Some(source) = snap.image.take()
                        && let Err(error) = self.image.load(&source)
                    {
                        self.error = error;
                        return;
                    }
                    let text = snap
                        .text
                        .as_deref()
                        .unwrap_or_default()
                        .replace("\r\n", "\n");
                    self.crlf = snap
                        .text
                        .as_ref()
                        .is_some_and(|source| source.contains("\r\n"));
                    if snap.text.is_some() {
                        snap.text = Some(text.clone());
                    }
                    self.text.replace_text(text);
                    self.text.set_caret(0);
                    self.snapshot = Some(snap);
                    self.phase = Phase::Editing;
                    self.sync_scroll = true;
                }
                Err(error) => self.error = error,
            },
            "editor-save" => match result {
                Ok(value) if value.as_u64().is_some() => {
                    self.saved_id = value.as_u64();
                    if self.copy_after_save {
                        self.copy(host);
                    } else {
                        self.phase = Phase::Saved;
                        self.close(host);
                    }
                }
                Ok(_) => self.fail_save("无法读取已保存条目".into()),
                Err(error) => self.fail_save(error),
            },
            "editor-copy" => match result {
                Ok(_) => {
                    self.phase = Phase::Saved;
                    self.close(host);
                }
                Err(error) => {
                    self.phase = Phase::CopyFailed;
                    self.error = error;
                }
            },
            "editor-close" => match result {
                Ok(_) => host.hide(),
                Err(error) => {
                    self.closing = false;
                    self.error = error;
                }
            },
            _ => {}
        }
    }

    pub(super) fn key(&mut self, ev: &KeyEvent, tx: &mut Tx, host: &Host) -> bool {
        if ev.is_command('w') {
            self.request_close(host);
            return true;
        }
        if ev.is_command('s')
            || ((ev.mods.logo || ev.mods.ctrl || ev.mods.cmd) && ev.key == Key::Enter)
        {
            self.save(ev.mods.shift || ev.key == Key::Enter, host);
            return true;
        }
        if ev.key == Key::Escape && self.close_confirm {
            self.close_confirm = false;
            return true;
        }
        if self.snapshot.as_ref().is_some_and(|s| s.kind == "image") {
            return self.image.key(ev, self.frozen());
        }
        if ev.is_command('c')
            && !self.access_locked
            && let Some(selection) = self
                .preview
                .as_ref()
                .and_then(|frame| frame.selection.as_deref())
                .filter(|text| !text.is_empty())
        {
            tx.copy(selection);
            return true;
        }
        if ev.is_command('f') {
            self.show_find = true;
            tx.focus("editor-search", true);
            return true;
        }
        if ev.key == Key::Escape && self.show_find {
            self.show_find = false;
            return true;
        }
        false
    }

    fn find_next(&mut self, reverse: bool, tx: &mut Tx) {
        if self.find.text.is_empty() {
            return;
        }
        let (start, end) = self.text.range();
        let needle = &self.find.text;
        let haystack = &self.text.text;
        let matched = if reverse {
            haystack[..start]
                .rfind(needle)
                .or_else(|| haystack.rfind(needle))
        } else {
            haystack[end..]
                .find(needle)
                .map(|i| i + end)
                .or_else(|| haystack.find(needle))
        };
        if let Some(i) = matched {
            self.text.set_selection(i, i + needle.len());
            tx.focus("input", true);
        }
    }

    fn replace_matches(&mut self, all: bool, tx: &mut Tx) {
        if self.frozen() || self.find.text.is_empty() {
            return;
        }
        if all {
            let new = self
                .text
                .text
                .replace(&self.find.text, &self.replacement.text);
            self.text.replace_text_recorded(new);
        } else {
            let (start, end) = self.text.range();
            if self.text.text[start..end] == self.find.text {
                self.text.insert(&self.replacement.text);
            }
            self.find_next(false, tx);
        }
    }

    fn format_selection(&mut self, prefix: &str, suffix: &str) {
        if self.frozen() {
            return;
        }
        let (start, end) = self.text.range();
        let selected = &self.text.text[start..end];
        let content = format!("{prefix}{selected}{suffix}");
        let caret = start + prefix.len();
        self.text.insert(&content);
        self.text.set_caret(caret);
    }

    fn hunks(&self) -> Vec<Hunk> {
        diff(
            self.snapshot
                .as_ref()
                .and_then(|s| s.text.as_deref())
                .unwrap_or_default(),
            &self.text.text,
            self.ignore_whitespace,
        )
    }

    fn restore(&mut self, hunk: Hunk) {
        if self.frozen() {
            return;
        }
        self.text.set_selection(hunk.after_start, hunk.after_end);
        self.text.insert(&hunk.before);
        self.diff_index = self.diff_index.saturating_sub(1);
    }
}

fn generation(tag: &str, prefix: &str) -> Option<u64> {
    tag.strip_prefix(prefix)?.parse().ok()
}

#[derive(Clone)]
struct Hunk {
    line: usize,
    before: String,
    before_start: usize,
    before_end: usize,
    after_start: usize,
    after_end: usize,
}

fn diff(original: &str, current: &str, ignore_whitespace: bool) -> Vec<Hunk> {
    let original = original.replace("\r\n", "\n");
    let a: Vec<_> = original.split_inclusive('\n').collect();
    let b: Vec<_> = current.split_inclusive('\n').collect();
    let offsets = |lines: &[&str]| {
        std::iter::once(0)
            .chain(lines.iter().scan(0, |pos, line| {
                *pos += line.len();
                Some(*pos)
            }))
            .collect::<Vec<_>>()
    };
    let a_offsets = offsets(&a);
    let b_offsets = offsets(&b);
    let sa: Vec<String>;
    let sb: Vec<String>;
    let (ca, cb): (Vec<&str>, Vec<&str>) = if ignore_whitespace {
        let normalized = |line: &&str| line.chars().filter(|ch| !ch.is_whitespace()).collect();
        sa = a.iter().map(normalized).collect();
        sb = b.iter().map(normalized).collect();
        (
            sa.iter().map(String::as_str).collect(),
            sb.iter().map(String::as_str).collect(),
        )
    } else {
        (a.clone(), b.clone())
    };
    let (mut i, mut j) = (0, 0);
    let mut hunks = Vec::new();
    while i < a.len() || j < b.len() {
        if i < a.len() && j < b.len() && ca[i] == cb[j] {
            i += 1;
            j += 1;
            continue;
        }
        // Find the next matching line in a bounded neighborhood. Large rewrites stay one chunk.
        let limit = 32;
        let mut sync = None;
        for distance in 1..=limit {
            sync = (0..=distance).find_map(|x| {
                let ni = i + x;
                let nj = j + distance - x;
                (ni < a.len() && nj < b.len() && ca[ni] == cb[nj]).then_some((ni, nj))
            });
            if sync.is_some() {
                break;
            }
        }
        let (ni, nj) = sync.unwrap_or((a.len(), b.len()));
        hunks.push(Hunk {
            line: j + 1,
            before: a[i..ni].concat(),
            before_start: a_offsets[i],
            before_end: a_offsets[ni],
            after_start: b_offsets[j],
            after_end: b_offsets[nj],
        });
        (i, j) = (ni, nj);
    }
    hunks
}

pub(super) fn view(s: &State, p: Palette, cx: &mut Cx<State>) -> El {
    let e = &s.editor;
    let width = cx.window_width();
    let image = e.snapshot.as_ref().is_some_and(|snap| snap.kind == "image");
    let committed = e.saved_id.is_some();
    let busy = e.busy();
    let header = row()
        .w_full()
        .shrink_by(0.0)
        .px(24.0)
        .h(78.0)
        .gap(13.0)
        .center_y()
        .border_sides([0.0, 0.0, 1.0, 0.0], p.border)
        .child(app_icon(43.0))
        .child(
            col()
                .gap(5.0)
                .grow(1.0)
                .child(label(
                    if image {
                        "编辑图片"
                    } else {
                        "编辑文本"
                    },
                    18.0,
                    650.0,
                    p.text,
                ))
                .child(label(
                    format!(
                        "剪贴板工作台   ·   原记录 #{}",
                        e.snapshot
                            .as_ref()
                            .map(|x| x.source_id.to_string())
                            .unwrap_or_else(|| "—".into())
                    ),
                    12.0,
                    400.0,
                    p.secondary,
                )),
        )
        .child(
            row()
                .gap(7.0)
                .center_y()
                .child(if committed {
                    icon("CheckCircle", 16.0, p.success)
                } else {
                    el().size(6.0, 6.0).radius(3.0).fill(p.accent)
                })
                .child(label(
                    if committed {
                        "已保存"
                    } else if e.dirty() {
                        "有未保存的修改"
                    } else {
                        "独立草稿"
                    },
                    12.0,
                    500.0,
                    p.secondary,
                )),
        );
    let mut shell = col()
        .key("clipboard-editor")
        .w_full()
        .h_full()
        .fill(p.surface)
        .child(header);
    if e.phase == Phase::Loading {
        let loading = if e.error.is_empty() {
            "正在加载原始内容…"
        } else {
            super::image_editor::error_text(&e.error)
        };
        let mut status = col()
            .grow(1.0)
            .w_full()
            .min_h(0.0)
            .center()
            .gap(16.0)
            .child(label(
                if e.error.is_empty() { "◌" } else { "⚠" },
                30.0,
                500.0,
                if e.error.is_empty() {
                    p.accent
                } else {
                    p.danger
                },
            ))
            .child(
                label(loading, 14.0, 500.0, p.secondary)
                    .wrap()
                    .align(Align::Center),
            );
        if !e.error.is_empty() {
            status = status.child(button("重新加载", ButtonStyle::Primary, true, p, |s| {
                s.editor.load(&s.host)
            }));
        }
        return shell.child(status);
    }
    if e.snapshot.as_ref().is_some_and(|snap| snap.plain_copy) {
        shell = shell.child(notice(
            "正在编辑纯文本副本。富文本样式、链接格式和嵌入图片不会保留，原记录保持不变。",
            p.accent_soft,
            p.text,
        ));
    }
    if !e.error.is_empty() {
        let message = if e.phase == Phase::SaveFailed {
            format!(
                "保存失败，草稿仍然保留\n{}",
                super::image_editor::error_text(&e.error)
            )
        } else if e.phase == Phase::CopyFailed {
            format!("已保存为新条目，但未能复制\n{}", e.error)
        } else {
            e.error.clone()
        };
        shell = shell.child(notice(
            message,
            if e.phase == Phase::CopyFailed {
                p.warning_soft
            } else {
                p.danger_soft
            },
            if e.phase == Phase::CopyFailed {
                p.warning
            } else {
                p.danger
            },
        ));
    }
    let body = if e.access_locked {
        col()
            .grow(1.0)
            .min_h(0.0)
            .w_full()
            .center()
            .gap(11.0)
            .fill(p.soft)
            .child(label("⚠", 32.0, 500.0, p.warning))
            .child(label("剪贴板已锁定", 20.0, 700.0, p.text))
            .child(label(
                "确认本机用户身份后，可继续编辑当前草稿。",
                13.0,
                400.0,
                p.secondary,
            ))
    } else if image {
        super::image_editor::view(s, p, cx)
    } else {
        text_editor(s, p, width)
    };
    let status = if e.phase == Phase::Saving {
        "正在保存为新条目…".into()
    } else if e.phase == Phase::Copying {
        "已保存，正在复制…".into()
    } else if let Some(id) = e.saved_id {
        format!("新条目 #{id} 已保存，原记录保留")
    } else {
        "保存为新条目，保留原记录".into()
    };
    let mut footer = row()
        .w_full()
        .shrink_by(0.0)
        .px(24.0)
        .h(78.0)
        .gap(10.0)
        .center_y()
        .border_sides([1.0, 0.0, 0.0, 0.0], p.border)
        .child(
            row()
                .grow(1.0)
                .min_w(0.0)
                .center_y()
                .gap(8.0)
                .child(icon(
                    if busy {
                        "SpinnerGap"
                    } else if committed {
                        "CheckCircle"
                    } else {
                        "FloppyDisk"
                    },
                    18.0,
                    p.secondary,
                ))
                .child(label(status, 12.0, 400.0, p.secondary).wrap()),
        );
    if committed {
        footer = footer.child(button("关闭", ButtonStyle::Secondary, !busy, p, |s| {
            s.editor.close(&s.host)
        }));
        if e.phase == Phase::CopyFailed {
            footer = footer.child(button(
                "重试复制",
                ButtonStyle::Primary,
                !e.access_locked,
                p,
                |s| s.editor.copy(&s.host),
            ));
        }
    } else {
        footer = footer.child(button("取消", ButtonStyle::Quiet, !busy, p, |s| {
            s.editor.request_close(&s.host)
        }));
        if e.phase == Phase::SaveFailed {
            footer = footer.child(button(
                if e.copy_after_save {
                    "重试保存并复制"
                } else {
                    "重试保存"
                },
                ButtonStyle::Primary,
                !e.access_locked && e.has_draft(),
                p,
                |s| s.editor.save(s.editor.copy_after_save, &s.host),
            ));
        } else {
            footer = footer
                .child(
                    button(
                        "仅保存",
                        ButtonStyle::Secondary,
                        !e.frozen() && e.has_draft(),
                        p,
                        |s| s.editor.save(false, &s.host),
                    )
                    .h(38.0)
                    .px(17.0),
                )
                .child(save_button(
                    if busy {
                        "处理中…"
                    } else {
                        "保存并复制"
                    },
                    !e.frozen() && e.has_draft(),
                    p,
                    |s| s.editor.save(true, &s.host),
                ));
        }
    }
    shell = shell.child(body).child(footer);
    if e.close_confirm {
        shell = shell.child(modal(
            p,
            "保存这次修改？",
            "当前草稿尚未保存。保存后会新增一条记录，原记录仍会保留。",
            row()
                .w_full()
                .gap(8.0)
                .justify_end()
                .child(button(
                    "继续编辑",
                    ButtonStyle::Secondary,
                    true,
                    p,
                    |s| s.editor.close_confirm = false,
                ))
                .child(button("放弃修改", ButtonStyle::Danger, true, p, |s| {
                    s.editor.close(&s.host)
                }))
                .child(button(
                    "保存并关闭",
                    ButtonStyle::Primary,
                    !e.frozen() && e.has_draft(),
                    p,
                    |s| s.editor.save(false, &s.host),
                )),
        ));
    }
    shell
}

fn save_button(
    caption: &str,
    enabled: bool,
    p: Palette,
    action: impl Fn(&mut State) + 'static,
) -> El {
    let control = row()
        .h(38.0)
        .px(17.0)
        .gap(7.0)
        .center()
        .radius(9.0)
        .fill(p.accent)
        .label(caption)
        .child(icon("Copy", 17.0, rune::Color::WHITE))
        .child(label(caption, 13.0, 550.0, rune::Color::WHITE));
    if enabled {
        control
            .hover(c("#4f53e8"))
            .jelly()
            .on_press(action)
            .focusable(true)
    } else {
        control.disabled(true).opacity(0.45)
    }
}

pub(super) fn modal(p: Palette, title: &str, caption: &str, actions: El) -> El {
    col()
        .pin(Some(0.0), Some(0.0), Some(0.0), Some(0.0))
        .transition(rune::Transition::none())
        .fill(p.backdrop)
        .center()
        .occludes(true)
        .child(
            col()
                .w(435.0)
                .sheet_in()
                .max_w(460.0)
                .padding(24.0)
                .gap(14.0)
                .radius(16.0)
                .fill(p.surface)
                .border(1.0, p.strong_border)
                .child(
                    el().size(43.0, 43.0)
                        .radius(12.0)
                        .center()
                        .fill(p.accent_soft)
                        .child(label("✎", 24.0, 500.0, p.accent)),
                )
                .child(label(title, 19.0, 700.0, p.text))
                .child(label(caption, 13.0, 400.0, p.secondary).w_full().wrap())
                .child(actions),
        )
}

pub(super) fn notice(text: impl Into<String>, fill: rune::Color, color: rune::Color) -> El {
    row()
        .w_full()
        .px(24.0)
        .py(10.0)
        .fill(fill)
        .child(label(text, 12.0, 500.0, color).w_full().wrap())
}

fn field(edit: &TextEdit, title: &str, p: Palette) -> El {
    text_input(edit, TextStyle::new(13.0, 400.0))
        .single_line()
        .px(8.0)
        .h(30.0)
        .radius(6.0)
        .fill(p.surface)
        .border(1.0, p.strong_border)
        .color(p.text)
        .label(title)
        .placeholder(title, p.muted)
}

fn toggle(caption: &str, checked: bool, p: Palette, action: impl Fn(&mut State) + 'static) -> El {
    let check = el()
        .size(13.0, 13.0)
        .tint_motion()
        .radius(3.0)
        .center()
        .border(1.0, if checked { p.accent } else { p.strong_border });
    row()
        .h(30.0)
        .center_y()
        .gap(5.0)
        .role("checkbox")
        .checked(checked)
        .label(caption)
        .focusable(true)
        .on_press(action)
        .child(if checked {
            check
                .fill(p.accent)
                .child(icon("Check", 10.0, rune::Color::WHITE))
        } else {
            check.fill(p.surface)
        })
        .child(label(caption, 12.0, 400.0, p.secondary))
}

fn text_editor(s: &State, p: Palette, window_width: f32) -> El {
    let e = &s.editor;
    let frozen = e.frozen();
    let edit = e.mode != Mode::Preview;
    let mut tabs = row()
        .role("tablist")
        .gap(3.0)
        .padding(3.0)
        .radius(10.0)
        .fill(p.sunken);
    for (mode, name) in [
        (Mode::Edit, "编辑"),
        (Mode::Preview, "预览"),
        (Mode::Split, "左右对照"),
        (Mode::Diff, "修改对比"),
    ] {
        let active = e.mode == mode;
        let mut tab = row()
            .key(name)
            .h(32.0)
            .px(if window_width <= 800.0 { 11.0 } else { 16.0 })
            .center()
            .radius(7.0)
            .role("tab")
            .checked(active)
            .label(name)
            .focusable(true)
            .hover(if active {
                rune::Color::TRANSPARENT
            } else {
                p.hover
            })
            .jelly()
            .on_press(move |s: &mut State| s.editor.set_mode(mode, &s.host));
        if active {
            // While the highlight moves through adjacent tabs it belongs below their text.
            tab = tab.paint_order(-1).child(
                el().key("editor-mode-selection")
                    .pin(Some(0.0), Some(0.0), Some(0.0), Some(0.0))
                    .matched("editor-mode")
                    .matched_in_place()
                    .matched_motion(rune::Spring::new(0.23, 0.09))
                    .radius(7.0)
                    .fill(p.surface)
                    .a11y_hidden(),
            );
        }
        tabs = tabs.child(
            tab.child(
                label(
                    name,
                    13.0,
                    if active { 600.0 } else { 400.0 },
                    if active {
                        c(if p.dark { "#a7aaff" } else { "#4f53e8" })
                    } else {
                        p.secondary
                    },
                )
                .key("editor-mode-label"),
            ),
        );
    }
    let toolbar = row()
        .w_full()
        .h(52.0)
        .shrink_by(0.0)
        .px(24.0)
        .gap(8.0)
        .center_y()
        .justify_between()
        .border_sides([0.0, 0.0, 1.0, 0.0], p.border)
        .child(tabs)
        .child(if frozen {
            label(
                if e.markdown {
                    "Markdown · 只读"
                } else {
                    "纯文本 · 只读"
                },
                12.0,
                400.0,
                p.muted,
            )
        } else {
            picker(
                p,
                "editor-text-format",
                &["纯文本", "Markdown"],
                usize::from(e.markdown),
                true,
                |s, index| {
                    s.editor.markdown = index == 1;
                    s.editor.request_preview(&s.host);
                },
            )
            .label("文本格式")
        });
    let mut sub = row()
        .w_full()
        .min_h(45.0)
        .shrink_by(0.0)
        .px(22.0)
        .gap(7.0)
        .center_y()
        .border_sides([0.0, 0.0, 1.0, 0.0], p.border);
    if edit && !frozen {
        sub = sub
            .child(
                toolbar_button("", "ArrowCounterClockwise", 18.0, true, p, |s| {
                    s.editor.text.undo()
                })
                .label("撤销"),
            )
            .child(
                toolbar_button("", "ArrowClockwise", 18.0, true, p, |s| {
                    s.editor.text.redo()
                })
                .label("重做"),
            )
            .child(el().size(1.0, 20.0).fill(p.border));
        if e.markdown {
            for (name, caption, marker, suffix) in [
                ("TextB", "粗体", "**", "**"),
                ("TextItalic", "斜体", "*", "*"),
                ("LinkSimple", "链接", "[", "](https://)"),
                ("ListBullets", "列表", "- ", ""),
                ("Code", "代码", "`", "`"),
            ] {
                sub = sub.child(
                    toolbar_button("", name, 18.0, true, p, move |s| {
                        s.editor.format_selection(marker, suffix)
                    })
                    .label(caption),
                );
            }
        }
    }
    if edit {
        sub = sub
            .child(toolbar_button(
                if frozen { "查找" } else { "查找与替换" },
                "MagnifyingGlass",
                16.0,
                true,
                p,
                |s| s.editor.show_find = !s.editor.show_find,
            ))
            .child(toggle("自动换行", !e.no_wrap, p, |s| {
                s.editor.no_wrap = !s.editor.no_wrap
            }));
    }
    if e.mode == Mode::Split {
        sub = sub.child(toggle("同步滚动", e.sync_scroll, p, |s| {
            s.editor.sync_scroll = !s.editor.sync_scroll
        }));
    }
    let hunks = if e.mode == Mode::Diff {
        e.hunks()
    } else {
        Vec::new()
    };
    if e.mode == Mode::Diff {
        let count = hunks.len();
        sub = sub
            .child(toggle("忽略空白", e.ignore_whitespace, p, |s| {
                s.editor.ignore_whitespace = !s.editor.ignore_whitespace;
                s.editor.diff_index = 0;
            }))
            .child(el().grow(1.0))
            .child(label(format!("{count} 处修改"), 12.0, 400.0, p.accent))
            .child(
                toolbar_button("", "CaretUp", 16.0, count > 0, p, move |s| {
                    s.editor.diff_index = (s.editor.diff_index.min(count - 1) + count - 1) % count
                })
                .label("上一处修改"),
            )
            .child(
                toolbar_button("", "CaretDown", 16.0, count > 0, p, move |s| {
                    s.editor.diff_index = (s.editor.diff_index.min(count - 1) + 1) % count
                })
                .label("下一处修改"),
            );
    }
    let mut root = col()
        .w_full()
        .grow(1.0)
        .min_h(0.0)
        .child(toolbar)
        .child(sub);
    if e.show_find && edit {
        let mut search = row()
            .key("editor-find-bar")
            .fold_in()
            .w_full()
            .px(24.0)
            .py(6.0)
            .center_y()
            .gap(6.0)
            .fill(p.soft)
            .child(
                field(&e.find, "查找", p)
                    .w(140.0)
                    .key("editor-search")
                    .on_edit(|s: &mut State| &mut s.editor.find)
                    .on_submit(|s: &mut State, tx| s.editor.find_next(false, tx)),
            )
            .child(
                button("上一处", ButtonStyle::Quiet, true, p, |_| {})
                    .on_press(|s: &mut State, tx: &mut Tx| s.editor.find_next(true, tx)),
            )
            .child(
                button("下一处", ButtonStyle::Quiet, true, p, |_| {})
                    .on_press(|s: &mut State, tx: &mut Tx| s.editor.find_next(false, tx)),
            );
        if !frozen {
            search = search
                .child(
                    field(&e.replacement, "替换为", p)
                        .w(140.0)
                        .on_edit(|s: &mut State| &mut s.editor.replacement),
                )
                .child(
                    button("替换", ButtonStyle::Secondary, true, p, |_| {})
                        .on_press(|s: &mut State, tx: &mut Tx| s.editor.replace_matches(false, tx)),
                )
                .child(
                    button("全部替换", ButtonStyle::Secondary, true, p, |_| {})
                        .on_press(|s: &mut State, tx: &mut Tx| s.editor.replace_matches(true, tx)),
                );
        }
        root = root.child(search.child(button("×", ButtonStyle::Quiet, true, p, |s| {
            s.editor.show_find = false
        })));
    }
    let style = TextStyle::new(14.0, 400.0)
        .family(rune::Family::SystemMono)
        .lh(26.6);
    let mut kit = Kit::neutral(p.dark);
    kit.c.bg_base = p.surface;
    kit.c.layer_01 = p.soft;
    kit.c.text_base = p.text;
    kit.c.text_muted = p.muted;
    kit.c.hover = c(if p.dark { "#38a9cb" } else { "#43c8e6" }).alpha(0.08);
    let source_width = match e.mode {
        Mode::Split => window_width * e.split_ratio.unwrap_or(0.5),
        Mode::Diff => window_width / 2.0,
        _ => window_width,
    };
    let lines = e.text.text.bytes().filter(|byte| *byte == b'\n').count() + 1;
    let gutter_width = 20.0 + 8.0 * lines.ilog10() as f32;
    let draft = || {
        let mut input = CodeEditor::new(&e.text)
            .key("editor-text")
            .label("草稿")
            .style(style)
            .padding(16.0, 20.0)
            .width(Some(source_width))
            .wrap_width((!e.no_wrap).then_some((source_width - gutter_width - 32.0).max(1.0)))
            .plain()
            .rows(1)
            .wrap(!e.no_wrap)
            .read_only(frozen)
            .line_numbers(true)
            .highlight_active_line(true)
            .gutter_width(gutter_width)
            .line_fills(
                hunks
                    .iter()
                    .filter(|hunk| hunk.after_end > hunk.after_start)
                    .map(|hunk| {
                        rune::LineFill::new(hunk.after_start, hunk.after_end)
                            .bg(p.success.alpha(0.13))
                            .radius(0.0)
                    }),
            )
            .line_fills_include_gutter(true);
        if e.markdown {
            input = input.spans(markdown_spans(&e.text.text, p));
        }
        if !frozen {
            input =
                input
                    .on_edit(|s: &mut State| &mut s.editor.text)
                    .on_change(|s: &mut State, _| {
                        if s.editor.phase == Phase::SaveFailed {
                            s.editor.phase = Phase::Editing;
                            s.editor.error.clear();
                        }
                        if let Some(frame) = &mut s.editor.preview {
                            frame.selection = None;
                        }
                    });
        }
        el().w_full()
            .grow(1.0)
            .min_h(0.0)
            .clip_soft(0.0)
            .child(
                el().absolute(0.0, 0.0)
                    .w(gutter_width)
                    .h_full()
                    .fill(p.soft),
            )
            .child(
                col()
                    .key("editor-draft-scroll")
                    .w_full()
                    .h_full()
                    .min_h(0.0)
                    .scroll(ScrollSpec::default())
                    .on_scroll_offset_state(|s: &mut State, position, tx| {
                        sync_scroll(s, 0, position, tx)
                    })
                    .child(input.build(&kit)),
            )
    };
    let preview = || {
        let mut body = col().w_full().padding(18.0).gap(8.0);
        if e.render_limited {
            body = body.child(notice(
                "内容较长，仅显示源文本。",
                p.warning_soft,
                p.warning,
            ));
        }
        if !e.preview_error.is_empty() {
            body = body.child(notice(&e.preview_error, p.danger_soft, p.danger));
        }
        if let Some(frame) = e
            .preview
            .as_ref()
            .filter(|_| !e.render_limited && e.preview_error.is_empty())
        {
            body = body.child(
                el().key("editor-html-frame")
                    .size(frame.width, frame.height)
                    .pixels(&frame.pixels)
                    .on_drag(|s: &mut State, drag, _| {
                        if !s.editor.access_locked {
                            s.host.select_html(
                                format!("editor-html:{}", s.editor.preview_generation),
                                (drag.start_x, drag.start_y),
                                (drag.x, drag.y),
                            );
                        }
                    }),
            );
        } else {
            body = body.child(
                label(&e.text.text, 14.0, 400.0, p.text)
                    .w_full()
                    .wrap()
                    .selectable(true),
            );
        }
        col()
            .key("editor-preview-scroll")
            .w_full()
            .grow(1.0)
            .min_h(0.0)
            .scroll(ScrollSpec::default())
            .on_scroll_offset_state(|s: &mut State, position, tx| sync_scroll(s, 1, position, tx))
            .fill(p.surface)
            .child(body)
    };
    let source_heading = || {
        pane_header(
            p,
            if frozen {
                "源文本 · 只读"
            } else {
                "源文本"
            },
            "编辑结果保存为新条目",
        )
    };
    let preview_heading = || {
        pane_header(
            p,
            if e.markdown {
                "Markdown 预览"
            } else {
                "纯文本预览"
            },
            "复制时仍使用源文本",
        )
    };
    let workspace = match e.mode {
        Mode::Edit => col()
            .w_full()
            .grow(1.0)
            .min_h(0.0)
            .child(source_heading())
            .child(draft()),
        Mode::Preview => col()
            .w_full()
            .grow(1.0)
            .min_h(0.0)
            .child(preview_heading())
            .child(preview()),
        Mode::Split => {
            let width = window_width * e.split_ratio.unwrap_or(0.5);
            row()
                .w_full()
                .grow(1.0)
                .min_h(0.0)
                .child(
                    col()
                        .w(width)
                        .min_w(0.0)
                        .h_full()
                        .child(source_heading())
                        .child(draft()),
                )
                .child(
                    el().w(5.0)
                        .h_full()
                        .fill(p.border)
                        .hover(p.accent_soft)
                        .focusable(true)
                        .label("调整两栏宽度")
                        .on_key(|s: &mut State, key, _| {
                            let offset = match key.key {
                                Key::Left => -0.05,
                                Key::Right => 0.05,
                                _ => return false,
                            };
                            s.editor.split_ratio = Some(
                                (s.editor.split_ratio.unwrap_or(0.5) + offset).clamp(0.25, 0.75),
                            );
                            s.editor.request_preview(&s.host);
                            true
                        })
                        .on_drag(move |s: &mut State, drag, _| {
                            if drag.phase == rune::Phase::Down {
                                drag.data = s.editor.split_ratio.unwrap_or(0.5);
                            }
                            s.editor.split_ratio = Some(
                                (drag.data + drag.dx / window_width.max(1.0)).clamp(0.25, 0.75),
                            );
                            if drag.phase == rune::Phase::Up {
                                s.editor.request_preview(&s.host);
                            }
                        }),
                )
                .child(
                    col()
                        .grow(1.0)
                        .min_w(0.0)
                        .h_full()
                        .child(preview_heading())
                        .child(preview()),
                )
        }
        Mode::Diff => {
            let original = e
                .snapshot
                .as_ref()
                .and_then(|s| s.text.as_deref())
                .unwrap_or_default();
            let mut baseline = col().w_full().padding(16.0).gap(6.0);
            if let Some(hunk) = hunks.get(e.diff_index.min(hunks.len().saturating_sub(1))) {
                let restore = hunk.clone();
                baseline = baseline
                    .child(
                        row()
                            .w_full()
                            .center_y()
                            .justify_between()
                            .gap(4.0)
                            .child(label(
                                format!("第 {} 行", hunk.line),
                                12.0,
                                650.0,
                                p.secondary,
                            ))
                            .child(button(
                                "↶ 恢复此处原文",
                                ButtonStyle::Secondary,
                                !frozen,
                                p,
                                move |s| s.editor.restore(restore.clone()),
                            )),
                    )
                    .child(notice(
                        if hunk.before.is_empty() {
                            "新增内容".into()
                        } else {
                            hunk.before.clone()
                        },
                        p.danger_soft,
                        p.danger,
                    ))
                    .child(notice(
                        &e.text.text[hunk.after_start..hunk.after_end],
                        p.accent_soft,
                        p.text,
                    ));
            }
            baseline = baseline.child(
                CodeView::new(original)
                    .key("editor-original")
                    .label("原文")
                    .style(style)
                    .padding(8.0, 8.0)
                    .wrap_width((!e.no_wrap).then_some((source_width - 86.0).max(1.0)))
                    .plain()
                    .rows(1)
                    .wrap(!e.no_wrap)
                    .line_numbers(true)
                    .gutter_width(38.0)
                    .line_fills(
                        hunks
                            .iter()
                            .filter(|hunk| hunk.before_end > hunk.before_start)
                            .map(|hunk| {
                                rune::LineFill::new(hunk.before_start, hunk.before_end)
                                    .bg(p.danger.alpha(0.13))
                                    .radius(0.0)
                            }),
                    )
                    .line_fills_include_gutter(true)
                    .build(&kit),
            );
            row()
                .w_full()
                .grow(1.0)
                .min_h(0.0)
                .child(
                    col()
                        .w(window_width / 2.0)
                        .min_w(0.0)
                        .h_full()
                        .fill(p.soft)
                        .border_sides([0.0, 1.0, 0.0, 0.0], p.border)
                        .child(pane_header(p, "原始内容", "只读"))
                        .child(
                            col()
                                .key("editor-original-scroll")
                                .w_full()
                                .grow(1.0)
                                .min_h(0.0)
                                .scroll(ScrollSpec::default())
                                .on_scroll_offset_state(|s: &mut State, position, tx| {
                                    sync_scroll(s, 2, position, tx)
                                })
                                .child(baseline),
                        ),
                )
                .child(
                    col()
                        .grow(1.0)
                        .min_w(0.0)
                        .h_full()
                        .child(pane_header(p, "当前草稿", ""))
                        .child(draft()),
                )
        }
    };
    let count = e.text.text.encode_utf16().count();
    root.child(workspace).child(
        row()
            .w_full()
            .h(32.0)
            .shrink_by(0.0)
            .px(18.0)
            .center_y()
            .justify_between()
            .fill(p.soft)
            .border_sides([1.0, 0.0, 0.0, 0.0], p.border)
            .child(label(
                format!("{count} 个字符 · {lines} 行"),
                11.0,
                400.0,
                p.secondary,
            ))
            .child(label(
                if e.mode == Mode::Diff {
                    "绿色为新增，红色为删除 · 恢复操作可撤销"
                } else {
                    "UTF-8 · 草稿尚未写入系统剪贴板"
                },
                11.0,
                400.0,
                p.secondary,
            )),
    )
}

fn pane_header(p: Palette, title: &str, hint: &str) -> El {
    row()
        .w_full()
        .min_h(33.0)
        .shrink_by(0.0)
        .px(20.0)
        .center_y()
        .justify_between()
        .fill(p.soft)
        .border_sides([0.0, 0.0, 1.0, 0.0], p.border)
        .child(label(title, 11.0, 500.0, p.secondary))
        .child(label(hint, 10.0, 400.0, p.muted))
}

fn sync_scroll(state: &mut State, pane: usize, position: rune::ScrollPos, tx: &mut Tx) {
    state.editor.scroll[pane] = position;
    tx.live_only();
    if !matches!(
        position.source,
        rune::ScrollSource::Direct | rune::ScrollSource::Momentum
    ) {
        return;
    }
    let (index, target) = match (state.editor.mode, pane) {
        (Mode::Split, 0) if state.editor.sync_scroll => (1, "editor-preview-scroll"),
        (Mode::Split, 1) if state.editor.sync_scroll => (0, "editor-draft-scroll"),
        (Mode::Diff, 0) => (2, "editor-original-scroll"),
        (Mode::Diff, 2) => (0, "editor-draft-scroll"),
        _ => return,
    };
    let other = state.editor.scroll[index];
    if position.max[1] > 0.0 && other.max[1] > 0.0 {
        let fraction = (position.offset[1] / position.max[1]).clamp(0.0, 1.0);
        tx.scroll_to_instant(target, other.offset[0], other.max[1] * fraction);
    }
}

fn markdown_spans(source: &str, p: Palette) -> Vec<rune::Span> {
    let mut result = Vec::new();
    let mut pos = 0;
    let mut fenced = false;
    for raw in source.split_inclusive('\n') {
        let line = raw.trim_end_matches('\n');
        let trimmed = line.trim_start();
        let start = pos + line.len() - trimmed.len();
        if trimmed.starts_with("```") || trimmed.starts_with("~~~") {
            fenced = !fenced;
            result.push(
                rune::Span::new(start, pos + line.len())
                    .bold()
                    .color(p.accent),
            );
        } else if fenced || trimmed.starts_with('>') {
            result.push(rune::Span::new(start, pos + line.len()).color(p.muted));
        } else if trimmed.starts_with('#') && trimmed.contains(' ') {
            result.push(
                rune::Span::new(start, pos + line.len())
                    .bold()
                    .color(p.accent),
            );
        } else {
            for (mark, color) in [
                ("**", p.accent),
                ("`", p.warning),
                ("[", p.accent),
                ("- ", p.accent),
            ] {
                for (offset, _) in line.match_indices(mark) {
                    result.push(
                        rune::Span::new(pos + offset, pos + offset + mark.len()).color(color),
                    );
                }
            }
        }
        pos += raw.len();
    }
    result
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn hidden_and_resumed_editor_retains_dirty_draft_and_requires_close_confirmation() {
        use super::super::tests::{call, window};
        let (mut state, received) = window("clipboard-editor-7");
        state.shown(Value::Null);
        call(&received, "clipboard_editor_snapshot");
        state.reply("editor-snapshot".into(), Ok(json!({ "sourceId": 7, "kind": "text", "text": "first\r\nsecond", "image": null, "plainCopy": false })));
        assert!(!state.editor.dirty());
        state.editor.text.replace_text_recorded("first\nchanged");
        state.hidden();
        state.shown(json!({"resume": true}));
        call(&received, "clipboard_editor_access");
        state.reply("editor-access".into(), Ok(Value::Null));
        assert_eq!(state.editor.text.text, "first\nchanged");
        state.event("close-requested", Value::Null);
        assert!(state.editor.close_confirm);
        assert!(received.try_recv().is_err());
        state.editor.save(true, &state.host);
        assert_eq!(
            call(&received, "clipboard_editor_save"),
            json!({"draft":{"kind":"text","content":"first\r\nchanged"}})
        );
        state.reply("editor-save".into(), Ok(json!(8)));
        call(&received, "clipboard_editor_copy");
        state.reply("editor-copy".into(), Err("system clipboard busy".into()));
        state.editor.copy(&state.host);
        call(&received, "clipboard_editor_copy");
        state.reply("editor-copy".into(), Ok(Value::Null));
        call(&received, "clipboard_editor_close");
        assert!(received.try_recv().is_err());
    }

    #[test]
    fn diff_range_restores_only_edited_line_with_unicode() {
        let before = "共同\r\n古い\r\n最後\r\n";
        let after = "共同\n新しい\n最後\n";
        let hunks = diff(before, after, false);
        assert_eq!(hunks.len(), 1);
        let hunk = &hunks[0];
        assert_eq!(&after[hunk.after_start..hunk.after_end], "新しい\n");
        assert_eq!(hunk.before, "古い\n");
        assert!(diff("c a\n", "ca \n", true).is_empty());
    }

    #[test]
    fn diff_scrolling_moves_both_panes_through_rune_runtime() {
        let mut state = State {
            label: "clipboard-editor-7".into(),
            ..State::default()
        };
        state.shown(Value::Null);
        let text = (1..=128).map(|i| format!("Line {i}\n")).collect::<String>();
        state.reply(
            "editor-snapshot".into(),
            Ok(json!({"sourceId": 7, "kind": "text", "text":text, "plainCopy":false})),
        );
        state.editor.set_mode(Mode::Diff, &state.host);
        let mut rt = rune::Runtime::new(
            state,
            super::super::view,
            (1100.0, 760.0),
            rune::Env {
                scale: 1.0,
                system_dark: false,
            },
        );
        rt.frame(0.0);
        rt.frame(1.0 / 60.0);
        rt.wheel(840.0, 380.0, -400.0);
        for step in 2..=25 {
            rt.frame(f64::from(step) / 60.0);
        }
        let draft = rt.scroll_offset_f64("editor-draft-scroll").unwrap().1;
        let original = rt.scroll_offset_f64("editor-original-scroll").unwrap().1;
        assert!(
            draft > 0.0 && original > 0.0,
            "draft={draft}, original={original}"
        );
    }
}
