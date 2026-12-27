//! Use AppKit to move both native windows in one operation, including while
//! the event loop is tracking a title bar drag.
use super::Placement;
use block2::RcBlock;
use objc2::{MainThreadMarker, rc::Retained, runtime::ProtocolObject};
use objc2_app_kit::{NSEvent, NSView, NSWindow, NSWindowDidMoveNotification, NSWindowOrderingMode};
use objc2_foundation::{NSNotification, NSNotificationCenter, NSObjectProtocol};
use rune::{WindowHandle, raw_window_handle::RawWindowHandle};
use std::{
    ptr::NonNull,
    sync::{Arc, Mutex},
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
    placement: Arc<Mutex<Placement>>,
}

impl Movement {
    pub(super) fn observe(
        picker: WindowHandle,
        preview: WindowHandle,
        initial: Placement,
    ) -> Option<Self> {
        let parent = window(&picker)?;
        let placement = Arc::new(Mutex::new(initial));
        let live = placement.clone();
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
            let bubble = child.frame();
            let right_edge = panel.origin.x + panel.size.width;
            let before = (panel.origin.x - area.origin.x) as f32 - super::MARGIN;
            let after = (area.origin.x + area.size.width - right_edge) as f32 - super::MARGIN;
            let mut place = live.lock().unwrap_or_else(|e| e.into_inner());
            let was_left = place.left;
            let next = super::choose_left(before, after, bubble.size.width as f32, Some(was_left));
            if next != was_left {
                let mut origin = bubble.origin;
                origin.x = if next {
                    panel.origin.x - bubble.size.width
                } else {
                    right_edge
                };
                // The move notification can precede AppKit translating the child.
                // Use the new parent frame for both axes on diagonal drags.
                origin.y = panel.origin.y + panel.size.height
                    - f64::from(place.top_offset)
                    - bubble.size.height;
                place.left = next;
                drop(place);
                child.setFrameOrigin(origin);
                picker.wake_app();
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
        Some(Self { token, placement })
    }

    pub(super) fn left(&self) -> bool {
        self.placement
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .left
    }
    pub(super) fn update(&self, place: Placement) {
        *self.placement.lock().unwrap_or_else(|e| e.into_inner()) = place;
    }
}

impl Drop for Movement {
    fn drop(&mut self) {
        // SAFETY: this is the token returned by the same center at registration.
        unsafe { NSNotificationCenter::defaultCenter().removeObserver((*self.token).as_ref()) }
    }
}
