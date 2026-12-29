use serde::{Deserialize, Serialize};
use serde_json::Value;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(super) enum Filter {
    #[default]
    All,
    Text,
    Image,
    Files,
    Collections,
    Favorites,
}

impl Filter {
    pub fn kind(self) -> Option<&'static str> {
        match self {
            Self::Text => Some("text"),
            Self::Image => Some("image"),
            Self::Files => Some("files"),
            _ => None,
        }
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "lowercase")]
pub(super) enum Kind {
    #[default]
    Text,
    Html,
    Image,
    Files,
}

impl Kind {
    pub fn is_text(self) -> bool {
        matches!(self, Self::Text | Self::Html)
    }
}

#[derive(Clone, Debug, Default, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub(super) struct Item {
    pub id: u64,
    pub kind: Kind,
    pub preview: String,
    pub source_app: Option<String>,
    pub first_captured_at_ms: i64,
    pub updated_at_ms: i64,
    pub size_bytes: u64,
    pub character_count: Option<u64>,
    pub item_count: u32,
    pub width: Option<u32>,
    pub height: Option<u32>,
    pub sensitive: bool,
    pub favorite: bool,
    pub labels: Vec<Label>,
    pub available: bool,
    pub source_device_name: Option<String>,
    pub text_syntax: Value,
}

#[derive(Clone, Debug, Default, Deserialize)]
#[serde(default)]
pub(super) struct Label {
    pub id: String,
    pub name: String,
    pub color: String,
}

#[derive(Clone, Copy, Debug, Deserialize, Eq, Hash, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub(super) struct Cursor {
    pub sort_at_ms: i64,
    pub id: u64,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub(super) struct Page {
    pub revision: u64,
    pub entries: Vec<Item>,
    pub next_cursor: Option<Cursor>,
    pub total_count: Option<u64>,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub(super) struct Timeline {
    pub revision: u64,
    pub entries: Vec<Item>,
    pub anchor: Option<Cursor>,
    pub newer_cursor: Option<Cursor>,
    pub older_cursor: Option<Cursor>,
    pub total_count: u64,
}

#[derive(Clone, Debug, Default, Deserialize)]
#[serde(default)]
pub(super) struct Application {
    pub id: String,
    pub name: String,
}

#[derive(Clone, Debug, Default, Deserialize)]
#[serde(default)]
pub(super) struct Peer {
    pub id: String,
    pub name: String,
    pub paired: bool,
}

#[derive(Clone, Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub(super) struct TextPreview {
    pub source: String,
    pub format: String,
    pub safe_html: Option<String>,
    pub render_limited: bool,
}

#[derive(Clone, Debug, Default, Deserialize)]
#[serde(default)]
pub(super) struct Ocr {
    pub text: String,
    pub blocks: Vec<OcrBlock>,
}

#[derive(Clone, Debug, Default, Deserialize)]
#[serde(default)]
pub(super) struct OcrBlock {
    pub text: String,
    pub left: f64,
    pub top: f64,
    pub width: f64,
    pub height: f64,
    pub points: Option<[OcrPoint; 4]>,
    pub characters: Vec<OcrCharacter>,
}

#[derive(Clone, Copy, Debug, Default, Deserialize)]
#[serde(default)]
pub(super) struct OcrPoint {
    pub x: f64,
    pub y: f64,
}

#[derive(Clone, Debug, Default, Deserialize)]
#[serde(default)]
pub(super) struct OcrCharacter {
    pub text: String,
    pub points: [OcrPoint; 4],
}

#[derive(Clone, Debug)]
pub(super) struct ImageCharacter {
    pub block: usize,
    pub text: String,
    pub points: [OcrPoint; 4],
}

impl Ocr {
    pub fn characters(&self) -> Vec<ImageCharacter> {
        let mut visible = Vec::new();
        for (block, line) in self.blocks.iter().enumerate() {
            if !line.characters.is_empty() {
                visible.extend(line.characters.iter().map(|character| ImageCharacter {
                    block,
                    text: character.text.clone(),
                    points: character.points,
                }));
                continue;
            }
            let [start_top, end_top, end_bottom, start_bottom] = line.points.unwrap_or([
                OcrPoint {
                    x: line.left,
                    y: line.top,
                },
                OcrPoint {
                    x: line.left + line.width,
                    y: line.top,
                },
                OcrPoint {
                    x: line.left + line.width,
                    y: line.top + line.height,
                },
                OcrPoint {
                    x: line.left,
                    y: line.top + line.height,
                },
            ]);
            let count = line.text.chars().count().max(1) as f64;
            let point = |a: OcrPoint, b: OcrPoint, ratio: f64| OcrPoint {
                x: a.x + (b.x - a.x) * ratio,
                y: a.y + (b.y - a.y) * ratio,
            };
            visible.extend(line.text.chars().enumerate().map(|(i, text)| {
                let start = i as f64 / count;
                let end = (i + 1) as f64 / count;
                ImageCharacter {
                    block,
                    text: text.to_string(),
                    points: [
                        point(start_top, end_top, start),
                        point(start_top, end_top, end),
                        point(start_bottom, end_bottom, end),
                        point(start_bottom, end_bottom, start),
                    ],
                }
            }));
        }
        visible
    }
}

#[derive(Clone, Debug, Default, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub(super) struct Shortcut {
    pub key: String,
    pub code: String,
    pub ctrl_key: bool,
    pub shift_key: bool,
    pub alt_key: bool,
    pub meta_key: bool,
    pub repeat: bool,
    pub generation: u64,
}

#[derive(Default)]
pub(super) struct RowPreview {
    pub revision: i64,
    pub image: Option<crate::Preview>,
    pub files: Vec<String>,
    pub file_error: bool,
    pub html: Option<String>,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(super) enum PreviewMenu {
    Format,
    Drag,
    Image,
}

pub(super) struct Preview {
    pub item: Item,
    pub serial: u64,
    pub text: Option<TextPreview>,
    pub image: Option<crate::Preview>,
    pub files: Vec<String>,
    pub ocr: Option<Ocr>,
    pub loading: bool,
    pub error: String,
    pub source_mode: bool,
    pub selection: String,
    pub selection_region: Option<[f32; 4]>,
    pub ocr_visible: bool,
    pub zoom: f32,
    pub pan: [f32; 2],
    pub rotation: i32,
    pub ocr_range: Option<(usize, usize)>,
    pub ocr_error: bool,
    pub drag_mode: &'static str,
    pub menu: Option<(PreviewMenu, usize)>,
}

impl Preview {
    pub fn showing_source(&self) -> bool {
        self.source_mode || self.text.as_ref().is_some_and(|text| text.render_limited)
    }

    pub fn choices(&self, menu: PreviewMenu) -> &'static [&'static str] {
        match menu {
            PreviewMenu::Format if self.text.as_ref().is_some_and(|t| t.render_limited) => {
                &["text", "html", "markdown"]
            }
            PreviewMenu::Format => &["text", "html", "markdown", "source"],
            PreviewMenu::Drag if self.item.kind == Kind::Html && self.selection.is_empty() => {
                &["auto", "plain_text", "rich_text", "text_file"]
            }
            PreviewMenu::Drag => &["auto", "plain_text", "text_file"],
            PreviewMenu::Image => &["zoom-out", "zoom-in", "rotate-left", "rotate-right", "sync"],
        }
    }

    pub fn current_choice(&self, menu: PreviewMenu) -> &str {
        match menu {
            PreviewMenu::Format if self.source_mode => "source",
            PreviewMenu::Format => self.text.as_ref().map_or("text", |t| t.format.as_str()),
            PreviewMenu::Drag if self.drag_mode == "rich_text" && !self.selection.is_empty() => {
                "plain_text"
            }
            PreviewMenu::Drag => self.drag_mode,
            PreviewMenu::Image => "zoom-in",
        }
    }

    pub fn open_menu(&mut self, menu: PreviewMenu) {
        let current = self.current_choice(menu);
        let active = self
            .choices(menu)
            .iter()
            .position(|&v| v == current)
            .unwrap_or(0);
        self.menu = Some((menu, active));
    }

    pub fn new(item: Item, serial: u64) -> Self {
        Self {
            loading: !item.sensitive,
            item,
            serial,
            text: None,
            image: None,
            files: Vec::new(),
            ocr: None,
            error: String::new(),
            source_mode: false,
            selection: String::new(),
            selection_region: None,
            ocr_visible: false,
            zoom: 1.0,
            pan: [0.0; 2],
            rotation: 0,
            ocr_range: None,
            ocr_error: false,
            drag_mode: "auto",
            menu: None,
        }
    }
}

#[derive(Debug, Default)]
pub(super) struct LabelDialog {
    pub item: Option<u64>,
    pub selected: Vec<String>,
    pub name: String,
    pub color: String,
    pub hsv: Option<rune_kit::Hsv>,
    pub color_picker: bool,
}

#[derive(Debug)]
pub(super) struct Menu {
    pub id: u64,
    pub x: f32,
    pub y: f32,
    pub page: MenuPage,
    pub active: usize,
    pub parent_active: usize,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum MenuPage {
    Root,
    Paste,
    Labels,
    Send,
}

#[derive(Clone, Debug)]
pub(super) enum Action {
    Submenu(MenuPage),
    Paste(&'static str),
    Type,
    Copy,
    Collect,
    Preview,
    Edit,
    Original,
    Nearby,
    Pin,
    Favorite,
    ManageLabels,
    SetLabel(String, bool),
    Send(String),
    Delete,
}

#[derive(Debug)]
pub(super) struct MenuEntry {
    pub label: String,
    pub icon: &'static str,
    pub action: Option<Action>,
    pub destructive: bool,
    pub checked: bool,
}

impl MenuEntry {
    pub fn action(label: impl Into<String>, icon: &'static str, action: Action) -> Self {
        Self {
            label: label.into(),
            icon,
            action: Some(action),
            destructive: false,
            checked: false,
        }
    }

    pub fn enabled(mut self, enabled: bool) -> Self {
        if !enabled {
            self.action = None;
        }
        self
    }

    pub fn separator() -> Self {
        Self {
            label: String::new(),
            icon: "",
            action: None,
            destructive: false,
            checked: false,
        }
    }
}

#[derive(Debug)]
pub(super) struct Drag {
    pub serial: u64,
    pub source_window: Option<String>,
    pub gesture: rune::AppDragId,
    pub token: Option<String>,
    pub item: Option<rune::DragItem>,
    pub started: bool,
}
