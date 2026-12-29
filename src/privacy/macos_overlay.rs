use super::{MaskStyle, NativeWindow};
use crate::host::DesktopHost;
use core_graphics::display::{CGDirectDisplayID, CGDisplayRegisterReconfigurationCallback};
use objc2::rc::Retained;
use objc2::{define_class, msg_send, sel, MainThreadMarker, MainThreadOnly};
use objc2_app_kit::{
    NSAutoresizingMaskOptions, NSBackingStoreType, NSColor, NSImage, NSImageScaling, NSImageView,
    NSNormalWindowLevel, NSPanel, NSView, NSVisualEffectBlendingMode, NSVisualEffectMaterial,
    NSVisualEffectState, NSVisualEffectView, NSWindowCollectionBehavior, NSWindowOrderingMode,
    NSWindowStyleMask, NSWorkspace, NSWorkspaceDidActivateApplicationNotification,
    NSWorkspaceDidHideApplicationNotification, NSWorkspaceDidLaunchApplicationNotification,
    NSWorkspaceDidTerminateApplicationNotification, NSWorkspaceDidUnhideApplicationNotification,
};
use objc2_foundation::{
    NSData, NSNotification, NSObject, NSObjectProtocol, NSPoint, NSRect, NSSize,
};
use std::cell::RefCell;
use std::collections::{HashMap, HashSet};
use std::ffi::c_void;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, OnceLock};
use tokio::sync::Notify;

static EVENT_WAKE: OnceLock<Arc<Notify>> = OnceLock::new();
static FORCE_OVERLAY_REFRESH: OnceLock<Arc<AtomicBool>> = OnceLock::new();
static DISPLAY_CALLBACK_RESULT: OnceLock<Result<(), String>> = OnceLock::new();

define_class!(
    #[unsafe(super(NSObject))]
    #[name = "ArcRelayPrivacyWorkspaceObserver"]
    #[thread_kind = MainThreadOnly]
    #[ivars = ()]
    struct WorkspaceObserver;

    unsafe impl NSObjectProtocol for WorkspaceObserver {}

    impl WorkspaceObserver {
        #[unsafe(method(workspaceApplicationChanged:))]
        fn workspace_application_changed(&self, _notification: &NSNotification) {
            notify_refresh(true);
        }
    }
);

#[derive(Clone, Copy, PartialEq)]
struct Geometry {
    x: f64,
    y: f64,
    width: f64,
    height: f64,
}

struct NativeOverlay {
    panel: Retained<NSPanel>,
    content_view: Retained<NSView>,
    effect_view: Retained<NSVisualEffectView>,
    badge: Retained<NSImageView>,
    app_name: String,
    rendered: Option<(MaskStyle, bool)>,
    geometry: Geometry,
    style: MaskStyle,
}

thread_local! {
    static OVERLAYS: RefCell<HashMap<u64, NativeOverlay>> = RefCell::new(HashMap::new());
    static WORKSPACE_OBSERVER: RefCell<Option<Retained<WorkspaceObserver>>> = const { RefCell::new(None) };
}

extern "C" {
    fn CGMainDisplayID() -> u32;
    fn CGDisplayBounds(display: u32) -> core_graphics::geometry::CGRect;
}

pub fn install_event_wake(
    app: &DesktopHost,
    wake: Arc<Notify>,
    force_overlay_refresh: Arc<AtomicBool>,
) {
    let _ = EVENT_WAKE.set(wake);
    let _ = FORCE_OVERLAY_REFRESH.set(force_overlay_refresh);
    DISPLAY_CALLBACK_RESULT.get_or_init(|| {
        let result = unsafe {
            CGDisplayRegisterReconfigurationCallback(
                display_reconfigured,
                std::ptr::null::<c_void>(),
            )
        };
        if result == 0 {
            Ok(())
        } else {
            Err(format!("display callback registration failed: {result:?}"))
        }
    });

    if let Err(error) = app.run_on_main_thread(install_workspace_observer) {
        tracing::warn!(%error, "Failed to install privacy workspace observer");
    }
}

unsafe extern "C" fn display_reconfigured(
    _display: CGDirectDisplayID,
    _flags: u32,
    _user_info: *const c_void,
) {
    notify_refresh(false);
}

fn notify_refresh(force_overlay_refresh: bool) {
    if force_overlay_refresh {
        if let Some(force_refresh) = FORCE_OVERLAY_REFRESH.get() {
            force_refresh.store(true, Ordering::SeqCst);
        }
    }
    if let Some(wake) = EVENT_WAKE.get() {
        wake.notify_one();
    }
}

fn install_workspace_observer() {
    WORKSPACE_OBSERVER.with(|storage| {
        if storage.borrow().is_some() {
            return;
        }
        let Some(marker) = MainThreadMarker::new() else {
            tracing::warn!("Privacy workspace observer must be installed on the main thread");
            return;
        };
        let observer = WorkspaceObserver::new(marker);
        let center = NSWorkspace::sharedWorkspace().notificationCenter();
        for name in [
            unsafe { NSWorkspaceDidActivateApplicationNotification },
            unsafe { NSWorkspaceDidHideApplicationNotification },
            unsafe { NSWorkspaceDidUnhideApplicationNotification },
            unsafe { NSWorkspaceDidLaunchApplicationNotification },
            unsafe { NSWorkspaceDidTerminateApplicationNotification },
        ] {
            unsafe {
                center.addObserver_selector_name_object(
                    &observer,
                    sel!(workspaceApplicationChanged:),
                    Some(name),
                    None,
                );
            }
        }
        *storage.borrow_mut() = Some(observer);
    });
}

pub fn reconcile(
    windows: &[NativeWindow],
    style: MaskStyle,
    force_reorder: bool,
) -> Result<(), String> {
    let main_height = unsafe { CGDisplayBounds(CGMainDisplayID()).size.height };
    let wanted = windows
        .iter()
        .map(|window| window.id)
        .collect::<HashSet<_>>();
    let removed = OVERLAYS.with(|storage| {
        let mut overlays = storage.borrow_mut();
        let stale = overlays
            .keys()
            .filter(|id| !wanted.contains(id))
            .copied()
            .collect::<Vec<_>>();
        stale
            .into_iter()
            .filter_map(|id| overlays.remove(&id))
            .collect::<Vec<_>>()
    });
    for overlay in removed {
        overlay.panel.close();
    }

    OVERLAYS.with(|storage| {
        let mut overlays = storage.borrow_mut();
        for target in windows {
            let geometry = Geometry {
                x: target.x,
                y: main_height - target.y - target.height,
                width: target.width,
                height: target.height,
            };
            let (overlay, created) = match overlays.entry(target.id) {
                std::collections::hash_map::Entry::Occupied(entry) => (entry.into_mut(), false),
                std::collections::hash_map::Entry::Vacant(entry) => (
                    entry.insert(
                        create_overlay(target, geometry, style)
                            .map_err(|error| format!("window {}: {error}", target.id))?,
                    ),
                    true,
                ),
            };
            if overlay.geometry != geometry {
                overlay.panel.setFrame_display(ns_rect(geometry), false);
                overlay.geometry = geometry;
                layout_overlay(overlay);
            }
            if overlay.style != style {
                apply_style(overlay, style);
                overlay.style = style;
                layout_overlay(overlay);
            }
            if created || force_reorder {
                let target_window_number = target_window_number(target.id)?;
                overlay
                    .panel
                    .orderWindow_relativeTo(NSWindowOrderingMode::Above, target_window_number);
            }
        }
        Ok(())
    })
}

fn create_overlay(
    target: &NativeWindow,
    geometry: Geometry,
    style: MaskStyle,
) -> Result<NativeOverlay, String> {
    let marker = MainThreadMarker::new().ok_or("native overlay must run on main thread")?;
    let panel = NSPanel::initWithContentRect_styleMask_backing_defer(
        marker.alloc(),
        ns_rect(geometry),
        NSWindowStyleMask::Borderless | NSWindowStyleMask::NonactivatingPanel,
        NSBackingStoreType::Buffered,
        false,
    );
    panel.setCollectionBehavior(
        NSWindowCollectionBehavior::CanJoinAllSpaces
            | NSWindowCollectionBehavior::Transient
            | NSWindowCollectionBehavior::FullScreenAuxiliary
            | NSWindowCollectionBehavior::IgnoresCycle
            | NSWindowCollectionBehavior::CanJoinAllApplications,
    );
    // Protected windows are layer-zero windows, so the mask must use the same
    // level and be ordered directly above its target. A floating-level panel or
    // orderFrontRegardless() escapes the target application's Z order and can
    // cover an unrelated foreground application when the target is behind it.
    panel.setLevel(NSNormalWindowLevel);
    panel.setFloatingPanel(false);
    panel.setBecomesKeyOnlyIfNeeded(true);
    panel.setCanHide(false);
    panel.setIgnoresMouseEvents(true);
    panel.setHidesOnDeactivate(false);
    panel.setExcludedFromWindowsMenu(true);
    panel.setMovable(false);
    panel.setHasShadow(true);
    panel.setOpaque(false);
    panel.setBackgroundColor(Some(&NSColor::clearColor()));
    unsafe { panel.setReleasedWhenClosed(false) };

    let content = panel
        .contentView()
        .ok_or("native overlay is missing its content view")?;
    content.setWantsLayer(true);
    let content_layer = content
        .layer()
        .ok_or("native overlay content view is missing its layer")?;
    content_layer.setCornerRadius(14.0);
    content_layer.setMasksToBounds(true);
    let effect_view = NSVisualEffectView::initWithFrame(
        marker.alloc(),
        NSRect::new(NSPoint::ZERO, NSSize::new(geometry.width, geometry.height)),
    );
    effect_view.setMaterial(NSVisualEffectMaterial::UnderWindowBackground);
    effect_view.setBlendingMode(NSVisualEffectBlendingMode::BehindWindow);
    effect_view.setState(NSVisualEffectState::Active);
    effect_view.setAutoresizingMask(
        NSAutoresizingMaskOptions::ViewWidthSizable | NSAutoresizingMaskOptions::ViewHeightSizable,
    );
    let badge = NSImageView::initWithFrame(marker.alloc(), NSRect::ZERO);
    badge.setImageScaling(NSImageScaling::ScaleProportionallyUpOrDown);
    content.addSubview(&effect_view);
    content.addSubview(&badge);
    let mut overlay = NativeOverlay {
        panel,
        content_view: content,
        effect_view,
        badge,
        app_name: target.app_name.clone(),
        rendered: None,
        geometry,
        style,
    };
    apply_style(&overlay, style);
    layout_overlay(&mut overlay);
    Ok(overlay)
}

impl WorkspaceObserver {
    fn new(marker: MainThreadMarker) -> Retained<Self> {
        let this = marker.alloc().set_ivars(());
        unsafe { msg_send![super(this), init] }
    }
}

fn badge_image(overlay: &NativeOverlay, compact: bool) -> Option<Retained<NSImage>> {
    use image::ImageEncoder;
    let pixels = arcrelay_rune_ui::privacy_badge(
        &overlay.app_name,
        overlay.style == MaskStyle::Solid,
        compact,
    )?;
    let mut rgba = pixels.premultiplied_bgra.clone();
    for [r, g, b, a] in rgba.as_chunks_mut::<4>().0 {
        std::mem::swap(r, b);
        if *a != 0 && *a != 255 {
            for channel in [r, g, b] {
                *channel = (u16::from(*channel) * 255 / u16::from(*a)).min(255) as u8;
            }
        }
    }
    let mut png = Vec::new();
    image::codecs::png::PngEncoder::new(&mut png)
        .write_image(
            &rgba,
            pixels.width,
            pixels.height,
            image::ExtendedColorType::Rgba8,
        )
        .ok()?;
    let data = unsafe { NSData::dataWithBytes_length(png.as_ptr().cast(), png.len()) };
    NSImage::initWithData(MainThreadMarker::new()?.alloc(), &data)
}

fn apply_style(overlay: &NativeOverlay, style: MaskStyle) {
    let background = match style {
        MaskStyle::Frosted => NSColor::colorWithWhite_alpha(0.96, 0.26),
        MaskStyle::Solid => NSColor::blackColor(),
    };
    if let Some(layer) = overlay.content_view.layer() {
        layer.setBackgroundColor(Some(&background.CGColor()));
    }
    overlay.effect_view.setHidden(style == MaskStyle::Solid);
}

fn layout_overlay(overlay: &mut NativeOverlay) {
    let Geometry { width, height, .. } = overlay.geometry;
    overlay
        .effect_view
        .setFrame(NSRect::new(NSPoint::ZERO, NSSize::new(width, height)));
    let compact = width < 300. || height < 240.;
    if overlay.rendered != Some((overlay.style, compact)) {
        // A failed badge must never prevent the OS from displaying the mask.
        let image = badge_image(overlay, compact);
        overlay.badge.setImage(image.as_deref());
        overlay.rendered = Some((overlay.style, compact));
    }
    let (w, h, offset) = if compact {
        let size = (width.min(height) * 0.42).clamp(28., 56.);
        (size, size, 0.)
    } else {
        (520., 176., 24.)
    };
    overlay.badge.setFrame(NSRect::new(
        NSPoint::new((width - w) * 0.5, (height - h) * 0.5 + offset),
        NSSize::new(w, h),
    ));
}

fn ns_rect(geometry: Geometry) -> NSRect {
    NSRect::new(
        NSPoint::new(geometry.x, geometry.y),
        NSSize::new(geometry.width, geometry.height),
    )
}

fn target_window_number(window_id: u64) -> Result<isize, String> {
    isize::try_from(window_id)
        .map_err(|_| format!("target window id {window_id} does not fit NSInteger"))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn target_window_number_preserves_core_graphics_window_id() {
        assert_eq!(target_window_number(u32::MAX as u64), Ok(u32::MAX as isize));
    }

    #[test]
    fn target_window_number_rejects_values_outside_ns_integer_range() {
        assert!(target_window_number((isize::MAX as u64) + 1).is_err());
    }
}
