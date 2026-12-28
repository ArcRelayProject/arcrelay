use std::time::{Duration, Instant};

use rune::{
    Align, Cx, El, Key, KeyEvent, ScrollSpec, TextEdit, TextStyle, Tx, col, el, row, text_input,
};
use rune_kit::{
    CodeEditor, CodeView, Kit,
    code_editor::{CodeLayoutHandle, gutter_width_for_lines},
};
use serde::Deserialize;
use serde_json::{Value, json};

use super::{
    ButtonStyle, EDITOR_BAR_HEIGHT, Palette, State, button, c, icon, label, picker, toolbar_button,
};
use crate::motion::MotionExt;
use crate::{Host, Preview};

pub(super) const FOOTER_HEIGHT: f32 = 54.0;
const PRIMARY_KEY: &str = if cfg!(target_os = "macos") {
    "⌘"
} else {
    "Ctrl"
};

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
    draft_height: f32,
    draft_layout: CodeLayoutHandle,
    original_layout: CodeLayoutHandle,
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
        if mode == Mode::Preview {
            self.show_find = false;
        }
        if let Some(frame) = &mut self.preview {
            frame.selection = None;
        }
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
                    self.text.focused = snap.kind == "text" && !self.access_locked;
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
        if self.access_locked || self.close_confirm || self.snapshot.is_none() {
            return false;
        }
        if ev.is_command('c')
            && matches!(self.mode, Mode::Preview | Mode::Split)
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
            self.set_find(true, tx, host);
            return true;
        }
        false
    }

    fn set_find(&mut self, show: bool, tx: &mut Tx, host: &Host) {
        if show && self.mode == Mode::Preview {
            self.set_mode(Mode::Edit, host);
        }
        self.show_find = show;
        // Hidden fields keep their model state when Rune unmounts the find bar.
        self.replacement.focused = false;
        self.find.focused = show;
        if show {
            let (start, end) = self.text.range();
            let selection = &self.text.text[start..end];
            if !selection.is_empty() && !selection.contains('\n') {
                self.find.replace_text(selection);
            }
            self.find.set_selection(0, self.find.text.len());
            tx.focus("editor-search", false);
        } else {
            tx.focus("editor-text", false);
        }
    }

    fn draft_changed(&mut self) {
        if self.phase == Phase::SaveFailed {
            self.phase = Phase::Editing;
            self.error.clear();
        }
        if let Some(frame) = &mut self.preview {
            frame.selection = None;
        }
    }

    fn find_next(&mut self, reverse: bool, tx: &mut Tx) {
        if self.find.text.is_empty() {
            return;
        }
        let (start, end) = self.text.range();
        let needle = &self.find.text;
        let haystack = &self.text.text;
        // Use the same non-overlapping matches for navigation, highlights and replacement.
        let mut matches = haystack.match_indices(needle).map(|(i, _)| i);
        let matched = if reverse {
            matches
                .clone()
                .take_while(|&i| i + needle.len() <= start)
                .last()
                .or_else(|| matches.last())
        } else {
            matches
                .clone()
                .find(|&i| i >= end)
                .or_else(|| matches.next())
        };
        if let Some(i) = matched {
            self.text.set_selection(i, i + needle.len());
            self.reveal_draft(i, tx);
        }
    }

    fn reveal_draft(&self, byte: usize, tx: &mut Tx) {
        if self.no_wrap
            && let Some(x) = self.draft_layout.x_for_byte(byte)
        {
            tx.scroll_to_x("input", (x - 40.).max(0.));
        }
        if let Some(y) = self.draft_layout.y_for_byte(byte) {
            tx.scroll_to_instant(
                "editor-draft-scroll",
                0.0,
                (y - self.draft_height / 3.0).max(0.0),
            );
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
            self.draft_changed();
        } else {
            let (start, end) = self.text.range();
            if self.text.text[start..end] != self.find.text {
                self.find_next(false, tx);
            }
            let (start, end) = self.text.range();
            if self.text.text[start..end] == self.find.text {
                self.text.insert(&self.replacement.text);
                self.draft_changed();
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
        self.draft_changed();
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
        self.draft_changed();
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
    let chrome = cx.chrome_insets();
    let image = e.snapshot.as_ref().is_some_and(|snap| snap.kind == "image");
    let mut shell = col()
        .key("clipboard-editor")
        .w_full()
        .h_full()
        .fill(p.surface);

    if e.access_locked || e.phase == Phase::Loading {
        let title = if image {
            "编辑图片"
        } else {
            "剪贴板编辑器"
        };
        shell = shell.child(title_bar(chrome, p).child(label(title, 14.0, 600.0, p.text)));
    } else if image {
        shell = shell.child(super::image_editor::toolbar(s, p, width, chrome));
    } else {
        shell = shell.child(text_toolbar(e, p, width, chrome));
    }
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
    let lines = if image || e.access_locked {
        None
    } else {
        Some(e.text.text.bytes().filter(|&b| b == b'\n').count() + 1)
    };
    let body = if e.access_locked {
        col()
            .grow(1.0)
            .min_h(0.0)
            .w_full()
            .center()
            .gap(11.0)
            .fill(p.soft)
            .child(icon("WarningCircle", 32.0, p.warning))
            .child(label("剪贴板已锁定", 20.0, 700.0, p.text))
            .child(label(
                "确认本机用户身份后，可继续编辑当前草稿。",
                13.0,
                400.0,
                p.secondary,
            ))
    } else if let Some(lines) = lines {
        text_editor(s, p, width, lines)
    } else {
        super::image_editor::view(s, p, cx)
    };
    shell = shell.child(body).child(footer(s, p, lines, cx));
    if image && !e.frozen() && !e.close_confirm {
        shell = super::image_editor::overlays(shell, &e.image, p);
    }
    if e.close_confirm {
        shell = shell.child(
            modal(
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
            )
            .modal(false, |s: &mut State| s.editor.close_confirm = false),
        );
    }
    shell
}

pub(super) fn title_bar(chrome: rune::ChromeInsets, p: Palette) -> El {
    row()
        .key("editor-toolbar")
        .w_full()
        .h(EDITOR_BAR_HEIGHT + chrome.top)
        .pt(chrome.top)
        .shrink_by(0.0)
        .pl(chrome.leading + 16.0)
        .pr(chrome.trailing + 16.0)
        .center_y()
        .window_drag()
        .border_sides([0.0, 0.0, 1.0, 0.0], p.border)
}

pub(super) fn divider(p: Palette) -> El {
    el().size(1.0, 16.0).fill(p.border)
}

pub(super) fn save_status(e: &Editor, p: Palette, lines: Option<usize>) -> El {
    let busy = e.busy();
    let committed = e.saved_id.is_some();
    let mut details = row()
        .key("editor-details")
        .grow(1.0)
        .min_w(0.0)
        .center_y()
        .gap(12.0);
    if let Some(lines) = lines {
        let count = e.text.text.chars().count();
        details = details
            .child(label(
                format!("{count} 个字符 · {lines} 行"),
                12.0,
                400.0,
                p.secondary,
            ))
            .child(divider(p));
    }
    if !busy && !committed && !e.access_locked && e.dirty() {
        details = details.child(
            label(
                "未保存",
                12.0,
                500.0,
                if p.dark { c("#a7aaff") } else { p.accent },
            )
            .key("editor-unsaved"),
        );
    }
    let status = if e.phase == Phase::Saving {
        "正在保存为新条目…".into()
    } else if e.phase == Phase::Copying {
        "已保存，正在复制…".into()
    } else if let Some(id) = e.saved_id {
        format!("新条目 #{id} 已保存，原记录保留")
    } else if e.access_locked {
        String::new()
    } else if e.image.loaded() {
        "另存为 PNG，保留原图".into()
    } else if e.snapshot.as_ref().is_some_and(|snap| snap.plain_copy) {
        "另存为纯文本，原记录不变".into()
    } else {
        "另存为新条目，原记录不变".into()
    };
    let mut hint = label(status, 12.0, 400.0, p.secondary)
        .key("editor-save-status")
        .wrap();
    if let Some(snapshot) = &e.snapshot
        && !e.access_locked
    {
        let source = format!("原记录 #{}", snapshot.source_id);
        hint = hint.help(if snapshot.kind == "image" {
            format!("{source} · 标注会合并到新图片，保留透明背景")
        } else if snapshot.plain_copy {
            format!("{source} 的样式、链接格式和嵌入图片不会复制到新条目")
        } else {
            source
        });
    }
    details.child(hint)
}

fn footer(s: &State, p: Palette, lines: Option<usize>, cx: &Cx<State>) -> El {
    let e = &s.editor;
    let busy = e.busy();
    let committed = e.saved_id.is_some();
    let details = if e.image.loaded() && !e.access_locked {
        super::image_editor::controls(s, p, cx)
    } else {
        save_status(e, p, lines)
    };
    let mut footer = row()
        .key("editor-footer")
        .w_full()
        .shrink_by(0.0)
        .px(16.0)
        .h(FOOTER_HEIGHT)
        .gap(8.0)
        .center_y()
        .border_sides([1.0, 0.0, 0.0, 0.0], p.border)
        .child(details);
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
                    .px(14.0)
                    .help("保存到剪贴板历史")
                    .help_keys([PRIMARY_KEY, "S"]),
                )
                .child(
                    button(
                        if busy {
                            "处理中…"
                        } else {
                            "保存并复制"
                        },
                        ButtonStyle::Primary,
                        !e.frozen() && e.has_draft(),
                        p,
                        |s| s.editor.save(true, &s.host),
                    )
                    .px(16.0)
                    .help("保存并写入系统剪贴板")
                    .help_keys([PRIMARY_KEY, "Enter"]),
                );
        }
    }
    footer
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
    text_input(edit, TextStyle::new(13.0, 400.0).lh(18.0))
        .single_line()
        .py(6.0)
        .px(8.0)
        .h(30.0)
        .radius(6.0)
        .fill(p.surface)
        .border(
            1.0,
            if edit.focused {
                p.accent
            } else {
                p.strong_border
            },
        )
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

fn text_toolbar(e: &Editor, p: Palette, width: f32, chrome: rune::ChromeInsets) -> El {
    let compact = width - chrome.leading - chrome.trailing < 800.0;
    let frozen = e.frozen();
    let mut tabs = row()
        .key("editor-modes")
        .role("tablist")
        .gap(3.0)
        .padding(3.0)
        .radius(10.0)
        .fill(p.sunken);
    for (mode, name, help) in [
        (Mode::Edit, "编辑", "编辑源文本"),
        (Mode::Preview, "预览", "预览草稿"),
        (Mode::Split, "分栏", "并排编辑和预览"),
        (Mode::Diff, "对比", "对比原文和草稿"),
    ] {
        let active = e.mode == mode;
        let mut tab = row()
            .key(name)
            .h(28.0)
            .px(if compact { 8.0 } else { 14.0 })
            .help(help)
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
            .on_press(move |s: &mut State, tx: &mut Tx| {
                s.editor.set_mode(mode, &s.host);
                if mode != Mode::Preview {
                    tx.focus("editor-text", false);
                }
            });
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
    let mut bar = title_bar(chrome, p).child(tabs).child(el().grow(1.0));
    if e.mode != Mode::Preview {
        let mut tools = row()
            .key("editor-tools")
            .center_y()
            .gap(if compact { 5.0 } else { 10.0 });
        if !frozen {
            let tool_width = if compact { 27.0 } else { 32.0 };
            let (undo, redo) = e.text.history_len();
            let history = row()
                .key("editor-history")
                .child(
                    toolbar_button("", "ArrowCounterClockwise", 18.0, undo > 0, p, |s| {
                        s.editor.text.undo();
                        s.editor.draft_changed();
                    })
                    .w(tool_width)
                    .label("撤销")
                    .help("撤销")
                    .preserve_focus_on_press(true),
                )
                .child(
                    toolbar_button("", "ArrowClockwise", 18.0, redo > 0, p, |s| {
                        s.editor.text.redo();
                        s.editor.draft_changed();
                    })
                    .w(tool_width)
                    .label("重做")
                    .help("重做")
                    .preserve_focus_on_press(true),
                );
            tools = tools.child(history).child(divider(p).key("after-history"));
            if e.markdown {
                let mut formats = row().key("editor-markdown");
                for (name, caption, marker, suffix) in [
                    ("TextB", "粗体", "**", "**"),
                    ("TextItalic", "斜体", "*", "*"),
                    ("LinkSimple", "链接", "[", "](https://)"),
                    ("ListBullets", "列表", "- ", ""),
                    ("Code", "代码", "`", "`"),
                ] {
                    formats = formats.child(
                        toolbar_button("", name, 17.0, true, p, move |s| {
                            s.editor.format_selection(marker, suffix)
                        })
                        .w(tool_width)
                        .label(caption)
                        .help(caption)
                        .preserve_focus_on_press(true),
                    );
                }
                tools = tools.child(formats).child(divider(p).key("after-formats"));
            }
        }
        let find_name = if frozen { "查找" } else { "查找替换" };
        let find = toolbar_button(
            if compact { "" } else { find_name },
            "MagnifyingGlass",
            17.0,
            true,
            p,
            |_| {},
        )
        .key("editor-find-toggle")
        .label(find_name)
        .help(find_name)
        .help_keys([PRIMARY_KEY, "F"])
        .fill(if e.show_find {
            p.accent_soft
        } else {
            rune::Color::TRANSPARENT
        })
        .on_press(|s: &mut State, tx: &mut Tx| s.editor.set_find(!s.editor.show_find, tx, &s.host));
        bar = bar
            .child(
                tools.child(find).child(
                    toggle("自动换行", !e.no_wrap, p, |s| {
                        s.editor.no_wrap = !s.editor.no_wrap
                    })
                    .preserve_focus_on_press(true),
                ),
            )
            .child(el().w(if compact { 10.0 } else { 18.0 }));
    }
    bar.child(if frozen {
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
        .key("editor-readonly")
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
        .h(30.0)
        .px(9.0)
        .label("文本格式")
        .help("切换文本格式，保存和复制时使用源文本")
    })
}

fn find_bar(e: &Editor, p: Palette) -> El {
    let count = if e.find.text.is_empty() {
        0
    } else {
        e.text.text.matches(&e.find.text).count()
    };
    // Check the host's 1 MiB text limit before allocating the expanded replacement.
    let growth = e.replacement.text.len().saturating_sub(e.find.text.len());
    let too_large =
        count.saturating_mul(growth) > (1024 * 1024usize).saturating_sub(e.text.text.len());
    let mut search = row()
        .key("editor-find-bar")
        .fold_in()
        .w_full()
        .shrink_by(0.0)
        .px(16.0)
        .py(6.0)
        .center_y()
        .gap(6.0)
        .fill(p.soft)
        .border_sides([0.0, 0.0, 1.0, 0.0], p.border)
        .on_escape(|s: &mut State, tx| s.editor.set_find(false, tx, &s.host))
        .child(
            field(&e.find, "查找", p)
                .w(0.0)
                .grow(1.0)
                .min_w(0.0)
                .key("editor-search")
                .on_edit(|s: &mut State| &mut s.editor.find)
                .on_input_key(|s: &mut State, ev, tx| {
                    if ev.key == Key::Enter && !s.editor.find.is_composing() {
                        if !s.key(ev, tx) {
                            s.editor.find_next(ev.mods.shift, tx);
                        }
                        return true;
                    }
                    false
                }),
        );
    if !e.find.text.is_empty() {
        search = search.child(
            label(
                if too_large && !e.frozen() {
                    "全部替换后超过 1 MiB".into()
                } else if count == 0 {
                    "无匹配".into()
                } else {
                    format!("{count} 处")
                },
                12.0,
                400.0,
                p.secondary,
            )
            .key("editor-find-count"),
        );
    }
    for (reverse, symbol, title) in [(true, "CaretUp", "上一处"), (false, "CaretDown", "下一处")]
    {
        let nav = toolbar_button("", symbol, 16.0, count > 0, p, |_| {})
            .key(title)
            .label(title)
            .help(title)
            .preserve_focus_on_press(true);
        search = search.child(if count > 0 {
            nav.on_press(move |s: &mut State, tx: &mut Tx| s.editor.find_next(reverse, tx))
        } else {
            nav
        });
    }
    if !e.frozen() {
        search = search.child(
            field(&e.replacement, "替换为", p)
                .key("editor-replacement")
                .w(0.0)
                .grow(1.0)
                .min_w(0.0)
                .on_edit(|s: &mut State| &mut s.editor.replacement)
                .on_input_key(|s: &mut State, ev, tx| {
                    if ev.key == Key::Enter && !s.editor.replacement.is_composing() {
                        if !s.key(ev, tx) {
                            s.editor.replace_matches(false, tx);
                        }
                        return true;
                    }
                    false
                }),
        );
        for (all, title) in [(false, "替换"), (true, "全部替换")] {
            let enabled = count > 0 && !(all && too_large);
            let replace = button(title, ButtonStyle::Secondary, enabled, p, |_| {})
                .key(title)
                .h(30.0)
                .preserve_focus_on_press(true);
            search = search.child(if enabled {
                replace
                    .on_press(move |s: &mut State, tx: &mut Tx| s.editor.replace_matches(all, tx))
            } else {
                replace
            });
        }
    }
    search.child(
        toolbar_button("", "X", 16.0, true, p, |_| {})
            .key("editor-close-find")
            .label("关闭查找")
            .help("关闭查找")
            .on_press(|s: &mut State, tx: &mut Tx| s.editor.set_find(false, tx, &s.host)),
    )
}

fn text_editor(s: &State, p: Palette, window_width: f32, lines: usize) -> El {
    let e = &s.editor;
    let frozen = e.frozen();
    let hunks = if e.mode == Mode::Diff {
        e.hunks()
    } else {
        Vec::new()
    };
    let mut root = col().key("editor-workspace").w_full().grow(1.0).min_h(0.0);
    if e.show_find && e.mode != Mode::Preview {
        root = root.child(find_bar(e, p));
    }
    let style = if e.markdown {
        TextStyle::new(14.0, 400.0)
            .family(rune::Family::SystemMono)
            .lh(24.0)
    } else {
        TextStyle::new(15.0, 400.0).lh(25.0)
    };
    let mut kit = Kit::neutral(p.dark);
    kit.c.bg_base = p.surface;
    kit.c.layer_01 = p.soft;
    kit.c.text_base = p.text;
    kit.c.text_muted = p.muted;
    kit.c.hover = p.accent.alpha(0.05);
    let source_width = match e.mode {
        Mode::Split => window_width * e.split_ratio.unwrap_or(0.5),
        Mode::Diff => window_width / 2.0,
        _ => window_width,
    };
    let numbered = e.markdown || e.mode == Mode::Diff;
    let original = e
        .snapshot
        .as_ref()
        .and_then(|s| s.text.as_deref())
        .unwrap_or_default();
    let gutter_width = if numbered {
        let total = if e.mode == Mode::Diff {
            lines.max(original.bytes().filter(|&b| b == b'\n').count() + 1)
        } else {
            lines
        };
        gutter_width_for_lines(total, style)
    } else {
        0.0
    };
    let pad_x = if numbered { 12.0 } else { 20.0 };
    let pad_y = 16.0;
    let wrap_width = (!e.no_wrap).then_some((source_width - gutter_width - 2.0 * pad_x).max(1.0));
    // Keep both gutters aligned and let the input cover blank space without a nested vertical scroller.
    let rows = ((e.draft_height - 2.0 * pad_y) / style.line_px())
        .floor()
        .max(1.0) as usize;
    let draft = || {
        let mut input = CodeEditor::new(&e.text)
            .key("editor-text")
            .label("草稿")
            .placeholder("输入或粘贴文本…")
            .style(style)
            .padding(pad_x, pad_y)
            .width(Some(source_width))
            .wrap_width(wrap_width)
            .plain()
            .rows(rows)
            .wrap(!e.no_wrap)
            .wrap_anywhere(!e.no_wrap)
            .auto_indent(e.markdown)
            .read_only(frozen)
            .reveal_caret_on_focus(true)
            .caret_color(p.accent)
            .line_numbers(numbered)
            .highlight_active_line(e.markdown && e.mode != Mode::Diff)
            .highlight_matching_brackets(e.markdown)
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
        if e.show_find || e.mode == Mode::Diff {
            input = input.layout_handle(&e.draft_layout);
        }
        if e.show_find && !e.find.text.is_empty() {
            // Cap decorations for single-character searches in very large clipboard records.
            let (start, end) = e.text.range();
            input = input.text_highlights(
                e.text
                    .text
                    .match_indices(&e.find.text)
                    .take(1000)
                    .filter(|(i, found)| *i != start || *i + found.len() != end)
                    .map(|(i, found)| {
                        rune::TextHighlight::new(i..i + found.len(), p.warning.alpha(0.18))
                            .radius(2.0)
                    }),
            );
            if e.text.text[start..end] == e.find.text {
                input = input.text_highlight(
                    rune::TextHighlight::new(start..end, p.accent.alpha(0.28)).radius(2.0),
                );
            }
        }
        if !frozen {
            input = input
                .on_edit(|s: &mut State| &mut s.editor.text)
                .on_change(|s: &mut State, _| s.editor.draft_changed())
                .on_key(|s: &mut State, ev, tx| {
                    ev.key == Key::Enter && !s.editor.text.is_composing() && s.key(ev, tx)
                });
        }
        el().key("editor-draft")
            .w_full()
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
                    .on_layout(|s: &mut State, [_, _, _, height]| s.editor.draft_height = height)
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
    let workspace = match e.mode {
        Mode::Edit => draft(),
        Mode::Preview => preview(),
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
                        .child(pane_header(p, "源文本"))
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
                        .child(pane_header(p, "预览").child(toggle(
                            "同步滚动",
                            e.sync_scroll,
                            p,
                            |s| s.editor.sync_scroll = !s.editor.sync_scroll,
                        )))
                        .child(preview()),
                )
        }
        Mode::Diff => {
            let baseline = CodeView::new(original)
                .key("editor-original")
                .label("原文")
                .style(style)
                .padding(pad_x, pad_y)
                .wrap_width(wrap_width)
                .plain()
                .rows(rows)
                .wrap(!e.no_wrap)
                .wrap_anywhere(!e.no_wrap)
                .line_numbers(true)
                .gutter_width(gutter_width)
                .layout_handle(&e.original_layout)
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
                .build(&kit);
            row()
                .w_full()
                .grow(1.0)
                .min_h(0.0)
                .child(
                    col()
                        .w(window_width / 2.0)
                        .min_w(0.0)
                        .h_full()
                        .border_sides([0.0, 1.0, 0.0, 0.0], p.border)
                        .child(pane_header(p, "原文 · 只读").child(toggle(
                            "忽略空白",
                            e.ignore_whitespace,
                            p,
                            |s| {
                                s.editor.ignore_whitespace = !s.editor.ignore_whitespace;
                                s.editor.diff_index = 0;
                            },
                        )))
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
                        .child(pane_header(p, "当前草稿").child(diff_actions(e, &hunks, p)))
                        .child(draft()),
                )
        }
    };
    root.child(workspace)
}

fn pane_header(p: Palette, title: &str) -> El {
    row()
        .w_full()
        .h(36.0)
        .shrink_by(0.0)
        .px(14.0)
        .center_y()
        .justify_between()
        .fill(p.soft)
        .border_sides([0.0, 0.0, 1.0, 0.0], p.border)
        .child(label(title, 12.0, 500.0, p.secondary))
}

fn diff_actions(e: &Editor, hunks: &[Hunk], p: Palette) -> El {
    let count = hunks.len();
    if count == 0 {
        return label("无修改", 12.0, 400.0, p.secondary);
    }
    let index = e.diff_index.min(count - 1);
    let mut actions = row().center_y().gap(4.0).child(label(
        format!("{} / {count} 处", index + 1),
        12.0,
        400.0,
        p.secondary,
    ));
    for (target, symbol, name) in [
        ((index + count - 1) % count, "CaretUp", "上一处修改"),
        ((index + 1) % count, "CaretDown", "下一处修改"),
    ] {
        let (before, after) = (hunks[target].before_start, hunks[target].after_start);
        actions = actions.child(
            toolbar_button("", symbol, 16.0, true, p, |_| {})
                .label(name)
                .help(name)
                .on_press(move |s: &mut State, tx: &mut Tx| {
                    let e = &mut s.editor;
                    e.diff_index = target;
                    e.reveal_draft(after, tx);
                    if let Some(y) = e.original_layout.y_for_byte(before) {
                        tx.scroll_to_instant(
                            "editor-original-scroll",
                            0.0,
                            (y - e.draft_height / 3.0).max(0.0),
                        );
                    }
                }),
        );
    }
    if !e.frozen() {
        let hunk = hunks[index].clone();
        let title = if hunk.before.lines().count() > 1
            || e.text.text[hunk.after_start..hunk.after_end]
                .lines()
                .count()
                > 1
        {
            "恢复此处".to_string()
        } else {
            format!("恢复第 {} 行", hunk.line)
        };
        actions = actions.child(
            button(title, ButtonStyle::Secondary, true, p, move |s| {
                s.editor.restore(hunk.clone());
            })
            .h(26.0)
            .px(8.0)
            .help("恢复此处原文，可撤销"),
        );
    }
    actions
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

    fn text_window(text: &str, size: (f32, f32)) -> rune::Runtime<State> {
        let mut state = State {
            label: "clipboard-editor-7".into(),
            ..State::default()
        };
        state.shown(Value::Null);
        state.reply(
            "editor-snapshot".into(),
            Ok(json!({"sourceId":7, "kind":"text", "text":text, "plainCopy":true})),
        );
        let mut rt =
            rune::Runtime::new(state, super::super::view, size, rune::Env::new(false, 1.0));
        rt.on_key = Some(State::key);
        rt.set_system_reduced_motion(true);
        let mut insets = rune::ChromeInsets::default();
        insets.leading = 76.0;
        rt.set_chrome_insets(insets);
        rt.frame(0.0);
        rt.frame(1.0 / 60.0);
        rt
    }

    fn press(rt: &mut rune::Runtime<State>, key: Key, mods: rune::Mods) {
        rt.key(KeyEvent { key, mods });
        rt.frame(1.0 / 60.0);
    }

    #[test]
    fn compact_editor_keeps_the_draft_focused_and_uses_the_space_between_bars() {
        for (text, size) in [("中文 abc", (1100., 760.)), ("# 标题", (720., 560.))] {
            let mut rt = text_window(text, size);
            assert!(rt.state.editor.text.focused);
            assert!(rt.state.editor.draft_height >= size.1 - 110.);
            for key in [
                "编辑",
                "预览",
                "分栏",
                "对比",
                "editor-find-toggle",
                "editor-text-format",
            ] {
                let (x, y) = rt.find(key).unwrap();
                assert!(
                    x > 76. && x < size.0 && y < EDITOR_BAR_HEIGHT,
                    "{key}: {x}, {y}"
                );
            }
            rt.pointer_down(250., size.1 - 120.);
            rt.pointer_up(250., size.1 - 120.);
            press(&mut rt, Key::Text("！".into()), Default::default());
            assert_eq!(rt.state.editor.text.text, format!("{text}！"));
            rt.click_by_role("button", "撤销");
            assert_eq!(rt.state.editor.text.text, text);
            assert!(rt.state.editor.text.focused);
            rt.click("预览");
            assert!(rt.find("editor-text").is_none());
            assert!(rt.find("editor-find-toggle").is_none());
            rt.click("编辑");
            assert!(rt.state.editor.text.focused);
        }
    }

    #[test]
    fn find_and_replace_keeps_keyboard_focus_and_undo_across_views() {
        let mut rt = text_window("甲乙 甲乙", (720., 560.));
        rt.click("预览");
        press(
            &mut rt,
            Key::Command('f'),
            rune::Mods {
                cmd: true,
                ..Default::default()
            },
        );
        assert!(rt.state.editor.mode == Mode::Edit);
        assert!(rt.state.editor.find.focused);
        press(&mut rt, Key::Text("甲".into()), Default::default());
        press(&mut rt, Key::Enter, Default::default());
        assert_eq!(rt.state.editor.text.range(), (0, 3));
        press(&mut rt, Key::Enter, Default::default());
        assert_eq!(rt.state.editor.text.range(), (7, 10));
        press(
            &mut rt,
            Key::Enter,
            rune::Mods {
                shift: true,
                ..Default::default()
            },
        );
        assert_eq!(rt.state.editor.text.range(), (0, 3));
        rt.click("editor-replacement");
        press(&mut rt, Key::Text("丙".into()), Default::default());
        rt.click_by_role("button", "替换");
        assert_eq!(rt.state.editor.text.text, "丙乙 甲乙");
        rt.click_by_role("button", "全部替换");
        assert_eq!(rt.state.editor.text.text, "丙乙 丙乙");
        press(&mut rt, Key::Escape, Default::default());
        assert!(!rt.state.editor.show_find);
        assert!(rt.state.editor.text.focused);
        rt.click("对比");
        rt.click_by_role("button", "撤销");
        assert_eq!(rt.state.editor.text.text, "丙乙 甲乙");
        rt.click("editor-find-toggle");
        assert!(rt.state.editor.show_find);
        rt.frame(1.0 / 60.0);
        assert!(
            rt.state.editor.find.focused,
            "draft focus={}, search={:?}",
            rt.state.editor.text.focused,
            rt.find("editor-search")
        );
        rt.click_by_role("button", "关闭查找");
        assert!(rt.state.editor.text.focused);
    }

    #[test]
    fn navigating_distant_changes_scrolls_both_panes_and_restore_is_undoable() {
        let original = (0..100).map(|i| format!("第{i}行\n")).collect::<String>();
        let mut rt = text_window(&original, (720., 560.));
        let changed = original
            .replace("第1行", "第一处")
            .replace("第91行", "第二处");
        rt.state.editor.text.replace_text_recorded(&changed);
        rt.click("对比");
        rt.click_by_role("button", "下一处修改");
        rt.frame(1.0 / 60.0);
        for key in ["editor-original-scroll", "editor-draft-scroll"] {
            assert!(rt.scroll_offset_f64(key).unwrap().1 > 1500., "{key}");
        }
        rt.click_by_role("button", "恢复第 92 行");
        assert_eq!(
            rt.state.editor.text.text,
            original.replace("第1行", "第一处")
        );
        rt.click_by_role("button", "撤销");
        assert_eq!(rt.state.editor.text.text, changed);
    }

    #[test]
    fn search_reveals_a_match_beyond_the_visible_portion_of_a_long_line() {
        let mut rt = text_window(&format!("{}末尾", "word ".repeat(150)), (720., 560.));
        rt.click_by_role("checkbox", "自动换行");
        rt.click("editor-find-toggle");
        press(&mut rt, Key::Text("末尾".into()), Default::default());
        press(&mut rt, Key::Enter, Default::default());
        rt.frame(1. / 60.);
        assert!(rt.scroll_offset_f64("scroll-x").unwrap().0 > 100.);
    }

    #[test]
    fn save_shortcut_inside_replace_field_does_not_replace_text() {
        let mut rt = text_window("原文", (720., 560.));
        rt.click("editor-find-toggle");
        press(&mut rt, Key::Text("原".into()), Default::default());
        rt.click("editor-replacement");
        press(&mut rt, Key::Text("新".into()), Default::default());
        press(
            &mut rt,
            Key::Enter,
            rune::Mods {
                cmd: true,
                ..Default::default()
            },
        );
        assert_eq!(rt.state.editor.text.text, "原文");
        assert!(rt.state.editor.copy_after_save && rt.state.editor.busy());
    }

    #[test]
    fn plain_enter_inserts_a_line_and_command_enter_saves_and_copies() {
        let mut rt = text_window("草稿", (720., 560.));
        let (window, received) = super::super::tests::window("clipboard-editor-7");
        rt.state.host = window.host;
        press(&mut rt, Key::Enter, Default::default());
        assert_eq!(rt.state.editor.text.text, "\n草稿");
        press(
            &mut rt,
            Key::Enter,
            rune::Mods {
                cmd: true,
                ..Default::default()
            },
        );
        assert_eq!(
            super::super::tests::call(&received, "clipboard_editor_save"),
            json!({"draft":{"kind":"text","content":"\n草稿"}})
        );
        assert!(rt.state.editor.copy_after_save);
    }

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
