//! Only sanitized host fragments reach Blitz. No network, navigation or file provider.
use anyrender::render_to_buffer;
use anyrender_vello_cpu::VelloCpuImageRenderer;
use blitz_dom::DocumentConfig;
use blitz_html::HtmlDocument;
use blitz_traits::shell::{ColorScheme, Viewport};
use rune::Pixels;

#[derive(Clone)]
pub struct Preview {
    pub pixels: Pixels,
    pub width: f32,
    pub height: f32,
    pub selection: Option<String>,
}

pub(crate) struct Layout {
    pub html: String,
    pub width: u32,
    pub max_height: u32,
    pub dark: bool,
    pub scale: f32,
}

pub(crate) struct Document {
    dom: HtmlDocument,
    width: u32,
    height: u32,
    scale: f32,
}

impl Document {
    pub fn new(input: Layout) -> Result<Self, String> {
        if input.width == 0
            || input.max_height == 0
            || input.html.len() > 1024 * 1024
            || !input.scale.is_finite()
            || input.scale <= 0.0
        {
            return Err("Invalid HTML preview bounds".into());
        }
        let scale = input.scale.clamp(1.0, 3.0);
        let width = (input.width as f32 * scale).ceil() as u32;
        if width > 8192 {
            return Err("HTML preview is too wide".into());
        }
        // Keep transient bitmaps bounded, including on high-density displays.
        let max_height = ((input.max_height as f32 * scale).ceil() as u32)
            .min(8192)
            .min(8_388_608 / width);
        let scheme = if input.dark {
            ColorScheme::Dark
        } else {
            ColorScheme::Light
        };
        let class = if input.max_height > 150 {
            "detail"
        } else {
            "row"
        };
        let html = format!(
            "<!doctype html><meta charset=utf-8><style>{}</style><body class={class}>{}</body>",
            include_str!("preview.css"),
            input.html
        );
        let mut dom = HtmlDocument::from_html(
            &html,
            DocumentConfig {
                viewport: Some(Viewport::new(width, max_height, scale, scheme)),
                ..Default::default()
            },
        );
        dom.resolve_at_time_origin();
        let height = ((dom.root_element().final_layout().size.height * scale).ceil() as u32)
            .clamp(1, max_height);
        Ok(Self {
            dom,
            width,
            height,
            scale,
        })
    }

    pub fn select(&mut self, from: (f32, f32), to: (f32, f32)) {
        self.dom.clear_text_selection();
        if let (Some((start, i)), Some((end, j))) = (
            self.dom.find_text_position(from.0, from.1),
            self.dom.find_text_position(to.0, to.1),
        ) {
            self.dom.set_text_selection(start, i, end, j);
        }
    }

    pub fn select_all(&mut self) {
        self.dom.clear_text_selection();
        // Layout children include anonymous inline blocks that would be
        // skipped by a traversal limited to HTML element nodes.
        let mut stack = vec![self.dom.root_element().id];
        let mut first = None;
        let mut last = None;
        while let Some(id) = stack.pop() {
            let Some(node) = self.dom.get_node(id) else {
                continue;
            };
            if let Some(layout) = node
                .element_data()
                .and_then(|n| n.inline_layout_data.as_ref())
                && !layout.text.is_empty()
            {
                first.get_or_insert(id);
                last = Some((id, layout.text.len()));
            }
            if let Some(children) = node.layout_children.borrow().as_ref() {
                stack.extend(children.iter().rev().copied());
            }
        }
        if let (Some(anchor), Some((focus, end))) = (first, last) {
            self.dom.set_text_selection(anchor, 0, focus, end);
        }
    }

    pub fn select_word(&mut self, at: (f32, f32)) {
        use unicode_segmentation::UnicodeSegmentation;
        self.dom.clear_text_selection();
        let Some((id, offset)) = self.dom.find_text_position(at.0, at.1) else {
            return;
        };
        let Some(layout) = self
            .dom
            .get_node(id)
            .and_then(|n| n.element_data())
            .and_then(|node| node.inline_layout_data.as_ref())
        else {
            return;
        };
        // Blitz offsets are UTF-8 byte indices in the shaped inline paragraph.
        let hit = layout
            .text
            .split_word_bound_indices()
            .find_map(|(start, word)| {
                let end = start + word.len();
                (start <= offset
                    && (offset < end || end == layout.text.len())
                    && !word.trim().is_empty())
                .then_some((start, end))
            });
        if let Some((start, end)) = hit {
            self.dom.set_text_selection(id, start, id, end);
        }
    }

    pub fn paint(&mut self) -> Preview {
        let Self {
            width: w,
            height: h,
            scale,
            ..
        } = *self;
        let rgba = render_to_buffer::<VelloCpuImageRenderer, _>(
            |scene| blitz_paint::paint_scene(scene, &mut self.dom, 1.0, w, h, 0, 0),
            w,
            h,
        );
        Preview {
            pixels: Pixels::from_rgba(w, h, rgba),
            width: w as f32 / scale,
            height: h as f32 / scale,
            selection: self.dom.get_selected_text(),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sample() -> Layout {
        Layout { html: "<p>Hello <strong>ArcRelay</strong></p><table><tr><td>中文</td><td>42</td></tr></table>".into(),
            width: 320, max_height: 200, scale: 2.0, dark: false }
    }

    #[test]
    fn paints_and_selects_without_window_or_tokio() {
        let mut doc = Document::new(sample()).unwrap();
        let frame = doc.paint();
        assert!(
            frame.height > 32. && frame.height < 200.,
            "{}",
            frame.height
        );
        let (w, h, pixels) = frame.pixels.to_rgba().unwrap();
        assert_eq!(w, 640);
        assert_eq!(pixels.len(), (w * h * 4) as usize);
        assert!(
            pixels
                .as_chunks::<4>()
                .0
                .iter()
                .any(|p| p[0] < 128 && p[3] == 255)
        );
        doc.select((0.5, 8.), (30., 8.));
        assert!(doc.paint().selection.unwrap().starts_with("Hell"));
        doc.select_word((14., 8.));
        assert_eq!(doc.paint().selection.as_deref(), Some("Hello"));
        doc.select_all();
        let text = doc.paint().selection.unwrap();
        assert!(
            text.starts_with("Hello") && text.contains("中文") && text.ends_with("42"),
            "{text:?}"
        );
        let mut dark = Document::new(Layout {
            dark: true,
            ..sample()
        })
        .unwrap();
        assert_ne!(dark.paint().pixels.rgba(), pixels);
    }

    #[test]
    fn rejects_invalid_sizes_before_layout() {
        for width in [0, u32::MAX] {
            assert!(Document::new(Layout { width, ..sample() }).is_err());
        }
        assert!(
            Document::new(Layout {
                scale: f32::NAN,
                ..sample()
            })
            .is_err()
        );
    }
}
