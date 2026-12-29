use std::{io::Cursor, sync::Arc};

use base64::{Engine, engine::general_purpose::STANDARD};
use image::{DynamicImage, ImageFormat, Pixel, Rgba, RgbaImage, imageops};
use rune::{
    Align, Color, Cx, Drag, El, Key, KeyEvent, LineCap, Phase, Pixels, Shape, TextEdit, TextStyle,
    col, el, row, text_input,
};
use rune_kit::{ColorPicker, ColorPickerLabel, Hsv, Kit};
use serde_json::json;

use super::{
    ButtonStyle, Palette, State, button,
    editor::{FOOTER_HEIGHT, divider, modal, notice, save_status, title_bar},
    from_rgba, icon, label, picker, toolbar_button,
};
use crate::motion::MotionExt;
use crate::{Host, Preview};

const MAX_HISTORY: usize = 24;
const MAX_UNDO_IMAGE_BYTES: usize = 192 * 1024 * 1024;
const COLORS: [&str; 7] = [
    "#ef5252", "#5b5ff0", "#eead3e", "#36b96b", "#1d2030", "#ffffff", "#000000",
];

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
enum Tool {
    #[default]
    Select,
    Pan,
    Crop,
    Pen,
    Arrow,
    Line,
    Rect,
    Ellipse,
    Text,
    Mosaic,
    Cover,
}

const TOOLS: [(Tool, &str, &str); 11] = [
    (Tool::Select, "选择 / 移动", "Cursor"),
    (Tool::Pan, "拖动画布", "Hand"),
    (Tool::Crop, "裁剪", "Crop"),
    (Tool::Pen, "画笔", "PencilSimple"),
    (Tool::Rect, "矩形", "Square"),
    (Tool::Ellipse, "椭圆", "Circle"),
    (Tool::Arrow, "箭头", "ArrowUpRight"),
    (Tool::Line, "直线", "LineSegment"),
    (Tool::Text, "文字", "TextT"),
    (Tool::Mosaic, "马赛克", "GridFour"),
    (Tool::Cover, "实色遮挡", "SquareFill"),
];

impl Tool {
    fn title(self) -> &'static str {
        TOOLS
            .iter()
            .find(|(tool, _, _)| *tool == self)
            .map_or("选择", |(_, name, _)| *name)
    }
}

type Point = [f32; 2];

#[derive(Clone)]
struct Mark {
    tool: Tool,
    points: Arc<Vec<Point>>,
    bounds: [f32; 4],
    color: [u8; 4],
    stroke: f32,
    pixel_size: u32,
    text: String,
    bitmap: Option<Arc<RgbaImage>>,
}

impl Mark {
    fn new(tool: Tool, start: Point, color: [u8; 4], stroke: f32, pixel_size: u32) -> Self {
        Self {
            tool,
            points: Arc::new(vec![start]),
            bounds: [start[0], start[1], start[0], start[1]],
            color,
            stroke,
            pixel_size,
            text: String::new(),
            bitmap: None,
        }
    }

    fn to(&mut self, to: Point) {
        let [x, y] = self.points[0];
        let [tx, ty] = to;
        if self.tool == Tool::Pen {
            self.bounds = [
                self.bounds[0].min(tx),
                self.bounds[1].min(ty),
                self.bounds[2].max(tx),
                self.bounds[3].max(ty),
            ];
            if self.points.len() < 16_384 {
                Arc::make_mut(&mut self.points).push([tx, ty]);
            }
        } else {
            self.bounds = [x.min(tx), y.min(ty), x.max(tx), y.max(ty)];
            let points = Arc::make_mut(&mut self.points);
            points.truncate(1);
            points.push([tx, ty]);
        }
    }

    fn crop_to(&mut self, to: Point, width: f32, height: f32, ratio: Option<f32>) {
        let [x, y] = self.points[0];
        let [dx, dy] = [to[0] - x, to[1] - y];
        let (mut w, mut h) = (dx.abs(), dy.abs());
        if let Some(ratio) = ratio.filter(|r| *r > 0.0) {
            if w / h.max(1.0) > ratio {
                h = w / ratio;
            } else {
                w = h * ratio;
            }
        }
        let max_w = if dx < 0.0 { x } else { width - x };
        let max_h = if dy < 0.0 { y } else { height - y };
        let factor = (max_w / w.max(1.0)).min(max_h / h.max(1.0)).clamp(0.0, 1.0);
        self.to([x + w * factor * dx.signum(), y + h * factor * dy.signum()]);
    }

    fn transform(&mut self, dx: f32, dy: f32, resize: bool) {
        if resize {
            let old_w = (self.bounds[2] - self.bounds[0]).max(1.0);
            let old_h = (self.bounds[3] - self.bounds[1]).max(1.0);
            let sx = (old_w + dx).max(1.0) / old_w;
            let sy = (old_h + dy).max(1.0) / old_h;
            for point in Arc::make_mut(&mut self.points) {
                point[0] = self.bounds[0] + (point[0] - self.bounds[0]) * sx;
                point[1] = self.bounds[1] + (point[1] - self.bounds[1]) * sy;
            }
            self.bounds[2] = self.bounds[0] + old_w * sx;
            self.bounds[3] = self.bounds[1] + old_h * sy;
        } else {
            for p in Arc::make_mut(&mut self.points) {
                p[0] += dx;
                p[1] += dy;
            }
            self.bounds[0] += dx;
            self.bounds[2] += dx;
            self.bounds[1] += dy;
            self.bounds[3] += dy;
        }
    }

    fn hit(&self, [x, y]: Point) -> bool {
        if self.tool == Tool::Pen && self.points.len() > 1 {
            return self
                .points
                .windows(2)
                .any(|seg| distance_to_segment([x, y], seg[0], seg[1]) <= self.stroke / 2.0 + 6.0);
        }
        let tolerance = if self.tool == Tool::Text {
            3.0
        } else {
            self.stroke / 2.0 + 6.0
        };
        self.bounds[0] - tolerance <= x
            && x <= self.bounds[2] + tolerance
            && self.bounds[1] - tolerance <= y
            && y <= self.bounds[3] + tolerance
    }
}

#[derive(Clone)]
struct Document {
    base: Arc<RgbaImage>,
    marks: Vec<Mark>,
}

impl Document {
    fn render(&self) -> RgbaImage {
        let mut frame = self.base.as_ref().clone();
        for mark in &self.marks {
            draw_mark(&mut frame, mark);
        }
        frame
    }
}

struct Gesture {
    start: Point,
    original_pan: Point,
    selected: Option<(usize, Mark, bool)>,
    preview: Option<Mark>,
}

#[derive(Default)]
pub(super) struct ImageEditor {
    original: Option<Arc<RgbaImage>>,
    original_pixels: Option<Pixels>,
    frame: Option<Pixels>,
    history: Vec<Document>,
    index: usize,
    tool: Tool,
    selected: Option<usize>,
    gesture: Option<Gesture>,
    crop: Option<[f32; 4]>,
    ratio: usize,
    pan: Point,
    zoom: Option<f32>,
    color: Option<Hsv>,
    color_picker_open: bool,
    color_hex: TextEdit,
    eyedropper: bool,
    stroke: Option<u32>,
    pixel_size: Option<u32>,
    text: TextEdit,
    font_size: Option<u32>,
    font: usize,
    text_background: usize,
    peek: bool,
    reset_confirm: bool,
    pending: Option<(u64, Mark, Option<usize>)>,
    generation: u64,
    error: String,
}

impl ImageEditor {
    pub(super) fn load(&mut self, source: &str) -> Result<(), String> {
        let payload = source.split_once(',').map_or(source, |(_, body)| body);
        let bytes = STANDARD
            .decode(payload)
            .map_err(|_| "Could not decode the source image")?;
        let image = image::load_from_memory(&bytes)
            .map_err(|error| error.to_string())?
            .into_rgba8();
        let pixels = from_rgba(image.clone());
        let image = Arc::new(image);
        *self = Self::default();
        self.original_pixels = Some(pixels.clone());
        self.frame = Some(pixels);
        self.original = Some(image.clone());
        self.history.push(Document {
            base: image,
            marks: Vec::new(),
        });
        self.text.replace_text("标注文字");
        Ok(())
    }

    pub(super) fn hidden(&mut self) {
        self.gesture = None;
        self.peek = false;
        self.eyedropper = false;
        self.color_picker_open = false;
    }

    fn hsv(&self) -> Hsv {
        self.color.unwrap_or_else(|| Hsv::from_srgb8([239, 82, 82]))
    }

    fn rgba(&self) -> [u8; 4] {
        let [r, g, b] = self.hsv().to_srgb8();
        [r, g, b, 255]
    }

    fn toggle_color_picker(&mut self) {
        self.color_picker_open = !self.color_picker_open;
        self.eyedropper = false;
        let hsv = self.hsv();
        ColorPicker::sync_hex(&mut self.color_hex, hsv);
    }

    fn document(&self) -> Option<&Document> {
        self.history.get(self.index)
    }
    pub(super) fn loaded(&self) -> bool {
        self.document().is_some()
    }
    pub(super) fn dirty(&self) -> bool {
        self.crop.is_some()
            || self
                .document()
                .zip(self.original.as_ref())
                .is_some_and(|(doc, src)| !Arc::ptr_eq(&doc.base, src) || !doc.marks.is_empty())
    }

    fn current_dimensions(&self) -> (u32, u32) {
        if self.peek {
            return self
                .original
                .as_ref()
                .map_or((1, 1), |image| image.dimensions());
        }
        self.document().map_or((1, 1), |doc| doc.base.dimensions())
    }

    fn render(&mut self) {
        if let Some(doc) = self.document() {
            self.frame = Some(from_rgba(doc.render()));
        }
    }

    fn commit(&mut self, document: Document) {
        self.history.truncate(self.index + 1);
        self.history.push(document);
        while self.history.len() > MAX_HISTORY + 1
            || self.history.len() > 2 && self.undo_bytes() > MAX_UNDO_IMAGE_BYTES
        {
            self.history.remove(1);
        }
        self.index = self.history.len() - 1;
        self.render();
    }

    fn undo_bytes(&self) -> usize {
        let mut allocations = std::collections::HashSet::new();
        self.history
            .iter()
            .flat_map(|d| {
                std::iter::once(&d.base)
                    .chain(d.marks.iter().filter_map(|mark| mark.bitmap.as_ref()))
            })
            .filter(|image| allocations.insert(Arc::as_ptr(image)))
            .map(|image| image.as_raw().len())
            .sum::<usize>()
            + {
                let mut paths = std::collections::HashSet::new();
                self.history
                    .iter()
                    .flat_map(|document| &document.marks)
                    .filter(|mark| paths.insert(Arc::as_ptr(&mark.points)))
                    .map(|mark| mark.points.capacity() * std::mem::size_of::<Point>())
                    .sum::<usize>()
            }
    }

    fn travel(&mut self, redo: bool) {
        if self.pending.is_some() {
            return;
        }
        let index = if redo {
            self.index
                .saturating_add(1)
                .min(self.history.len().saturating_sub(1))
        } else {
            self.index.saturating_sub(1)
        };
        if self.index != index {
            self.index = index;
            self.crop = None;
            self.selected = None;
            self.render();
        }
    }

    pub(super) fn save(&mut self, host: &Host) -> Result<(), String> {
        if self.pending.is_some() {
            return Err("Text annotation is still being rendered".into());
        }
        // Saving directly from a crop preview should export the visible selection.
        if self.crop.is_some() {
            self.transform(Transform::Crop);
        }
        let document = self.document().ok_or("The source image is still loading")?;
        let mut png = Cursor::new(Vec::new());
        DynamicImage::ImageRgba8(document.render())
            .write_to(&mut png, ImageFormat::Png)
            .map_err(|err| err.to_string())?;
        let png = png.into_inner();
        if png.len() > 20 * 1024 * 1024 {
            return Err("The edited image exceeds 20 MiB".into());
        }
        host.call(
            "editor-save",
            "clipboard_editor_save",
            json!({ "draft": { "kind": "image", "png": STANDARD.encode(png) } }),
        );
        Ok(())
    }

    fn transform(&mut self, op: Transform) {
        if self.pending.is_some() {
            return;
        }
        let Some(doc) = self.document() else {
            return;
        };
        let img = doc.render();
        let new = match op {
            Transform::Rotate => imageops::rotate90(&img),
            Transform::FlipH => imageops::flip_horizontal(&img),
            Transform::FlipV => imageops::flip_vertical(&img),
            Transform::Crop => {
                let Some(bounds) = self.crop else {
                    return;
                };
                let [x, y, x2, y2] = clip_rect(bounds, &img);
                if x2 <= x || y2 <= y {
                    return;
                }
                imageops::crop_imm(&img, x, y, x2 - x, y2 - y).to_image()
            }
        };
        self.pan = [0.0, 0.0];
        self.selected = None;
        self.crop = None;
        self.commit(Document {
            base: Arc::new(new),
            marks: Vec::new(),
        });
    }

    fn reset(&mut self) {
        self.reset_confirm = false;
        if let Some(original) = &self.original {
            self.selected = None;
            self.crop = None;
            self.pan = [0.0, 0.0];
            self.zoom = None;
            self.commit(Document {
                base: original.clone(),
                marks: Vec::new(),
            });
        }
    }

    fn delete_selected(&mut self) {
        if self.pending.is_some() {
            return;
        }
        if let Some(index) = self.selected.take()
            && let Some(mut doc) = self.document().cloned()
            && index < doc.marks.len()
        {
            doc.marks.remove(index);
            self.commit(doc);
        }
    }

    fn crop_ratio(&self) -> Option<f32> {
        [
            None,
            Some(1.0),
            Some(16.0 / 9.0),
            Some(4.0 / 3.0),
            Some(3.0 / 4.0),
        ][self.ratio]
    }

    fn layout(&self, canvas: Point) -> (Point, f32) {
        let (w, h) = self.current_dimensions();
        const INSET: f32 = 12.0;
        let fit = ((canvas[0] - INSET * 2.0).max(1.0) / w as f32)
            .min((canvas[1] - INSET * 2.0).max(1.0) / h as f32)
            .min(1.0);
        let scale = self.zoom.unwrap_or(fit).max(0.005);
        let origin = [
            (canvas[0] - w as f32 * scale) / 2.0 + self.pan[0],
            (canvas[1] - h as f32 * scale) / 2.0 + self.pan[1],
        ];
        (origin, scale)
    }

    fn zoom(&mut self, canvas: Point, factor: f32) {
        let (_, scale) = self.layout(canvas);
        self.set_zoom(scale, scale * factor);
    }

    fn zoom_at(&mut self, canvas: Point, pointer: Point, factor: f32) {
        if self.peek || self.gesture.is_some() {
            return;
        }
        let (_, scale) = self.layout(canvas);
        let next = self.set_zoom(scale, scale * factor);
        for axis in 0..2 {
            self.pan[axis] += (pointer[axis] - canvas[axis] / 2.0) * (1.0 - next / scale);
        }
    }

    fn set_zoom(&mut self, previous: f32, requested: f32) -> f32 {
        let next = requested.clamp(previous.min(0.1), 4.0);
        self.pan = self.pan.map(|offset| offset * (next / previous));
        self.zoom = Some(next);
        next
    }

    fn gesture(&mut self, drag: &Drag, host: &Host, frozen: bool) {
        let (origin, scale) = self.layout([drag.w, drag.h]);
        let (width, height) = self.current_dimensions();
        let point = [(drag.x - origin[0]) / scale, (drag.y - origin[1]) / scale];
        let clamped = [
            point[0].clamp(0.0, width as f32),
            point[1].clamp(0.0, height as f32),
        ];
        if self.peek || self.pending.is_some() {
            return;
        }
        let tool = if frozen { Tool::Pan } else { self.tool };
        match drag.phase {
            Phase::Down => {
                let inside = (0.0..=width as f32).contains(&point[0])
                    && (0.0..=height as f32).contains(&point[1]);
                if self.eyedropper && !frozen {
                    if inside
                        && (point[0] as u32) < width
                        && (point[1] as u32) < height
                        && let Some(doc) = self.document()
                    {
                        let [r, g, b, _] =
                            doc.render().get_pixel(point[0] as u32, point[1] as u32).0;
                        let hsv = Hsv::from_srgb8([r, g, b]);
                        self.color = Some(hsv);
                        ColorPicker::sync_hex(&mut self.color_hex, hsv);
                    }
                    self.eyedropper = false;
                    return;
                }
                let mut gesture = Gesture {
                    start: point,
                    original_pan: self.pan,
                    selected: None,
                    preview: None,
                };
                if tool == Tool::Pan {
                    self.gesture = Some(gesture);
                    return;
                }
                if tool == Tool::Select {
                    let mut selected = self.selected.and_then(|index| {
                        self.document()?
                            .marks
                            .get(index)
                            .map(|mark| (index, mark.clone()))
                    });
                    let resize = selected.as_ref().is_some_and(|(_, mark)| {
                        (mark.bounds[2] - point[0]).abs() < 10.0 / scale
                            && (mark.bounds[3] - point[1]).abs() < 10.0 / scale
                    });
                    if !resize {
                        selected = self.document().and_then(|doc| {
                            doc.marks
                                .iter()
                                .enumerate()
                                .rev()
                                .find(|(_, m)| m.hit(point))
                                .map(|(i, m)| (i, m.clone()))
                        });
                    }
                    self.selected = selected.as_ref().map(|(i, _)| *i);
                    if let Some((index, mark)) = selected {
                        if mark.tool == Tool::Text {
                            self.text.replace_text(&mark.text);
                        }
                        gesture.selected = Some((index, mark, resize));
                    }
                } else if inside && tool != Tool::Text {
                    gesture.preview = Some(Mark::new(
                        tool,
                        clamped,
                        self.rgba(),
                        self.stroke.unwrap_or(4) as f32,
                        self.pixel_size.unwrap_or(16),
                    ));
                    if tool == Tool::Crop {
                        self.crop = None;
                    }
                } else if inside && tool == Tool::Text {
                    self.request_text(host, clamped, None);
                    return;
                }
                self.gesture = Some(gesture);
            }
            Phase::Move => {
                let ratio = self.crop_ratio();
                let Some(gesture) = self.gesture.as_mut() else {
                    return;
                };
                if tool == Tool::Pan {
                    self.pan = [
                        gesture.original_pan[0] + drag.dx,
                        gesture.original_pan[1] + drag.dy,
                    ];
                } else if let Some((_, mark, resize)) = &gesture.selected {
                    let mut preview = mark.clone();
                    preview.transform(
                        point[0] - gesture.start[0],
                        point[1] - gesture.start[1],
                        *resize,
                    );
                    gesture.preview = Some(preview);
                } else if let Some(mark) = gesture.preview.as_mut() {
                    if tool == Tool::Crop {
                        mark.crop_to(clamped, width as f32, height as f32, ratio);
                    } else {
                        mark.to(clamped);
                    }
                }
            }
            Phase::Up => {
                let ratio = self.crop_ratio();
                let Some(mut gesture) = self.gesture.take() else {
                    return;
                };
                if drag.cancelled() {
                    if tool == Tool::Pan {
                        self.pan = gesture.original_pan;
                    }
                    return;
                }
                let Some(mut doc) = self.document().cloned() else {
                    return;
                };
                if let Some((index, mut mark, resize)) = gesture.selected {
                    let dx = point[0] - gesture.start[0];
                    let dy = point[1] - gesture.start[1];
                    if dx.abs() + dy.abs() >= 1.0 {
                        mark.transform(dx, dy, resize);
                        doc.marks[index] = mark;
                        self.commit(doc);
                    }
                } else if let Some(mut mark) = gesture.preview.take() {
                    if tool == Tool::Crop {
                        mark.crop_to(clamped, width as f32, height as f32, ratio);
                    } else {
                        mark.to(clamped);
                    }
                    let [x, y, x2, y2] = mark.bounds;
                    if tool == Tool::Crop {
                        self.crop = (x2 - x >= 1.0 && y2 - y >= 1.0).then_some(mark.bounds);
                    } else if tool == Tool::Pen || x2 - x >= 1.0 || y2 - y >= 1.0 {
                        if doc.marks.len() < 512 {
                            doc.marks.push(mark);
                            self.commit(doc);
                        } else {
                            self.error = "图片标注已达到上限".into();
                        }
                    }
                }
            }
        }
    }

    fn request_text(&mut self, host: &Host, at: Point, replace: Option<usize>) {
        if self.pending.is_some() || self.text.text.trim().is_empty() {
            return;
        }
        if self.text.text.len() > 4096 {
            self.error = "文字标注过长".into();
            return;
        }
        let mut mark = Mark::new(Tool::Text, at, self.rgba(), 1.0, 1);
        mark.text.clone_from(&self.text.text);
        let escaped = mark
            .text
            .replace('&', "&amp;")
            .replace('<', "&lt;")
            .replace('>', "&gt;");
        let font = ["sans-serif", "serif", "monospace"][self.font];
        let color = self.hsv().hex();
        let background = ["transparent", "#ffffff", "#1d2030"][self.text_background];
        let size = self.font_size.unwrap_or(28);
        let width = mark
            .text
            .lines()
            .map(|line| line.chars().count())
            .max()
            .unwrap_or(1)
            .saturating_mul(size as usize)
            .clamp(24, 2800) as u32;
        let html = format!(
            "<style>html,body{{background:transparent!important}}.annotation{{display:inline-block;white-space:pre-wrap;background:{background};color:{color};font:{size}px/1.23 {font};padding:2px 4px}}</style><div class=annotation>{escaped}</div>"
        );
        self.generation = self.generation.wrapping_add(1);
        self.pending = Some((self.generation, mark, replace));
        self.error.clear();
        host.render_html(
            format!("image-mark:{}", self.generation),
            html,
            width,
            1000,
            false,
            1.0,
        );
    }

    pub(super) fn painted(
        &mut self,
        tag: &str,
        painted: Result<Preview, String>,
        _: &Host,
    ) -> Result<(), String> {
        let seq = tag
            .strip_prefix("image-mark:")
            .and_then(|n| n.parse::<u64>().ok());
        if self
            .pending
            .as_ref()
            .is_none_or(|(generation, _, _)| Some(*generation) != seq)
        {
            return Ok(());
        }
        let Some((_, mut mark, replace)) = self.pending.take() else {
            return Ok(());
        };
        let bitmap = painted.and_then(|frame| {
            frame
                .pixels
                .to_rgba()
                .and_then(|(w, h, data)| RgbaImage::from_raw(w, h, data))
                .ok_or_else(|| "Could not render the text annotation".into())
        });
        match bitmap {
            Ok(mut bitmap) => {
                if let Some(right) = (0..bitmap.width())
                    .rev()
                    .find(|x| (0..bitmap.height()).any(|y| bitmap.get_pixel(*x, y)[3] != 0))
                    && right + 1 < bitmap.width()
                {
                    bitmap =
                        imageops::crop_imm(&bitmap, 0, 0, right + 1, bitmap.height()).to_image();
                }
                mark.bounds[2] += bitmap.width() as f32;
                mark.bounds[3] += bitmap.height() as f32;
                mark.bitmap = Some(Arc::new(bitmap));
                if let Some(mut document) = self.document().cloned() {
                    if let Some(index) = replace.filter(|index| *index < document.marks.len()) {
                        document.marks[index] = mark;
                    } else if document.marks.len() < 512 {
                        document.marks.push(mark);
                    } else {
                        self.error = "图片标注已达到上限".into();
                        return Ok(());
                    }
                    self.commit(document);
                }
            }
            Err(error) => self.error = error,
        }
        Ok(())
    }

    pub(super) fn key(&mut self, event: &KeyEvent, frozen: bool) -> bool {
        if self.reset_confirm && event.key == Key::Escape {
            self.reset_confirm = false;
            return true;
        }
        if frozen {
            return false;
        }
        if event.is_command('z') {
            self.travel(event.mods.shift);
            return true;
        }
        if matches!(event.key, Key::Backspace | Key::Delete) && self.selected.is_some() {
            self.delete_selected();
            return true;
        }
        if event.key == Key::Escape {
            if self.color_picker_open {
                self.toggle_color_picker();
                return true;
            }
            self.eyedropper = false;
            self.crop = None;
            self.selected = None;
            self.gesture = None;
            return true;
        }
        false
    }
}

#[derive(Clone, Copy)]
enum Transform {
    Crop,
    Rotate,
    FlipH,
    FlipV,
}

pub(super) fn error_text(message: &str) -> &str {
    match message {
        "Could not decode the source image" => "无法解码原始图片",
        "Text annotation is still being rendered" => "正在处理文字标注，请稍后重试。",
        "The source image is still loading" => "正在加载原始图片",
        "The edited image exceeds 20 MiB" => "编辑后的图片超过 20 MiB",
        "Could not render the text annotation" => "无法绘制文字标注",
        _ => message,
    }
}

fn distance_to_segment(p: Point, a: Point, b: Point) -> f32 {
    let vx = b[0] - a[0];
    let vy = b[1] - a[1];
    let denominator = vx * vx + vy * vy;
    let t = if denominator > 0.0 {
        (((p[0] - a[0]) * vx + (p[1] - a[1]) * vy) / denominator).clamp(0.0, 1.0)
    } else {
        0.0
    };
    (p[0] - a[0] - t * vx).hypot(p[1] - a[1] - t * vy)
}

fn clip_rect(rect: [f32; 4], img: &RgbaImage) -> [u32; 4] {
    let (w, h) = img.dimensions();
    [
        rect[0].floor().clamp(0.0, w as f32) as u32,
        rect[1].floor().clamp(0.0, h as f32) as u32,
        rect[2].ceil().clamp(0.0, w as f32) as u32,
        rect[3].ceil().clamp(0.0, h as f32) as u32,
    ]
}

fn stroke(img: &mut RgbaImage, a: Point, b: Point, width: f32, color: [u8; 4]) {
    let radius = width * 0.5 + 1.0;
    let [x, y, x2, y2] = clip_rect(
        [
            a[0].min(b[0]) - radius,
            a[1].min(b[1]) - radius,
            a[0].max(b[0]) + radius,
            a[1].max(b[1]) + radius,
        ],
        img,
    );
    for y in y..y2 {
        for x in x..x2 {
            let distance = distance_to_segment([x as f32 + 0.5, y as f32 + 0.5], a, b);
            let coverage = (radius - distance).clamp(0.0, 1.0);
            if coverage > 0.0 {
                let mut color = color;
                color[3] = (color[3] as f32 * coverage).round() as u8;
                img.get_pixel_mut(x, y).blend(&Rgba(color));
            }
        }
    }
}

fn line_points(mark: &Mark) -> Vec<Point> {
    let [x, y, x2, y2] = mark.bounds;
    match mark.tool {
        Tool::Rect => vec![[x, y], [x2, y], [x2, y2], [x, y2], [x, y]],
        Tool::Ellipse => (0..=80)
            .map(|i| {
                let angle = std::f32::consts::TAU * i as f32 / 80.0;
                [
                    (x + x2) / 2.0 + (x2 - x) / 2.0 * angle.cos(),
                    (y + y2) / 2.0 + (y2 - y) / 2.0 * angle.sin(),
                ]
            })
            .collect(),
        Tool::Arrow if mark.points.len() >= 2 => {
            let a = mark.points[0];
            let b = mark.points[1];
            let angle = (b[1] - a[1]).atan2(b[0] - a[0]);
            let length = (mark.stroke * 4.0)
                .max(10.0)
                .min((b[0] - a[0]).hypot(b[1] - a[1]) * 0.55);
            let tip = |offset: f32| {
                [
                    b[0] - length * (angle + offset).cos(),
                    b[1] - length * (angle + offset).sin(),
                ]
            };
            vec![a, b, tip(0.48_f32), b, tip(-0.48_f32)]
        }
        _ => mark.points.as_ref().clone(),
    }
}

fn draw_mark(img: &mut RgbaImage, mark: &Mark) {
    let [x, y, x2, y2] = clip_rect(mark.bounds, img);
    match mark.tool {
        Tool::Cover => {
            for row in y..y2 {
                for col in x..x2 {
                    img.put_pixel(
                        col,
                        row,
                        Rgba([mark.color[0], mark.color[1], mark.color[2], 255]),
                    );
                }
            }
        }
        Tool::Mosaic => {
            let block = mark.pixel_size.max(1);
            for top in (y..y2).step_by(block as usize) {
                for left in (x..x2).step_by(block as usize) {
                    let end_x = (left + block).min(x2);
                    let end_y = (top + block).min(y2);
                    let count = (end_x - left) * (end_y - top);
                    let mut sum = [0_u32; 4];
                    for yy in top..end_y {
                        for xx in left..end_x {
                            for (total, channel) in sum.iter_mut().zip(img.get_pixel(xx, yy).0) {
                                *total += u32::from(channel);
                            }
                        }
                    }
                    let mosaic = Rgba(sum.map(|part| (part / count) as u8));
                    for yy in top..end_y {
                        for xx in left..end_x {
                            img.put_pixel(xx, yy, mosaic);
                        }
                    }
                }
            }
        }
        Tool::Text => {
            if let Some(bitmap) = &mark.bitmap {
                let w = ((mark.bounds[2] - mark.bounds[0]).round() as u32).clamp(1, 16384);
                let h = ((mark.bounds[3] - mark.bounds[1]).round() as u32).clamp(1, 16384);
                let px = mark.bounds[0].round() as i64;
                let py = mark.bounds[1].round() as i64;
                if bitmap.dimensions() == (w, h) {
                    imageops::overlay(img, bitmap.as_ref(), px, py);
                } else if u64::from(w) * u64::from(h) <= 32 * 1024 * 1024 {
                    imageops::overlay(
                        img,
                        &imageops::resize(bitmap.as_ref(), w, h, imageops::FilterType::Triangle),
                        px,
                        py,
                    );
                }
            }
        }
        _ => {
            let points = line_points(mark);
            if points.len() == 1 {
                stroke(img, points[0], points[0], mark.stroke, mark.color);
            }
            for seg in points.windows(2) {
                stroke(img, seg[0], seg[1], mark.stroke, mark.color);
            }
        }
    }
}

thread_local! {
    static CHECKER: Pixels = from_rgba(RgbaImage::from_fn(16,16,|x,y| {
        if (x < 8) == (y < 8) { Rgba([240,241,246,255]) } else { Rgba([232,234,240,255]) }
    }));
}

fn canvas(s: &State, p: Palette, size: Point) -> El {
    let e = &s.editor.image;
    let pixels = if e.peek { &e.original_pixels } else { &e.frame };
    let (origin, scale) = e.layout(size);
    let (w, h) = e.current_dimensions();
    let mut stage = el()
        .key("image-canvas")
        .size(size[0], size[1])
        .clip_soft(0.0)
        .fill(p.sunken)
        .cursor(if e.eyedropper {
            rune::Cursor::Crosshair
        } else if s.editor.frozen() || e.tool == Tool::Pan {
            if e.gesture.is_some() {
                rune::Cursor::Grabbing
            } else {
                rune::Cursor::Grab
            }
        } else {
            match e.tool {
                Tool::Select => rune::Cursor::Default,
                Tool::Text => rune::Cursor::Text,
                _ => rune::Cursor::Crosshair,
            }
        })
        .label("图片编辑画布")
        .on_drag(|s: &mut State, drag, _| {
            let frozen = s.editor.frozen();
            s.editor.image.gesture(drag, &s.host, frozen);
        })
        .on_wheel(move |s: &mut State, event, _| {
            if event.cancelled || event.dy == 0.0 {
                return false;
            }
            let factor = (event.dy.clamp(-50.0, 50.0) * 0.004).exp();
            s.editor.image.zoom_at(size, [event.x, event.y], factor);
            true
        })
        .on_magnify(move |s: &mut State, event, _| {
            if event.cancelled || event.delta == 0.0 {
                return false;
            }
            s.editor
                .image
                .zoom_at(size, [event.x, event.y], 1.0 + event.delta);
            true
        });
    if let Some(pixels) = pixels {
        let width = w as f32 * scale;
        let height = h as f32 * scale;
        // Bound the transparency grid to the visible part even at 400% zoom.
        let left = origin[0].max(0.0);
        let top = origin[1].max(0.0);
        let right = (origin[0] + width).min(size[0]);
        let bottom = (origin[1] + height).min(size[1]);
        if right > left && bottom > top {
            stage = stage.child(
                el().absolute(left, top)
                    .size(right - left, bottom - top)
                    .pixels_tile(&CHECKER.with(Clone::clone), [16.0, 16.0]),
            );
        }
        stage = stage.child(
            el().key("image-content")
                .absolute(origin[0], origin[1])
                .size(width, height)
                .pixels(pixels),
        );
    }
    if e.peek {
        return stage;
    }
    let preview = e.gesture.as_ref().and_then(|g| g.preview.as_ref());
    if let Some([x, y, right, bottom]) = preview
        .filter(|m| m.tool == Tool::Crop)
        .map(|m| m.bounds)
        .or(e.crop)
    {
        // Keep the retained pixels at their actual color while dragging and after release.
        let (width, height) = (w as f32, h as f32);
        for (left, top, dx, dy) in [
            (0.0, 0.0, width, y),
            (0.0, bottom, width, height - bottom),
            (0.0, y, x, bottom - y),
            (right, y, width - right, bottom - y),
        ] {
            stage = stage.child(
                el().absolute(origin[0] + left * scale, origin[1] + top * scale)
                    .size(dx * scale, dy * scale)
                    .fill(Color::BLACK.alpha(0.42)),
            );
        }
        return stage.child(
            el().absolute(origin[0] + x * scale, origin[1] + y * scale)
                .size((right - x) * scale, (bottom - y) * scale)
                .border(1.5, p.accent),
        );
    }
    if let Some(mark) = preview {
        let color = if mark.tool == Tool::Mosaic {
            p.accent
        } else {
            e.hsv().to_color()
        };
        let [x, y, x2, y2] = mark.bounds;
        if matches!(mark.tool, Tool::Mosaic | Tool::Cover | Tool::Text) {
            let fill = if mark.tool == Tool::Cover {
                color
            } else {
                color.alpha(0.14)
            };
            stage = stage.child(
                el().absolute(origin[0] + x * scale, origin[1] + y * scale)
                    .size((x2 - x) * scale, (y2 - y) * scale)
                    .fill(fill)
                    .border(1.5, color),
            );
        } else {
            let points = line_points(mark)
                .into_iter()
                .map(|[x, y]| [origin[0] + x * scale, origin[1] + y * scale])
                .collect::<Vec<_>>();
            stage = stage.child(el().pin(Some(0.0), Some(0.0), Some(0.0), Some(0.0)).shape(
                Shape::new().stroke_with(
                    points,
                    false,
                    (mark.stroke * scale).max(1.0),
                    LineCap::Round,
                    color,
                ),
            ));
        }
    } else if let Some(mark) = e.selected.and_then(|i| e.document()?.marks.get(i)) {
        let [x, y, x2, y2] = mark.bounds;
        stage = stage
            .child(
                el().absolute(origin[0] + x * scale, origin[1] + y * scale)
                    .size(((x2 - x) * scale).max(1.0), ((y2 - y) * scale).max(1.0))
                    .border(1.5, p.accent),
            )
            .child(
                el().absolute(origin[0] + x2 * scale - 4.0, origin[1] + y2 * scale - 4.0)
                    .size(8.0, 8.0)
                    .fill(Color::WHITE)
                    .border(1.5, p.accent),
            );
    }
    stage
}

pub(super) fn toolbar(s: &State, p: Palette, width: f32, chrome: rune::ChromeInsets) -> El {
    let e = &s.editor.image;
    let compact = width - chrome.leading - chrome.trailing < 800.0;
    let mut bar = title_bar(chrome, p);
    let separator = || divider(p).mx(if compact { 4.0 } else { 8.0 });
    if !s.editor.frozen() {
        let ready = e.pending.is_none();
        let mut tools = row().key("image-tools").center_y();
        for (tool, name, glyph) in TOOLS {
            if matches!(tool, Tool::Pen | Tool::Mosaic) {
                tools = tools.child(separator());
            }
            let active = e.tool == tool;
            tools = tools.child(
                el().key(glyph)
                    .size(if compact { 28.0 } else { 35.0 }, 32.0)
                    .center()
                    .radius(7.0)
                    .tint_motion()
                    .jelly()
                    .fill(if active {
                        p.accent_soft
                    } else {
                        Color::TRANSPARENT
                    })
                    .hover(if active { p.accent_soft } else { p.hover })
                    .disabled(!ready)
                    .label(name)
                    .help(name)
                    .checked(active)
                    .focusable(ready)
                    .child(icon(
                        glyph,
                        19.0,
                        if active { p.accent } else { p.secondary },
                    ))
                    .on_press(move |s: &mut State, tx: &mut rune::Tx| {
                        let image = &mut s.editor.image;
                        if image.tool != tool {
                            image.crop = None;
                        }
                        image.tool = tool;
                        image.gesture = None;
                        image.selected = None;
                        image.color_picker_open = false;
                        image.eyedropper = false;
                        if tool == Tool::Text {
                            image.text.set_selection(0, image.text.text.len());
                            tx.focus("image-text", false);
                        }
                    }),
            );
        }
        let action = |name, glyph, enabled, f: fn(&mut State)| {
            toolbar_button("", glyph, 18.0, enabled && ready, p, f)
                .key(glyph)
                .label(name)
                .help(name)
                .w(if compact { 30.0 } else { 34.0 })
        };
        bar = bar
            .child(tools)
            .child(el().grow(1.0))
            .child(action(
                "撤销",
                "ArrowCounterClockwise",
                e.index > 0,
                |s| s.editor.image.travel(false),
            ))
            .child(action(
                "重做",
                "ArrowClockwise",
                e.index + 1 < e.history.len(),
                |s| s.editor.image.travel(true),
            ))
            .child(separator())
            .child(action(
                "顺时针旋转 90°",
                "ArrowBendUpRight",
                true,
                |s| s.editor.image.transform(Transform::Rotate),
            ))
            .child(action("水平翻转", "FlipHorizontal", true, |s| {
                s.editor.image.transform(Transform::FlipH)
            }))
            .child(action("垂直翻转", "FlipVertical", true, |s| {
                s.editor.image.transform(Transform::FlipV)
            }))
            .child(
                toolbar_button("重置", "", 0.0, ready, p, |s| {
                    s.editor.image.reset_confirm = true
                })
                .key("image-reset")
                .help("重置为原图"),
            )
            .child(separator());
    } else {
        bar = bar.child(el().grow(1.0));
    }
    bar.child(
        toolbar_button(
            if compact { "" } else { "按住查看原图" },
            "Eye",
            18.0,
            true,
            p,
            |_| {},
        )
        .key("image-peek")
        .label("按住查看原图")
        .help("按住查看原图")
        .on_pressing_change(|s: &mut State, pressed, _| s.editor.image.peek = pressed)
        .on_focus_change(|s: &mut State, focused, _| {
            if !focused {
                s.editor.image.peek = false;
            }
        })
        .on_key(|s: &mut State, event, _| {
            let hold =
                event.key == Key::Enter || matches!(&event.key, Key::Text(value) if value == " ");
            if hold {
                s.editor.image.peek = true;
            }
            hold
        })
        .on_key_up(|s: &mut State, event, _| {
            let hold =
                event.key == Key::Enter || matches!(&event.key, Key::Text(value) if value == " ");
            if hold {
                s.editor.image.peek = false;
            }
            hold
        }),
    )
}

fn viewport(cx: &Cx<State>) -> Point {
    cx.layout_size("image-viewport").unwrap_or_else(|| {
        let bars = super::EDITOR_BAR_HEIGHT + cx.chrome_insets().top + FOOTER_HEIGHT;
        [cx.window_width(), (cx.window_height() - bars).max(1.0)]
    })
}

pub(super) fn view(s: &State, p: Palette, cx: &Cx<State>) -> El {
    let mut root = col()
        .key("image-editor")
        .w_full()
        .grow(1.0)
        .min_h(0.0)
        .child(
            el().key("image-viewport")
                .w_full()
                .grow(1.0)
                .min_h(0.0)
                .clip_soft(0.0)
                .child(canvas(s, p, viewport(cx))),
        );
    let error = &s.editor.image.error;
    if !error.is_empty() {
        root = root.child(notice(error_text(error), p.danger_soft, p.danger));
    }
    root
}

fn zoom_controls(e: &ImageEditor, p: Palette, size: Point) -> El {
    let (_, zoom) = e.layout(size);
    let wide = size[0] >= 960.0;
    row()
        .key("image-zoom")
        .center_y()
        .child(
            toolbar_button("", "MagnifyingGlassMinus", 18.0, true, p, move |s| {
                s.editor.image.zoom(size, 0.8)
            })
            .key("image-zoom-out")
            .label("缩小")
            .help("缩小"),
        )
        .child(
            toolbar_button(
                &format!("{:.0}%", zoom * 100.0),
                "",
                0.0,
                true,
                p,
                move |s| {
                    s.editor.image.set_zoom(zoom, 1.0);
                },
            )
            .key("image-actual-size")
            .w(50.0)
            .px(0.0)
            .help("显示实际大小（100%）"),
        )
        .child(
            toolbar_button("", "MagnifyingGlassPlus", 18.0, true, p, move |s| {
                s.editor.image.zoom(size, 1.25)
            })
            .key("image-zoom-in")
            .label("放大")
            .help("放大"),
        )
        .child(
            toolbar_button(
                if wide { "适应窗口" } else { "" },
                "CornersOut",
                17.0,
                true,
                p,
                |s| {
                    s.editor.image.zoom = None;
                    s.editor.image.pan = [0.0, 0.0];
                },
            )
            .key("image-fit")
            .label("适应窗口")
            .help("适应窗口并居中"),
        )
}

pub(super) fn controls(s: &State, p: Palette, cx: &Cx<State>) -> El {
    let e = &s.editor.image;
    let size = viewport(cx);
    let wide = size[0] >= 900.0;
    let ready = e.pending.is_none();
    let mut bar = row()
        .key("image-controls")
        .grow(1.0)
        .min_w(0.0)
        .center_y()
        .gap(if wide { 12.0 } else { 7.0 });
    if wide || e.tool != Tool::Text || s.editor.frozen() || e.peek {
        bar = bar
            .child(zoom_controls(e, p, size))
            .child(divider(p).key("image-zoom-divider"));
    }
    if s.editor.frozen() {
        return bar.child(save_status(&s.editor, p, None));
    }
    if e.peek {
        return bar.child(label("正在查看原图", 12.0, 500.0, p.secondary));
    }
    if e.eyedropper {
        return bar
            .on_escape(|s: &mut State, _| s.editor.image.eyedropper = false)
            .child(label("点击图片取色", 12.0, 500.0, p.secondary).key("image-sample-hint"))
            .child(
                button("取消取色", ButtonStyle::Secondary, true, p, |s| {
                    s.editor.image.eyedropper = false
                })
                .key("image-cancel-sample")
                .h(30.0)
                .help("取消取色")
                .help_keys(["Esc"]),
            );
    }
    if let Some(index) = e.selected
        && let Some(mark) = e.document().and_then(|doc| doc.marks.get(index))
    {
        if mark.tool == Tool::Text {
            let at = mark.points[0];
            bar = bar.child(text_property(e, p)).child(
                button("更新文字", ButtonStyle::Secondary, ready, p, move |s| {
                    s.editor.image.request_text(&s.host, at, Some(index))
                })
                .h(30.0),
            );
        } else {
            bar = bar.child(label(mark.tool.title(), 12.0, 550.0, p.text));
        }
        return bar.child(
            button("删除标注", ButtonStyle::Danger, ready, p, |s| {
                s.editor.image.delete_selected()
            })
            .h(30.0)
            .key("image-delete-mark")
            .help("删除所选标注"),
        );
    }
    match e.tool {
        Tool::Select | Tool::Pan => {
            let (w, h) = e.current_dimensions();
            bar = bar.child(label(format!("{w} × {h} px"), 12.0, 400.0, p.secondary));
            bar.child(divider(p).key("image-size-divider"))
                .child(save_status(&s.editor, p, None))
        }
        Tool::Crop => {
            bar = bar.child(
                picker(
                    p,
                    "image-crop-ratio",
                    &["自由比例", "1 : 1", "16 : 9", "4 : 3", "3 : 4"],
                    e.ratio,
                    ready,
                    |s, index| {
                        s.editor.image.ratio = index;
                        s.editor.image.crop = None;
                    },
                )
                .h(30.0)
                .label("裁剪比例"),
            );
            if let Some(bounds) = e.crop
                && let Some(doc) = e.document()
            {
                if wide {
                    let [x, y, x2, y2] = clip_rect(bounds, &doc.base);
                    bar = bar.child(label(
                        format!("{} × {} px", x2 - x, y2 - y),
                        12.0,
                        500.0,
                        p.text,
                    ));
                }
                bar.child(
                    button("应用裁剪", ButtonStyle::Secondary, ready, p, |s| {
                        s.editor.image.transform(Transform::Crop)
                    })
                    .key("image-apply-crop")
                    .h(30.0),
                )
                .child(
                    button("取消裁剪", ButtonStyle::Quiet, ready, p, |s| {
                        s.editor.image.crop = None
                    })
                    .key("image-cancel-crop")
                    .h(30.0),
                )
            } else {
                bar.child(
                    label("拖动框选裁剪区域", 12.0, 400.0, p.secondary).key("image-crop-hint"),
                )
            }
        }
        Tool::Mosaic => {
            bar = bar.child(range(
                "像素块",
                6,
                48,
                e.pixel_size.unwrap_or(16),
                p,
                |s, value| {
                    s.editor.image.pixel_size = Some(value);
                },
            ));
            if wide {
                bar = bar.child(label("敏感信息建议使用实色遮挡", 12.0, 400.0, p.secondary));
            }
            bar
        }
        _ => annotation_controls(bar, e, p),
    }
}

fn annotation_controls(mut bar: El, e: &ImageEditor, p: Palette) -> El {
    let ready = e.pending.is_none();
    let caption = if e.tool == Tool::Cover {
        "遮挡颜色"
    } else {
        "颜色"
    };
    bar = bar.child(
        el().key("image-color")
            .size(30.0, 30.0)
            .padding(4.0)
            .radius(7.0)
            .fill(p.surface)
            .hover(p.hover)
            .border(1.0, p.strong_border)
            .label(caption)
            .help(caption)
            .jelly()
            .focusable(ready)
            .expanded(e.color_picker_open)
            .disabled(!ready)
            .on_press(|s: &mut State| s.editor.image.toggle_color_picker())
            .child(
                el().w_full()
                    .h_full()
                    .radius(4.0)
                    .fill(e.hsv().to_color())
                    .border(1.0, Color::BLACK.alpha(0.09)),
            ),
    );
    match e.tool {
        Tool::Cover => bar.child(label("实色遮挡 · 100% 不透明", 12.0, 400.0, p.secondary)),
        Tool::Text => bar
            .child(text_property(e, p))
            .child(font_size(e.font_size.unwrap_or(28), p))
            .child(
                picker(
                    p,
                    "image-text-font",
                    &["无衬线", "衬线", "等宽"],
                    e.font,
                    ready,
                    |s, index| s.editor.image.font = index,
                )
                .h(30.0)
                .px(7.0)
                .label("字体")
                .help("字体"),
            )
            .child(
                picker(
                    p,
                    "image-text-background",
                    &["透明", "白色", "深色"],
                    e.text_background,
                    ready,
                    |s, index| s.editor.image.text_background = index,
                )
                .h(30.0)
                .px(7.0)
                .label("背景")
                .help("文字背景"),
            ),
        _ => bar.child(range(
            "线条粗细",
            1,
            24,
            e.stroke.unwrap_or(4),
            p,
            |s, value| {
                s.editor.image.stroke = Some(value);
            },
        )),
    }
}

pub(super) fn overlays(mut root: El, e: &ImageEditor, p: Palette) -> El {
    if e.color_picker_open {
        let mut kit = Kit::neutral(p.dark);
        kit.c.text_base = p.text;
        kit.c.bg_base = p.surface;
        root = root.child(
            col()
                .key("image-color-panel")
                .anchored_fit("image-color", rune::Side::Top, Align::Start, 8.0)
                .w(238.0)
                .padding(12.0)
                .radius(12.0)
                .fill(p.surface)
                .border(1.0, p.strong_border)
                .shadow(8.0, 24.0, Color::BLACK.alpha(0.16))
                .occludes(true)
                .modal(true, |s: &mut State| {
                    s.editor.image.color_picker_open = false
                })
                .child(
                    ColorPicker::new(e.hsv())
                        .size(212.0, 120.0)
                        .swatches(COLORS.into_iter().filter_map(Hsv::from_hex))
                        .labels(color_label)
                        .hex_field(&e.color_hex, |s: &mut State| &mut s.editor.image.color_hex)
                        .on_change(|s: &mut State, hsv, _| s.editor.image.color = Some(hsv))
                        .eyedropper(e.eyedropper, |s: &mut State, _| {
                            s.editor.image.color_picker_open = false;
                            s.editor.image.eyedropper = true;
                        })
                        .build(&kit),
                ),
        );
    }
    if e.reset_confirm {
        root = root.child(
            modal(
                p,
                "重置图片？",
                "将恢复原图并清除当前草稿的裁剪和标注。",
                row()
                    .w_full()
                    .gap(9.0)
                    .justify_end()
                    .child(button("取消", ButtonStyle::Secondary, true, p, |s| {
                        s.editor.image.reset_confirm = false
                    }))
                    .child(button(
                        "重置为原图",
                        ButtonStyle::Danger,
                        true,
                        p,
                        |s| s.editor.image.reset(),
                    )),
            )
            .modal(false, |s: &mut State| s.editor.image.reset_confirm = false),
        );
    }
    root
}

fn color_label(label: ColorPickerLabel) -> Option<String> {
    match label {
        ColorPickerLabel::Square => Some("饱和度与亮度".into()),
        ColorPickerLabel::SquareValue {
            saturation,
            brightness,
        } => Some(format!("饱和度 {saturation}% · 亮度 {brightness}%")),
        ColorPickerLabel::Hue => Some("色相".into()),
        ColorPickerLabel::Hex => Some("十六进制色值".into()),
        ColorPickerLabel::Eyedropper | ColorPickerLabel::EyedropperHelp => {
            Some("在图片上取色".into())
        }
        ColorPickerLabel::Swatches => Some("建议颜色".into()),
        _ => None,
    }
}

fn range(
    title: &str,
    min: u32,
    max: u32,
    value: u32,
    p: Palette,
    change: fn(&mut State, u32),
) -> El {
    let fraction = (value - min) as f32 / (max - min) as f32;
    let update = move |s: &mut State, drag: &mut Drag, _: &mut rune::Tx| {
        if !drag.cancelled() && drag.w > 12.0 {
            let fraction = ((drag.x - 6.0) / (drag.w - 12.0)).clamp(0.0, 1.0);
            change(s, min + ((max - min) as f32 * fraction).round() as u32);
        }
    };
    row()
        .key(title)
        .center_y()
        .gap(6.0)
        .child(label(format!("{title}  {value}px"), 12.0, 550.0, p.secondary).w(88.0))
        .child(
            el().w(120.0)
                .h(22.0)
                .px(6.0)
                .center_y()
                .label(title)
                .focusable(true)
                .on_drag(update)
                .on_key(move |s: &mut State, key, _| {
                    let next = match key.key {
                        Key::Left | Key::Down => value.saturating_sub(1).max(min),
                        Key::Right | Key::Up => (value + 1).min(max),
                        _ => return false,
                    };
                    change(s, next);
                    true
                })
                .child(
                    el().w_full()
                        .h(4.0)
                        .radius(2.0)
                        .fill(p.strong_border)
                        .child(el().w_frac(fraction).h_full().radius(2.0).fill(p.accent))
                        .child(
                            el().absolute_frac(fraction, -1.1)
                                .ml(-6.0)
                                .size(12.0, 12.0)
                                .radius(6.0)
                                .fill(p.accent),
                        ),
                ),
        )
}

fn font_size(value: u32, p: Palette) -> El {
    let step = |symbol, name, next| {
        button(symbol, ButtonStyle::Quiet, next != value, p, move |s| {
            s.editor.image.font_size = Some(next)
        })
        .size(26.0, 28.0)
        .px(0.0)
        .label(name)
        .help(name)
    };
    row()
        .key("image-font-size")
        .center_y()
        .border(1.0, p.strong_border)
        .radius(7.0)
        .child(step("−", "减小字号", (value - 2).max(10)))
        .child(
            label(format!("{value}px"), 12.0, 500.0, p.text)
                .w(40.0)
                .align(Align::Center),
        )
        .child(step("+", "增大字号", (value + 2).min(200)))
}

fn text_property(e: &ImageEditor, p: Palette) -> El {
    text_input(&e.text, TextStyle::new(12.0, 400.0))
        .key("image-text")
        .label("文字内容")
        .help("输入文字后，点击图片添加标注")
        .w(0.0)
        .grow(1.0)
        .min_w(0.0)
        .max_w(260.0)
        .return_inserts_newline(true)
        .h(38.0)
        .wrap()
        .px(7.0)
        .py(4.0)
        .color(p.text)
        .fill(p.soft)
        .radius(6.0)
        .border(1.0, p.strong_border)
        .on_edit(|s: &mut State| &mut s.editor.image.text)
        .on_input_key(|s: &mut State, ev, tx| {
            ev.key == Key::Enter && !s.editor.image.text.is_composing() && s.key(ev, tx)
        })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn image_window(size: (f32, f32)) -> rune::Runtime<State> {
        let mut state = State {
            label: "clipboard-editor-7".into(),
            ..State::default()
        };
        let mut png = Cursor::new(Vec::new());
        DynamicImage::ImageRgba8(RgbaImage::from_pixel(240, 160, Rgba([20, 40, 80, 255])))
            .write_to(&mut png, ImageFormat::Png)
            .unwrap();
        state.shown(serde_json::Value::Null);
        state.reply(
            "editor-snapshot".into(),
            Ok(json!({
                "sourceId":7, "kind":"image", "image":STANDARD.encode(png.into_inner()),
                "width":240, "height":160, "plainCopy":false
            })),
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

    fn rect(rt: &rune::Runtime<State>, key: &str) -> [f32; 4] {
        rt.elements()
            .into_iter()
            .find(|el| el.key.as_deref() == Some(key))
            .unwrap()
            .rect
    }

    #[test]
    fn every_tool_keeps_the_same_full_width_canvas_and_clear_window_controls() {
        for size in [(1100., 760.), (720., 560.)] {
            let mut rt = image_window(size);
            let bounds = rect(&rt, "image-content");
            let mut right = 76.;
            for (tool, _, key) in TOOLS {
                let [x, y, w, h] = rect(&rt, key);
                assert!(x >= right && y + h <= 52., "{key} at {x}, {y}");
                right = x + w;
                rt.click(key);
                assert_eq!(rt.state.editor.image.tool, tool);
                assert_eq!(rect(&rt, "image-canvas"), [0., 52., size.0, size.1 - 106.]);
                assert_eq!(rect(&rt, "image-content"), bounds);
                if tool == Tool::Text {
                    assert!(rt.state.editor.image.text.focused);
                    assert!(rect(&rt, "image-text")[2] > 100.);
                }
            }
            assert!(rect(&rt, "ArrowCounterClockwise")[0] >= right);
            let [x, _, w, _] = rect(&rt, "image-peek");
            assert!(x + w <= size.0);
        }
    }

    #[test]
    fn selection_and_original_preview_leave_the_editable_image_in_place() {
        let mut rt = image_window((720., 560.));
        let bounds = rect(&rt, "image-content");
        rt.click("SquareFill");
        rt.pointer_down(325., 260.);
        rt.pointer_move(400., 300.);
        rt.pointer_up(400., 300.);
        rt.frame(1.0 / 60.0);
        rt.click("Cursor");
        rt.click("image-content");
        assert_eq!(rt.state.editor.image.selected, Some(0));
        assert_eq!(rect(&rt, "image-content"), bounds);
        let (x, y) = rt.find("image-peek").unwrap();
        rt.pointer_down(x, y);
        rt.frame(1.0 / 60.0);
        assert!(rt.state.editor.image.peek);
        rt.pointer_up(x, y);
        rt.frame(1.0 / 60.0);
        assert!(!rt.state.editor.image.peek);
        rt.click("image-delete-mark");
        assert!(!rt.state.editor.image.dirty());
    }

    #[test]
    fn color_picker_overlays_canvas_and_sampling_does_not_draw() {
        let mut rt = image_window((720., 560.));
        rt.click("PencilSimple");
        let bounds = rect(&rt, "image-content");
        rt.click("image-color");
        let [x, y, w, h] = rect(&rt, "image-color-panel");
        assert!(x >= 0. && y >= 52. && x + w <= 720. && y + h < rect(&rt, "image-color")[1]);
        assert_eq!(rect(&rt, "image-content"), bounds);
        rt.click("eyedropper");
        assert!(rt.state.editor.image.eyedropper);
        assert!(rt.find("image-color-panel").is_none());
        rt.click("image-content");
        assert_eq!(rt.state.editor.image.rgba(), [20, 40, 80, 255]);
        assert!(!rt.state.editor.image.dirty());
        rt.click("image-color");
        rt.click("eyedropper");
        rt.key(KeyEvent {
            key: Key::Escape,
            mods: Default::default(),
        });
        rt.frame(1.0 / 60.0);
        assert!(!rt.state.editor.image.eyedropper);
        rt.click("image-color");
        // The popover overlaps the center of this small image. Click just to its right.
        rt.pointer_down(x + w + 10., y + 10.);
        rt.pointer_up(x + w + 10., y + 10.);
        rt.frame(1.0 / 60.0);
        assert!(!rt.state.editor.image.color_picker_open);
        assert!(!rt.state.editor.image.dirty());
    }

    #[test]
    fn crop_can_be_cancelled_applied_and_undone_in_a_small_window() {
        let mut rt = image_window((720., 560.));
        rt.click("Crop");
        let drag_crop = |rt: &mut rune::Runtime<State>| {
            rt.pointer_down(300., 250.);
            rt.pointer_move(400., 310.);
            rt.pointer_up(400., 310.);
            rt.frame(1.0 / 60.0);
            assert!(rt.state.editor.image.crop.is_some());
        };
        drag_crop(&mut rt);
        rt.click_by_role("button", "取消裁剪");
        assert!(!rt.state.editor.image.dirty());
        drag_crop(&mut rt);
        rt.click_by_role("button", "应用裁剪");
        assert_eq!(rt.state.editor.image.current_dimensions(), (100, 60));
        rt.click("ArrowCounterClockwise");
        assert_eq!(rt.state.editor.image.current_dimensions(), (240, 160));
        rt.click("ArrowClockwise");
        assert_eq!(rt.state.editor.image.current_dimensions(), (100, 60));
    }

    #[test]
    fn saving_from_crop_preview_exports_the_selection_and_preserves_the_source() {
        let mut rt = image_window((720., 560.));
        let image = &mut rt.state.editor.image;
        image.crop = Some([15., 5., 130., 75.]);
        assert!(image.dirty());
        let (requests, replies) = std::sync::mpsc::channel();
        image
            .save(&Host {
                requests: Some(requests),
                ..Default::default()
            })
            .unwrap();
        let crate::protocol::Request::Call { args, .. } = replies.try_recv().unwrap() else {
            panic!()
        };
        let png = STANDARD
            .decode(args["draft"]["png"].as_str().unwrap())
            .unwrap();
        assert_eq!(
            image::load_from_memory(&png)
                .unwrap()
                .to_rgba8()
                .dimensions(),
            (115, 70)
        );
        assert_eq!(image.original.as_ref().unwrap().dimensions(), (240, 160));
        assert!(image.crop.is_none());
        image.travel(false);
        assert!(!image.dirty());
    }

    #[test]
    fn pointer_zoom_keeps_the_same_pixel_under_the_cursor_including_at_the_limit() {
        let mut editor = ImageEditor::default();
        editor.commit(Document {
            base: Arc::new(RgbaImage::new(200, 100)),
            marks: Vec::new(),
        });
        let size = [124., 160.];
        let cursor = [48., 65.];
        editor.pan = [6., -4.];
        let pixel = |editor: &ImageEditor| {
            let ([x, y], scale) = editor.layout(size);
            [(cursor[0] - x) / scale, (cursor[1] - y) / scale]
        };
        let before = pixel(&editor);
        for factor in [2., 100., 0.5] {
            editor.zoom_at(size, cursor, factor);
            assert_eq!(pixel(&editor), before);
        }
    }

    #[test]
    fn locked_crop_maintains_aspect_ratio_at_image_border() {
        let mut crop = Mark::new(Tool::Crop, [20.0, 20.0], [0, 0, 0, 255], 1.0, 1);
        crop.crop_to([100.0, 60.0], 100.0, 60.0, Some(1.0));
        assert_eq!(crop.bounds, [20.0, 20.0, 60.0, 60.0]);
        crop.crop_to([0.0, 0.0], 100.0, 60.0, Some(4.0 / 3.0));
        assert!(crop.bounds[0] >= 0.0 && crop.bounds[1] >= 0.0);
        let w = crop.bounds[2] - crop.bounds[0];
        let h = crop.bounds[3] - crop.bounds[1];
        assert!((w / h - 4.0 / 3.0).abs() < 0.00001);
    }

    #[test]
    fn cover_renders_opaque_and_preserves_pixels_outside_region() {
        let mut image = RgbaImage::from_pixel(3, 3, Rgba([20, 40, 80, 96]));
        let mut cover = Mark::new(Tool::Cover, [1.0, 1.0], [200, 90, 13, 1], 1.0, 16);
        cover.to([3.0, 3.0]);
        draw_mark(&mut image, &cover);
        assert_eq!(image.get_pixel(2, 2).0, [200, 90, 13, 255]);
        assert_eq!(image.get_pixel(0, 0).0, [20, 40, 80, 96]);
    }

    #[test]
    fn fit_keeps_compact_inset_and_zoom_preserves_canvas_center() {
        let mut editor = ImageEditor::default();
        editor.commit(Document {
            base: Arc::new(RgbaImage::new(200, 100)),
            marks: Vec::new(),
        });
        let (origin, zoom) = editor.layout([124.0, 160.0]);
        assert_eq!(zoom, 0.5);
        assert_eq!(origin, [12.0, 55.0]);

        editor.pan = [12.0, 8.0];
        editor.zoom([124.0, 160.0], 2.0);
        assert_eq!(editor.zoom, Some(1.0));
        assert_eq!(editor.pan, [24.0, 16.0]);
        editor.zoom([124.0, 160.0], 100.0);
        assert_eq!(editor.zoom, Some(4.0));
    }
}
