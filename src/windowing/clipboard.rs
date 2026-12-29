use super::*;

#[cfg(target_os = "macos")]
pub type ClipboardPasteRecipient = Option<objc2::rc::Retained<objc2_app_kit::NSRunningApplication>>;

#[cfg(target_os = "macos")]
thread_local! {
    // Keep the actual application object, so a recycled PID cannot become the
    // recipient. This fallback belongs only to the current panel presentation.
    static CLIPBOARD_INVOKING_APP: std::cell::RefCell<ClipboardPasteRecipient> = const { std::cell::RefCell::new(None) };
}

pub fn destroy_clipboard_window(app: &DesktopHost) -> crate::host::Result<()> {
    crate::clipboard_drag::invalidate(app);
    CLIPBOARD_WINDOW_PINNED.store(false, Ordering::SeqCst);
    set_clipboard_context_menu_open(false);
    hide_clipboard_window(app)
}

pub fn sync_clipboard_window(app: &DesktopHost, enabled: bool) -> crate::host::Result<()> {
    if enabled {
        Ok(())
    } else {
        destroy_clipboard_window(app)
    }
}

pub fn show_clipboard_window(app: &DesktopHost) -> crate::host::Result<()> {
    if !crate::product::clipboard_active() {
        if crate::product::is_input() {
            return Ok(());
        }
        return crate::product::activate_clipboard()
            .map_err(|error| std::io::Error::other(error).into());
    }
    #[cfg(target_os = "macos")]
    return dispatch_appkit(app, "show clipboard", |app| {
        show_clipboard_window_on_main(&app)
    });
    #[cfg(not(target_os = "macos"))]
    show_clipboard_window_on_main(app)
}

fn show_clipboard_window_on_main(app: &DesktopHost) -> crate::host::Result<()> {
    let state = app.state::<DesktopState>();
    if !state.settings.snapshot().clipboard_enabled
        || crate::presence_access::clipboard_locked(&state)
    {
        return Ok(());
    }
    #[cfg(target_os = "macos")]
    remember_clipboard_invoking_application(app);
    #[cfg(target_os = "windows")]
    super::clipboard_windows::begin_native_session(app)?;
    let size = load_clipboard_window_size().unwrap_or(ClipboardWindowSize {
        width: CLIPBOARD_WINDOW_WIDTH,
        height: CLIPBOARD_WINDOW_HEIGHT,
    });
    let frame = clipboard_frame(app, &size);
    let preview_size = load_preview_size();
    crate::native_ui::show(
        app,
        CLIPBOARD_WINDOW_LABEL,
        serde_json::json!({
            "frame":frame, "pinned":clipboard_window_pinned(), "previewSize":preview_size
        }),
    )
}

#[cfg(target_os = "macos")]
fn clipboard_frame(_: &DesktopHost, size: &ClipboardWindowSize) -> Option<[f64; 4]> {
    use objc2_app_kit::{NSEvent, NSScreen};

    // Stay in AppKit points across displays with different backing scales.
    // Rune uses a top-left origin relative to the primary screen.
    let screens = NSScreen::screens(objc2::MainThreadMarker::new()?);
    let primary_height = screens.firstObject()?.frame().size.height;
    let mouse = NSEvent::mouseLocation();
    let screen = screens.iter().find(|screen| {
        let rect = screen.frame();
        mouse.x >= rect.origin.x
            && mouse.x < rect.origin.x + rect.size.width
            && mouse.y > rect.origin.y
            && mouse.y <= rect.origin.y + rect.size.height
    })?;
    let area = screen.visibleFrame();
    Some(mac_cursor_frame(
        primary_height,
        [mouse.x, mouse.y],
        [
            area.origin.x,
            area.origin.y,
            area.size.width,
            area.size.height,
        ],
        size,
    ))
}

#[cfg(any(target_os = "macos", test))]
fn mac_cursor_frame(
    primary_height: f64,
    [x, y]: [f64; 2],
    [sx, sy, w, h]: [f64; 4],
    size: &ClipboardWindowSize,
) -> [f64; 4] {
    near_cursor(
        [x, primary_height - y],
        [sx, primary_height - sy - h, w, h],
        size,
    )
}

#[cfg(not(target_os = "macos"))]
fn clipboard_frame(app: &DesktopHost, size: &ClipboardWindowSize) -> Option<[f64; 4]> {
    let point = app.cursor_position().ok()?;
    let monitor = app.monitor_from_point(point.x, point.y).ok()??;
    let scale = monitor.scale_factor();
    let area = monitor.work_area();
    let pos = area.position.to_logical::<f64>(scale);
    let bounds = area.size.to_logical::<f64>(scale);
    Some(near_cursor(
        [point.x / scale, point.y / scale],
        [pos.x, pos.y, bounds.width, bounds.height],
        size,
    ))
}

fn near_cursor([x, y]: [f64; 2], [sx, sy, w, h]: [f64; 4], size: &ClipboardWindowSize) -> [f64; 4] {
    let width = size.width.min(w);
    let height = size.height.min(h);
    let clamp = |point: f64, origin: f64, span: f64, dimension: f64| {
        let margin = ((span - dimension) / 2.).clamp(0., 12.);
        (point + 12.).clamp(
            origin + margin,
            (origin + span - dimension - margin).max(origin + margin),
        )
    };
    [
        clamp(x, sx, w, width),
        clamp(y, sy, h, height),
        width,
        height,
    ]
}

pub fn hide_clipboard_window(app: &DesktopHost) -> crate::host::Result<()> {
    let state = app.state::<DesktopState>();
    if crate::clipboard_drag::is_dragging()
        && state.settings.snapshot().clipboard_enabled
        && !crate::presence_access::clipboard_locked(&state)
    {
        return Ok(());
    }
    crate::commands::clear_clipboard_thumbnail_cache();
    state.text_selection.clear();
    #[cfg(target_os = "windows")]
    super::clipboard_windows::destroyed();
    crate::native_ui::hide(app, CLIPBOARD_WINDOW_LABEL)
}

pub fn toggle_clipboard_window(app: &DesktopHost) -> crate::host::Result<()> {
    if crate::native_ui::visible(app, CLIPBOARD_WINDOW_LABEL) {
        hide_clipboard_window(app)
    } else {
        show_clipboard_window(app)
    }
}

pub fn clipboard_window_pinned() -> bool {
    CLIPBOARD_WINDOW_PINNED.load(Ordering::SeqCst)
}

pub fn prepare_clipboard_window_for_paste(app: &DesktopHost) -> crate::host::Result<bool> {
    let pinned =
        clipboard_window_pinned() && crate::native_ui::visible(app, CLIPBOARD_WINDOW_LABEL);
    if pinned {
        if let Some(w) = crate::native_ui::window(app, CLIPBOARD_WINDOW_LABEL) {
            w.emit("native-order-out", ())?;
        }
    } else {
        hide_clipboard_window(app)?;
    }
    Ok(pinned)
}

pub fn restore_clipboard_window_after_paste(
    app: &DesktopHost,
    restore: bool,
) -> crate::host::Result<()> {
    if restore
        && clipboard_window_pinned()
        && crate::native_ui::visible(app, CLIPBOARD_WINDOW_LABEL)
    {
        if let Some(w) = crate::native_ui::window(app, CLIPBOARD_WINDOW_LABEL) {
            w.emit("native-order-front", ())?;
        }
    }
    Ok(())
}

pub fn clipboard_context_menu_open() -> bool {
    CLIPBOARD_CONTEXT_MENU_OPEN.load(Ordering::SeqCst)
}

pub fn set_clipboard_context_menu_open(open: bool) {
    CLIPBOARD_CONTEXT_MENU_OPEN.store(open, Ordering::SeqCst);
}

pub fn set_clipboard_window_pinned(app: &DesktopHost, pinned: bool) -> crate::host::Result<()> {
    CLIPBOARD_WINDOW_PINNED.store(pinned, Ordering::SeqCst);
    if let Some(w) = crate::native_ui::window(app, CLIPBOARD_WINDOW_LABEL) {
        w.emit("clipboard-window-pin-changed", pinned)?;
    }
    Ok(())
}

pub fn start_clipboard_window_drag(app: &DesktopHost) -> crate::host::Result<()> {
    if let Some(w) = crate::native_ui::window(app, CLIPBOARD_WINDOW_LABEL) {
        w.emit("native-drag-window", ())?;
    }
    Ok(())
}

fn clipboard_window_size_path() -> std::path::PathBuf {
    dirs::config_dir()
        .unwrap_or_else(|| std::path::PathBuf::from("."))
        .join(crate::product::config_name())
        .join("clipboard-window.json")
}

fn preview_size_path() -> std::path::PathBuf {
    clipboard_window_size_path().with_file_name("clipboard-preview.json")
}

fn load_preview_size() -> Option<[f64; 2]> {
    let bytes = std::fs::read(preview_size_path()).ok()?;
    let size: ClipboardWindowSize = serde_json::from_slice(&bytes).ok()?;
    Some([size.width, size.height])
}

pub fn save_preview_size(width: f64, height: f64) -> Result<(), String> {
    if !width.is_finite() || !height.is_finite() || width <= 0. || height <= 0. {
        return Err("Invalid preview size".into());
    }
    save_size(preview_size_path(), width, height)
}

fn load_clipboard_window_size() -> Option<ClipboardWindowSize> {
    let bytes = std::fs::read(clipboard_window_size_path()).ok()?;
    let size: ClipboardWindowSize = serde_json::from_slice(&bytes).ok()?;
    (size.width.is_finite()
        && size.height.is_finite()
        && size.width >= CLIPBOARD_WINDOW_MIN_WIDTH
        && size.height >= CLIPBOARD_WINDOW_MIN_HEIGHT)
        .then_some(size)
}

pub fn save_clipboard_size(width: f64, height: f64) -> Result<(), String> {
    if !width.is_finite()
        || !height.is_finite()
        || width < CLIPBOARD_WINDOW_MIN_WIDTH
        || height < CLIPBOARD_WINDOW_MIN_HEIGHT
    {
        return Err("invalid clipboard size".into());
    }
    save_size(clipboard_window_size_path(), width, height)
}

fn save_size(path: std::path::PathBuf, width: f64, height: f64) -> Result<(), String> {
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent).map_err(|error| error.to_string())?;
    }
    let bytes = serde_json::to_vec(&ClipboardWindowSize { width, height })
        .map_err(|error| error.to_string())?;
    std::fs::write(path, bytes).map_err(|error| error.to_string())
}

#[cfg(target_os = "macos")]
fn external_frontmost_application() -> ClipboardPasteRecipient {
    objc2_app_kit::NSWorkspace::sharedWorkspace()
        .frontmostApplication()
        .filter(|app| {
            app.processIdentifier() > 0
                && app.processIdentifier() as u32 != std::process::id()
                && !crate::native_ui::is_ui_process(app.processIdentifier() as u32)
        })
}

#[cfg(target_os = "macos")]
fn remember_clipboard_invoking_application(app: &DesktopHost) {
    debug_assert!(objc2::MainThreadMarker::new().is_some());
    let frontmost = external_frontmost_application();
    let visible = crate::native_ui::visible(app, CLIPBOARD_WINDOW_LABEL);
    // Re-showing an already visible panel must not overwrite its invoker with
    // ArcRelay. Opening a new presentation must not reuse an old recipient.
    if frontmost.is_some() || !visible {
        CLIPBOARD_INVOKING_APP.with(|saved| *saved.borrow_mut() = frontmost);
    }
}

#[cfg(target_os = "macos")]
pub fn clipboard_paste_recipient(
    app: &DesktopHost,
) -> crate::host::Result<ClipboardPasteRecipient> {
    dispatch_appkit(app, "capture clipboard paste recipient", |app| {
        let frontmost = external_frontmost_application();
        let panel_visible = crate::native_ui::visible(&app, CLIPBOARD_WINDOW_LABEL);
        Ok(frontmost.or_else(|| {
            panel_visible
                .then(|| CLIPBOARD_INVOKING_APP.with(|saved| saved.borrow().clone()))
                .flatten()
        }))
    })
}

#[cfg(target_os = "macos")]
pub fn prepare_clipboard_paste_target(
    app: &DesktopHost,
    original: ClipboardPasteRecipient,
) -> crate::host::Result<ClipboardPasteTarget> {
    dispatch_appkit(app, "prepare clipboard paste target", move |app| {
        let frontmost = external_frontmost_application();
        if let (Some(original), Some(current)) = (original.as_ref(), frontmost.as_ref()) {
            if original.processIdentifier() != current.processIdentifier() {
                return Err(crate::host::Error::Io(std::io::Error::other(
                    "paste target changed during clipboard preparation; paste cancelled",
                )));
            }
        }
        let recipient = original.or(frontmost);
        if recipient.as_ref().is_some_and(|app| app.isTerminated()) {
            return Err(crate::host::Error::Io(std::io::Error::other(
                "paste target has quit; content remains on clipboard",
            )));
        }
        // Match PasteGroup's ordering: surrender key status before deciding
        // whether the external recipient has regained focus.
        let restore_pinned_panel = prepare_clipboard_window_for_paste(&app)?;
        let restore_after_error = || {
            let _ = restore_clipboard_window_after_paste(&app, restore_pinned_panel);
        };
        if let Some(recipient) = recipient.as_ref() {
            match external_frontmost_application() {
                Some(current) if current.processIdentifier() != recipient.processIdentifier() => {
                    restore_after_error();
                    return Err(crate::host::Error::Io(std::io::Error::other(
                        "paste target changed; paste cancelled",
                    )));
                }
                None => {
                    // Request restoration once; later polls must never steal
                    // focus back after the user chooses another application.
                    use objc2_foundation::NSObjectProtocol;
                    let current = objc2_app_kit::NSApplication::sharedApplication(
                        objc2::MainThreadMarker::new().expect("AppKit main thread"),
                    );
                    if current.respondsToSelector(objc2::sel!(yieldActivationToApplication:)) {
                        current.yieldActivationToApplication(recipient);
                    }
                    if !recipient
                        .activateWithOptions(objc2_app_kit::NSApplicationActivationOptions::empty())
                    {
                        restore_after_error();
                        return Err(crate::host::Error::Io(std::io::Error::other(
                            "could not restore paste target; content remains on clipboard",
                        )));
                    }
                    tracing::debug!(
                        target_pid = recipient.processIdentifier(),
                        "requested clipboard paste target activation"
                    );
                }
                Some(_) => {}
            }
        }
        let target_pid = recipient.map(|app| app.processIdentifier());
        tracing::debug!(
            event = "clipboard.paste.focus_wait_started",
            ?target_pid,
            restore_pinned_panel,
            "waiting for clipboard paste target"
        );
        Ok(ClipboardPasteTarget::new(target_pid).with_pinned_panel_restore(restore_pinned_panel))
    })
}

#[cfg(target_os = "macos")]
pub fn clipboard_paste_target_ready(
    app: &DesktopHost,
    target: &mut ClipboardPasteTarget,
    elapsed: std::time::Duration,
) -> crate::host::Result<bool> {
    let (pid, focused) = dispatch_appkit(app, "check clipboard paste target", |app| {
        let pid = external_frontmost_application().map(|app| app.processIdentifier());
        let focused = crate::native_ui::window(&app, CLIPBOARD_WINDOW_LABEL)
            .is_some_and(|w| w.is_focused().unwrap_or(true));
        Ok((pid, focused))
    })?;
    target
        .observe(pid, focused, elapsed)
        .map_err(|error| crate::host::Error::Io(std::io::Error::other(error)))
}

/// Stable device-local identity for application-specific clipboard pins.
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, ts_rs::TS)]
#[serde(rename_all = "camelCase")]
pub struct ClipboardTargetApplication {
    pub id: String,
    pub name: String,
}

pub fn clipboard_target_application(
    _app: &DesktopHost,
) -> crate::host::Result<Option<ClipboardTargetApplication>> {
    #[cfg(target_os = "macos")]
    return dispatch_appkit(_app, "capture clipboard target application", |app| {
        // Remember external app changes while the panel is kept open, but never
        // replace the recipient with ArcRelay when a Rune control takes focus.
        if let Some(frontmost) = external_frontmost_application() {
            CLIPBOARD_INVOKING_APP.with(|saved| *saved.borrow_mut() = Some(frontmost));
        }
        let Some(recipient) = clipboard_paste_recipient(&app)? else {
            return Ok(None);
        };
        let id = recipient
            .bundleIdentifier()
            .map(|id| format!("macos:{id}"))
            .or_else(|| {
                recipient
                    .executableURL()
                    .and_then(|url| url.path())
                    .map(|path| format!("macos-executable:{path}"))
            });
        let name = recipient.localizedName().map(|name| name.to_string());
        Ok(id
            .zip(name)
            .map(|(id, name)| ClipboardTargetApplication { id, name }))
    });
    #[cfg(target_os = "windows")]
    return Ok(super::clipboard_windows::target_application());
    #[cfg(not(any(target_os = "macos", target_os = "windows")))]
    Ok(None)
}

#[cfg(test)]
mod position_tests {
    use super::*;

    #[test]
    fn mac_cursor_uses_screen_points_and_clamps_to_visible_frame() {
        let size = ClipboardWindowSize {
            width: 420.,
            height: 820.,
        };
        let work = [0., 88., 1920., 962.];
        assert_eq!(
            mac_cursor_frame(1080., [1200., 1000.], work, &size),
            [1212., 92., 420., 820.]
        );
        assert_eq!(
            mac_cursor_frame(1080., [1919., 1.], work, &size),
            [1488., 160., 420., 820.]
        );
        assert_eq!(
            mac_cursor_frame(1080., [-1300., 1170.], [-1440., 400., 1440., 900.], &size),
            [-1288., -152., 420., 820.]
        );
        assert_eq!(
            mac_cursor_frame(1080., [200., 400.], [0., 80., 1280., 720.], &size),
            [212., 280., 420., 720.]
        );
    }
}
