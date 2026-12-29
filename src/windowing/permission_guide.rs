use super::*;

pub fn ensure_permission_guide_window(app: &DesktopHost) -> crate::host::Result<()> {
    let frame = app.primary_monitor()?.map(|monitor| {
        let scale = monitor.scale_factor();
        let size = monitor.size().to_logical::<f64>(scale);
        let origin = monitor.position().to_logical::<f64>(scale);
        [
            origin.x + size.width - 454.,
            origin.y + ((size.height - 800.) / 2.).max(24.),
            430.,
            800.,
        ]
    });
    crate::native_ui::show(
        app,
        PERMISSION_GUIDE_WINDOW_LABEL,
        serde_json::json!({"frame":frame}),
    )
}

pub fn close_permission_guide_window(app: &DesktopHost) -> crate::host::Result<()> {
    crate::native_ui::hide(app, PERMISSION_GUIDE_WINDOW_LABEL)
}

pub fn permission_guide_window_ready(app: &DesktopHost) -> crate::host::Result<()> {
    if let Some(w) = crate::native_ui::window(app, PERMISSION_GUIDE_WINDOW_LABEL) {
        w.emit("native-order-front", ())?;
    }
    Ok(())
}

pub fn start_permission_guide_window_drag(app: &DesktopHost) -> crate::host::Result<()> {
    if let Some(w) = crate::native_ui::window(app, PERMISSION_GUIDE_WINDOW_LABEL) {
        w.emit("native-drag-window", ())?;
    }
    Ok(())
}

#[cfg(target_os = "macos")]
#[derive(Clone, Copy)]
struct NativeWindowBounds {
    x: f64,
    y: f64,
    width: f64,
}

#[cfg(target_os = "macos")]
fn system_settings_window_bounds() -> Option<NativeWindowBounds> {
    use core_foundation::array::CFArray;
    use core_foundation::base::{CFType, TCFType};
    use core_foundation::dictionary::{CFDictionaryGetValue, CFDictionaryRef};
    use core_foundation::number::CFNumber;
    use core_foundation::string::{CFString, CFStringRef};
    use core_graphics::display::{
        kCGWindowListExcludeDesktopElements, kCGWindowListOptionOnScreenOnly,
    };
    use core_graphics::geometry::CGRect;
    use objc2_app_kit::NSRunningApplication;
    use std::ffi::c_void;

    extern "C" {
        fn CGWindowListCopyWindowInfo(option: u32, relative_to_window: u32) -> *const c_void;
        fn CGRectMakeWithDictionaryRepresentation(
            dictionary: CFDictionaryRef,
            rect: *mut CGRect,
        ) -> bool;
    }

    unsafe fn value(dict: CFDictionaryRef, key: &str) -> Option<CFType> {
        let key = CFString::new(key);
        let raw = CFDictionaryGetValue(dict, key.as_CFTypeRef());
        (!raw.is_null()).then(|| CFType::wrap_under_get_rule(raw as CFStringRef as *const c_void))
    }

    unsafe fn integer(dict: CFDictionaryRef, key: &str) -> Option<i64> {
        value(dict, key).and_then(|value| {
            CFNumber::wrap_under_get_rule(value.as_CFTypeRef() as *const _).to_i64()
        })
    }

    let options = kCGWindowListOptionOnScreenOnly | kCGWindowListExcludeDesktopElements;
    let raw = unsafe { CGWindowListCopyWindowInfo(options, 0) };
    if raw.is_null() {
        return None;
    }
    let windows: CFArray = unsafe { CFArray::wrap_under_create_rule(raw as *const _) };
    for pointer in windows.get_all_values() {
        let dict = pointer as CFDictionaryRef;
        if unsafe { integer(dict, "kCGWindowLayer") } != Some(0) {
            continue;
        }
        let Some(pid) = (unsafe { integer(dict, "kCGWindowOwnerPID") }) else {
            continue;
        };
        let Some(application) =
            NSRunningApplication::runningApplicationWithProcessIdentifier(i32::try_from(pid).ok()?)
        else {
            continue;
        };
        if application
            .bundleIdentifier()
            .as_deref()
            .map(|value| value.to_string())
            != Some("com.apple.systempreferences".to_string())
        {
            continue;
        }
        let bounds_value = unsafe { value(dict, "kCGWindowBounds") }?;
        let mut rect = CGRect::new(
            &core_graphics::geometry::CGPoint::new(0.0, 0.0),
            &core_graphics::geometry::CGSize::new(0.0, 0.0),
        );
        if unsafe {
            CGRectMakeWithDictionaryRepresentation(
                bounds_value.as_CFTypeRef() as CFDictionaryRef,
                &mut rect,
            )
        } && rect.size.width > 300.0
            && rect.size.height > 300.0
        {
            return Some(NativeWindowBounds {
                x: rect.origin.x,
                y: rect.origin.y,
                width: rect.size.width,
            });
        }
    }
    None
}

#[cfg(target_os = "macos")]
fn position_permission_guide_next_to_bounds(
    window: &crate::native_ui::NativeWindow,
    settings: NativeWindowBounds,
) {
    let Ok(Some(monitor)) = window.app_handle().primary_monitor() else {
        return;
    };
    let scale = monitor.scale_factor();
    let monitor_size = monitor.size().to_logical::<f64>(scale);
    let monitor_position = monitor.position().to_logical::<f64>(scale);
    let guide_width = 430.0;
    let guide_height = 800.0;
    let gap = 18.0;
    let inset = 14.0;
    let left = settings.x - guide_width - gap;
    let right = settings.x + settings.width + gap;
    let min_x = monitor_position.x + inset;
    let max_x = monitor_position.x + monitor_size.width - guide_width - inset;
    let left_overflow = (min_x - left).max(0.0);
    let right_overflow = (right - max_x).max(0.0);
    let x = if left_overflow <= right_overflow {
        left
    } else {
        right
    }
    .clamp(min_x, max_x.max(min_x));
    let max_y = monitor_position.y + monitor_size.height - guide_height - inset;
    let y = settings
        .y
        .max(monitor_position.y + inset)
        .min(max_y.max(monitor_position.y + inset));
    let _ = window.emit("native-frame", [x, y, guide_width, guide_height]);
}

pub fn schedule_permission_guide_next_to_system_settings(app: DesktopHost) {
    #[cfg(target_os = "macos")]
    crate::application_runtime::spawn(async move {
        for _ in 0..24 {
            tokio::time::sleep(std::time::Duration::from_millis(250)).await;
            let bounds = crate::application_runtime::spawn_blocking(system_settings_window_bounds)
                .await
                .ok()
                .flatten();
            let Some(bounds) = bounds else {
                continue;
            };
            if let Some(window) = crate::native_ui::window(&app, PERMISSION_GUIDE_WINDOW_LABEL) {
                let _ = dispatch_appkit(&app, "position permission guide window", move |_| {
                    position_permission_guide_next_to_bounds(&window, bounds);
                    Ok(())
                });
            }
            break;
        }
    });

    #[cfg(not(target_os = "macos"))]
    let _ = app;
}
