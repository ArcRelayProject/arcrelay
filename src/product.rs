//! Executable identity. Never select the product or its update key from argv.
use crate::host::{self, DesktopHost};
use std::sync::OnceLock;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Product {
    Suite,
    Clipboard,
    Input,
}

#[derive(Clone, Copy)]
pub struct Standalone {
    pub product: Product,
    pub version: &'static str,
    pub updater_key: &'static str,
    pub tray_icon: &'static [u8],
}

static APP: OnceLock<Standalone> = OnceLock::new();
static ACTIVE: OnceLock<(bool, bool)> = OnceLock::new();
static NETWORK: OnceLock<bool> = OnceLock::new();

pub(crate) fn install(app: Standalone) {
    assert_ne!(app.product, Product::Suite);
    assert!(APP.set(app).is_ok(), "desktop product already selected");
}
pub(crate) fn current() -> Product {
    APP.get().map_or(Product::Suite, |app| app.product)
}
impl Product {
    pub fn code(self) -> &'static str {
        match self {
            Self::Suite => "suite",
            Self::Clipboard => "clipboard",
            Self::Input => "input",
        }
    }
    pub fn title(self) -> &'static str {
        match self {
            Self::Suite => "ArcRelay",
            Self::Clipboard => "ArcRelay Clipboard",
            Self::Input => "ArcRelay Input",
        }
    }
    pub fn id(self) -> &'static str {
        match self {
            Self::Suite => host::IDENTIFIER,
            Self::Clipboard => "com.arcrelay.clipboard",
            Self::Input => "com.arcrelay.input",
        }
    }
    pub fn executable(self) -> &'static str {
        match self {
            Self::Suite => "arcrelay-desktop",
            Self::Clipboard => "arcrelay-clipboard",
            Self::Input => "arcrelay-input-desktop",
        }
    }
    pub fn repository(self) -> &'static str {
        match self {
            Self::Suite => "ArcRelayProject/arcrelay",
            Self::Clipboard => "ArcRelayProject/arcrelay-clipboard",
            Self::Input => "ArcRelayProject/arcrelay-input-desktop",
        }
    }
}
pub fn code() -> &'static str {
    current().code()
}
pub fn is_suite() -> bool {
    current() == Product::Suite
}
pub fn is_clipboard() -> bool {
    current() == Product::Clipboard
}
pub fn is_input() -> bool {
    current() == Product::Input
}
pub fn name() -> &'static str {
    current().title()
}
pub fn config_name() -> &'static str {
    name()
}
pub fn executable() -> &'static str {
    current().executable()
}
pub fn bundle_id() -> &'static str {
    current().id()
}
pub fn repo() -> &'static str {
    current().repository()
}
pub fn version() -> &'static str {
    APP.get().map_or(host::VERSION, |p| p.version)
}
pub fn updater_key() -> Option<&'static str> {
    APP.get().map(|p| p.updater_key)
}
pub fn tray_icon() -> Option<&'static [u8]> {
    APP.get().map(|p| p.tray_icon)
}
pub fn clipboard_active() -> bool {
    ACTIVE.get().map_or(!is_input(), |p| p.0)
}
pub fn input_active() -> bool {
    ACTIVE.get().map_or(!is_clipboard(), |p| p.1)
}
pub fn network_enabled() -> bool {
    NETWORK.get().copied().unwrap_or(!is_clipboard())
}
pub fn configure_network(clipboard_sync: bool) -> bool {
    *NETWORK.get_or_init(|| is_suite() || input_active() || (clipboard_active() && clipboard_sync))
}
pub fn activate_clipboard() -> Result<(), String> {
    host::ownership::activate("clipboard")
}
pub fn activate_input() -> Result<(), String> {
    host::ownership::activate("input")
}

pub(crate) fn open(app: &DesktopHost, feature: &str) {
    let result = match feature {
        "clipboard" if clipboard_active() => {
            crate::windowing::show_clipboard_window(app).map_err(|e| e.to_string())
        }
        "input" if input_active() => crate::windowing::open_input_window(app),
        _ => return,
    };
    if let Err(error) = result {
        tracing::warn!(%error, "feature activation failed");
    }
}
pub fn acquire(app: &DesktopHost) -> std::io::Result<Vec<host::instance::Instance>> {
    let (hooks, clipboard, input) = host::ownership::acquire(app)?;
    ACTIVE
        .set((clipboard, input))
        .map_err(|_| std::io::Error::other("already initialized"))?;
    Ok(hooks)
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn products_are_disjoint_before_startup() {
        assert!(tokio::runtime::Handle::try_current().is_err());
        let products = [Product::Suite, Product::Input, Product::Clipboard];
        for p in products {
            for q in products {
                if p != q {
                    assert_ne!(p.id(), q.id());
                    assert_ne!(p.title(), q.title());
                    assert_ne!(p.repository(), q.repository());
                    assert_ne!(p.executable(), q.executable());
                }
            }
        }
        assert!(is_suite() && clipboard_active() && input_active() && network_enabled());
    }
}
