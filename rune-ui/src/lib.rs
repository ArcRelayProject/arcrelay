//! ArcRelay native desktop surfaces.
mod mask;
mod motion;
mod preview;
pub use mask::{MaskPixels, privacy_badge};
pub use preview::Preview;
pub mod protocol;

use protocol::Request;
use serde_json::Value;
use std::sync::mpsc::Sender;

/// Supplied by the launcher that owns the UI pipe, never by a navigation message.
#[derive(Clone, Copy, Default, Debug, PartialEq, Eq)]
enum Product {
    #[default]
    Suite,
    Clipboard,
    Input,
}

impl Product {
    fn name(self) -> &'static str {
        match self {
            Self::Suite => "ArcRelay",
            Self::Clipboard => "ArcRelay Clipboard",
            Self::Input => "ArcRelay Input",
        }
    }

    fn allows_window(self, label: &str) -> bool {
        match self {
            Self::Suite => true,
            _ if matches!(label, "main" | "permission-guide") => true,
            Self::Clipboard => {
                matches!(label, "clipboard" | "continuous-paste-hud")
                    || label.starts_with("clipboard-editor-")
            }
            Self::Input => false,
        }
    }
}

/// Start the native UI child for a specific desktop application.
pub fn run_product(product: &str, version: &str) {
    run_product_with_icon(product, version, None);
}

// Each UI child belongs to one executable for its entire lifetime. Resolve its
// bundled icon before Rune creates any thread-local image caches.
static PRODUCT_ICON: std::sync::OnceLock<&'static [u8]> = std::sync::OnceLock::new();

fn product_icon(fallback: &'static [u8]) -> &'static [u8] {
    PRODUCT_ICON.get().copied().unwrap_or(fallback)
}

pub fn run_product_with_icon(product: &str, version: &str, png: Option<&'static [u8]>) {
    if let Some(png) = png {
        PRODUCT_ICON
            .set(png)
            .expect("desktop icon already selected");
    }
    let product = match product {
        "suite" => Product::Suite,
        "clipboard" => Product::Clipboard,
        "input" => Product::Input,
        _ => panic!("unknown desktop product"),
    };
    runtime::run(product, version.to_owned())
}

#[derive(Default, Clone)]
pub struct Host {
    product: Product,
    version: String,
    label: String,
    presentation: std::rc::Rc<std::cell::Cell<u64>>,
    native: std::rc::Rc<std::cell::RefCell<Option<rune::WindowHandle>>>,
    requests: Option<Sender<Request>>,
    timer: Option<Sender<Option<std::time::Duration>>>,
    previews: Option<runtime::Queue>,
}

enum Paint {
    Thumbnail(String, Value),
    Render(String, preview::Layout),
    Select(String, (f32, f32), (f32, f32)),
    Word(String, (f32, f32)),
    All(String),
    DropDetail,
    Clear,
}

impl Host {
    fn input_timer(&self, interval_ms: Option<u64>) {
        if let Some(tx) = &self.timer {
            let _ = tx.send(interval_ms.map(std::time::Duration::from_millis));
        }
    }
    fn send(&self, request: Request) {
        if let Some(tx) = &self.requests {
            let _ = tx.send(request);
        }
    }
    pub fn call(&self, tag: impl Into<String>, command: &str, args: Value) {
        self.send(Request::Call {
            window: self.label.clone(),
            tag: tag.into(),
            command: command.to_owned(),
            args,
        });
    }
    pub fn hide(&self) {
        self.send(Request::Hide {
            window: self.label.clone(),
        });
    }
    pub fn render_html(
        &self,
        tag: impl Into<String>,
        html: String,
        width: u32,
        max_height: u32,
        dark: bool,
        scale: f32,
    ) {
        if let Some(tx) = &self.previews {
            tx(Paint::Render(
                tag.into(),
                preview::Layout {
                    html,
                    width,
                    max_height,
                    dark,
                    scale,
                },
            ));
        }
    }
    pub fn select_html_all(&self, tag: impl Into<String>) {
        if let Some(tx) = &self.previews {
            tx(Paint::All(tag.into()));
        }
    }
    pub fn select_html_word(&self, tag: impl Into<String>, at: (f32, f32)) {
        if let Some(tx) = &self.previews {
            tx(Paint::Word(tag.into(), at));
        }
    }
    pub fn select_html(&self, tag: impl Into<String>, from: (f32, f32), to: (f32, f32)) {
        if let Some(tx) = &self.previews {
            tx(Paint::Select(tag.into(), from, to));
        }
    }
}

pub mod auxiliary;
pub mod clipboard;
pub mod main_window;
mod promises;
mod runtime;
pub fn run() {
    run_product("suite", env!("CARGO_PKG_VERSION"));
}

impl std::fmt::Debug for Host {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Host")
            .field("label", &self.label)
            .finish_non_exhaustive()
    }
}

#[cfg(test)]
mod tests;
