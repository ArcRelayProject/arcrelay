use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};

use crate::host::DesktopHost;
use tray_icon::menu::{Menu, MenuItem};
use tray_icon::{MouseButton, MouseButtonState, TrayIconBuilder, TrayIconEvent};

use crate::backend::DesktopState;

mod clipboard;
#[cfg(any(target_os = "macos", test))]
mod clipboard_paste;
#[cfg(target_os = "windows")]
pub(crate) mod clipboard_windows;
#[cfg(any(target_os = "windows", test))]
pub(crate) mod clipboard_windows_policy;
mod continuous_paste;
mod permission_guide;
mod tray;
pub(crate) mod tray_transfer;

pub use clipboard::*;
#[cfg(target_os = "macos")]
pub use clipboard_paste::ClipboardPasteTarget;
pub use continuous_paste::*;
pub use permission_guide::*;
pub use tray::*;

static CLIPBOARD_WINDOW_PINNED: AtomicBool = AtomicBool::new(false);
static CLIPBOARD_CONTEXT_MENU_OPEN: AtomicBool = AtomicBool::new(false);
static MAIN_WINDOW_ACTIVE: AtomicBool = AtomicBool::new(false);
static MAIN_WINDOW_EXISTS: AtomicBool = AtomicBool::new(false);
#[cfg(target_os = "macos")]
static MAIN_DOCK_VISIBLE: AtomicBool = AtomicBool::new(true);
#[cfg(target_os = "macos")]
static MAIN_DOCK_VISIBILITY_REVISION: AtomicU64 = AtomicU64::new(0);
pub const CLIPBOARD_WINDOW_LABEL: &str = "clipboard";
pub const PERMISSION_GUIDE_WINDOW_LABEL: &str = "permission-guide";
const CLIPBOARD_WINDOW_WIDTH: f64 = 540.0;
const CLIPBOARD_WINDOW_HEIGHT: f64 = 820.0;
const CLIPBOARD_WINDOW_MIN_WIDTH: f64 = 420.0;
const CLIPBOARD_WINDOW_MIN_HEIGHT: f64 = 560.0;
#[derive(serde::Deserialize, serde::Serialize)]
struct ClipboardWindowSize {
    width: f64,
    height: f64,
}

#[cfg(target_os = "macos")]
fn dispatch_appkit<T: Send + 'static>(
    app: &DesktopHost,
    operation: &'static str,
    task: impl FnOnce(DesktopHost) -> crate::host::Result<T> + Send + 'static,
) -> crate::host::Result<T> {
    const MAIN_THREAD_DISPATCH_TIMEOUT: std::time::Duration = std::time::Duration::from_secs(5);
    let app = app.clone();
    if objc2::MainThreadMarker::new().is_some() {
        return task(app);
    }
    let (result_tx, result_rx) = std::sync::mpsc::sync_channel(1);
    app.clone().run_on_main_thread(move || {
        debug_assert!(objc2::MainThreadMarker::new().is_some());
        let _ = result_tx.send(task(app));
    })?;
    result_rx
        .recv_timeout(MAIN_THREAD_DISPATCH_TIMEOUT)
        .map_err(|error| {
            crate::host::Error::Io(std::io::Error::new(
                std::io::ErrorKind::TimedOut,
                format!("{operation} main-thread dispatch timed out: {error}"),
            ))
        })?
}

pub fn set_main_window_active(active: bool) {
    MAIN_WINDOW_ACTIVE.store(active, Ordering::SeqCst);
}

pub fn main_window_active() -> bool {
    MAIN_WINDOW_ACTIVE.load(Ordering::SeqCst)
}

pub fn set_main_window_exists(exists: bool) {
    MAIN_WINDOW_EXISTS.store(exists, Ordering::SeqCst);
    if !exists {
        set_main_window_active(false);
    }
}

#[cfg(target_os = "macos")]
pub fn main_window_exists() -> bool {
    MAIN_WINDOW_EXISTS.load(Ordering::SeqCst)
}

#[cfg(target_os = "macos")]
fn set_main_dock_visibility(app: &DesktopHost, visible: bool) {
    let revision = MAIN_DOCK_VISIBILITY_REVISION.fetch_add(1, Ordering::SeqCst) + 1;
    let changed = MAIN_DOCK_VISIBLE.swap(visible, Ordering::SeqCst) != visible;
    if changed {
        if let Err(error) = app.set_dock_visibility(visible) {
            tracing::warn!(visible, %error, "failed to update ArcRelay Dock visibility");
        }
    }

    if visible {
        return;
    }

    // macOS ignores a Dock-hide request made within one second of showing the
    // icon. Retry once so quickly reopening and closing the window cannot leave
    // a stale running-app icon behind. The revision prevents an old retry from
    // hiding the icon after the main window has been reopened.
    let app = app.clone();
    crate::application_runtime::spawn(async move {
        tokio::time::sleep(std::time::Duration::from_millis(1_100)).await;
        if MAIN_DOCK_VISIBILITY_REVISION.load(Ordering::SeqCst) != revision || main_window_exists()
        {
            return;
        }
        if let Err(error) = app.set_dock_visibility(false) {
            tracing::warn!(%error, "Failed to confirm hidden ArcRelay Dock icon");
        }
    });
}

pub fn main_window_destroyed(_app: &DesktopHost) {
    set_main_window_exists(false);
    #[cfg(target_os = "macos")]
    set_main_dock_visibility(_app, false);
}

pub fn setup_main_window(app: &DesktopHost) -> crate::host::Result<()> {
    let settings = app.state::<DesktopState>().settings.snapshot();
    if !settings.launch_silently {
        return ensure_main_window(app);
    }

    // Leave the main window uncreated until the user opens it from the tray.
    set_main_window_exists(false);
    #[cfg(target_os = "macos")]
    set_main_dock_visibility(app, false);
    Ok(())
}

pub fn ensure_main_window(app: &DesktopHost) -> crate::host::Result<()> {
    #[cfg(target_os = "macos")]
    {
        dispatch_appkit(app, "ensure main window", |app| {
            ensure_main_window_on_main(&app)
        })
    }
    #[cfg(not(target_os = "macos"))]
    ensure_main_window_on_main(app)
}

fn ensure_main_window_on_main(app: &DesktopHost) -> crate::host::Result<()> {
    #[cfg(target_os = "macos")]
    debug_assert!(objc2::MainThreadMarker::new().is_some());
    #[cfg(target_os = "macos")]
    set_main_dock_visibility(app, true);
    crate::native_ui::show(app, "main", serde_json::Value::Null)?;
    set_main_window_exists(true);
    Ok(())
}

pub fn request_main_window(app: DesktopHost) {
    if let Err(error) = ensure_main_window(&app) {
        tracing::error!(%error, "Failed to request ArcRelay window");
    }
}

pub fn open_clipboard_settings(app: &DesktopHost) -> Result<(), String> {
    tray::navigate(app, "settings:clipboard")
}
