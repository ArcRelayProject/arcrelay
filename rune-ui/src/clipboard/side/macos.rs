//! Use AppKit to move both native windows in one operation, including while
//! the event loop is tracking a title bar drag.
use objc2::{MainThreadMarker, rc::Retained};
use objc2_app_kit::{NSEvent, NSView, NSWindow, NSWindowOrderingMode};
use rune::{WindowHandle, raw_window_handle::RawWindowHandle};

fn window(handle: &WindowHandle) -> Option<Retained<NSWindow>> {
    let _main = MainThreadMarker::new()?;
    handle
        .with_raw_handle(|raw| {
            let RawWindowHandle::AppKit(appkit) = raw.as_raw() else {
                return None;
            };
            // SAFETY: Rune keeps the NSView alive inside this borrow. Only the
            // retained window, never the borrowed view, escapes the closure.
            let view = unsafe { appkit.ns_view.cast::<NSView>().as_ref() };
            view.window()
        })
        .ok()
        .flatten()
}

pub(super) fn attach(picker: &WindowHandle, preview: &WindowHandle) {
    let (Some(parent), Some(child)) = (window(picker), window(preview)) else {
        return;
    };
    if std::ptr::eq(&*parent, &*child) || child.parentWindow().is_some() || preview.is_closed() {
        return;
    }
    // SAFETY: The newly created, independent preview has no parent. Both
    // windows are alive on the AppKit thread and belong to the same process.
    unsafe { parent.addChildWindow_ordered(&child, NSWindowOrderingMode::Above) };
}

pub(super) fn detach(preview: &WindowHandle) {
    if let Some(child) = window(preview)
        && let Some(parent) = child.parentWindow()
    {
        parent.removeChildWindow(&child);
    }
}

pub(super) fn tracking(preview: &WindowHandle) -> bool {
    NSEvent::pressedMouseButtons() & 1 != 0
        && window(preview).is_some_and(|w| w.parentWindow().is_some())
}
