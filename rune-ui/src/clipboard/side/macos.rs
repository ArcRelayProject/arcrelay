//! Use AppKit to move both native windows in one operation, including while
//! the event loop is tracking a title bar drag.
use super::{GAP, MARGIN};
use block2::RcBlock;
use objc2::{MainThreadMarker, rc::Retained, runtime::ProtocolObject};
use objc2_app_kit::{NSEvent, NSView, NSWindow, NSWindowDidMoveNotification, NSWindowOrderingMode};
use objc2_foundation::{NSNotification, NSNotificationCenter, NSObjectProtocol};
use rune::{WindowHandle, raw_window_handle::RawWindowHandle};
use std::{
    ptr::NonNull,
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
    },
};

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

// AppKit's native drag loop may not return control to Rune until mouse-up.
// Reposition the existing child synchronously, waking Rune only on a flip.
pub(super) struct Movement {
    token: Retained<ProtocolObject<dyn NSObjectProtocol>>,
    left: Arc<AtomicBool>,
}

impl Movement {
    pub(super) fn observe(
        picker: WindowHandle,
        preview: WindowHandle,
        initial_left: bool,
    ) -> Option<Self> {
        let parent = window(&picker)?;
        let left = Arc::new(AtomicBool::new(initial_left));
        let live = left.clone();
        let block = RcBlock::new(move |_: NonNull<NSNotification>| {
            let Some(child) = window(&preview) else {
                return;
            };
            let Some(parent) = child.parentWindow() else {
                return;
            };
            let Some(screen) = parent.screen() else {
                return;
            };
            let area = screen.visibleFrame();
            let panel = parent.frame();
            let preview = child.frame();
            let right_edge = panel.origin.x + panel.size.width;
            let before = (panel.origin.x - area.origin.x) as f32 - GAP - MARGIN;
            let after = (area.origin.x + area.size.width - right_edge) as f32 - GAP - MARGIN;
            let was_left = live.load(Ordering::Relaxed);
            let next = super::choose_left(before, after, preview.size.width as f32, Some(was_left));
            let bottom = area.origin.y + f64::from(MARGIN);
            let top = area.origin.y + area.size.height - f64::from(MARGIN) - preview.size.height;
            let aligned = panel.origin.y + panel.size.height - preview.size.height;
            let y = aligned.clamp(bottom, top.max(bottom));
            if next != was_left || (y - preview.origin.y).abs() >= 0.5 {
                let mut origin = preview.origin;
                origin.x = if next {
                    panel.origin.x - preview.size.width - f64::from(GAP)
                } else {
                    right_edge + f64::from(GAP)
                };
                // The move notification can precede AppKit translating the child.
                // Use the new parent frame for both axes on diagonal drags.
                origin.y = y;
                child.setFrameOrigin(origin);
                if next != was_left {
                    live.store(next, Ordering::Relaxed);
                    picker.wake_app();
                }
            }
        });
        // SAFETY: only observe this AppKit window on its posting thread. The
        // closure holds thread-safe handles and window() checks the main thread.
        let token = unsafe {
            NSNotificationCenter::defaultCenter().addObserverForName_object_queue_usingBlock(
                Some(NSWindowDidMoveNotification),
                Some(&parent),
                None,
                &block,
            )
        };
        Some(Self { token, left })
    }

    pub(super) fn left(&self) -> bool {
        self.left.load(Ordering::Relaxed)
    }
    pub(super) fn update(&self, left: bool) {
        self.left.store(left, Ordering::Relaxed);
    }
}

impl Drop for Movement {
    fn drop(&mut self) {
        // SAFETY: this is the token returned by the same center at registration.
        unsafe { NSNotificationCenter::defaultCenter().removeObserver((*self.token).as_ref()) }
    }
}
