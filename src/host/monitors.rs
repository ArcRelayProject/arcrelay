use super::{DesktopHost, Result, TARGET};
use tao::{
    dpi::{PhysicalPosition, PhysicalSize},
    monitor::MonitorHandle,
};

pub struct Area {
    pub position: PhysicalPosition<i32>,
    pub size: PhysicalSize<u32>,
}
pub struct Monitor {
    position: PhysicalPosition<i32>,
    size: PhysicalSize<u32>,
    scale: f64,
    name: Option<String>,
    work: Area,
}

impl Monitor {
    fn read(m: MonitorHandle) -> Self {
        let position = m.position();
        let size = m.size();
        let scale = m.scale_factor();
        let mut work = Area { position, size };
        #[cfg(target_os = "macos")]
        {
            use tao::platform::macos::MonitorHandleExtMacOS;
            if let Some(ptr) = m.ns_screen() {
                // Tao returns the matching NSScreen on this AppKit turn.
                let screen = unsafe { &*ptr.cast::<objc2_app_kit::NSScreen>() };
                let full = screen.frame();
                let visible = screen.visibleFrame();
                let dx = visible.origin.x - full.origin.x;
                let dy = full.origin.y + full.size.height - visible.origin.y - visible.size.height;
                work = Area {
                    position: PhysicalPosition::new(
                        position.x + (dx * scale).round() as i32,
                        position.y + (dy * scale).round() as i32,
                    ),
                    size: PhysicalSize::new(
                        (visible.size.width * scale).round() as u32,
                        (visible.size.height * scale).round() as u32,
                    ),
                };
            }
        }
        #[cfg(target_os = "windows")]
        {
            use tao::platform::windows::MonitorHandleExtWindows;
            use windows::Win32::Graphics::Gdi::{GetMonitorInfoW, HMONITOR, MONITORINFO};
            let mut info = MONITORINFO {
                cbSize: std::mem::size_of::<MONITORINFO>() as u32,
                ..Default::default()
            };
            if unsafe { GetMonitorInfoW(HMONITOR(m.hmonitor() as _), &mut info) }.as_bool() {
                let a = info.rcWork;
                work = Area {
                    position: PhysicalPosition::new(a.left, a.top),
                    size: PhysicalSize::new((a.right - a.left) as u32, (a.bottom - a.top) as u32),
                };
            }
        }
        #[cfg(target_os = "linux")]
        {
            use gdk::prelude::MonitorExt;
            use tao::platform::unix::MonitorHandleExtUnix;
            let a = m.gdk_monitor().workarea();
            if a.width() > 0 && a.height() > 0 {
                work = Area {
                    position: tao::dpi::LogicalPosition::new(a.x(), a.y()).to_physical(scale),
                    size: tao::dpi::LogicalSize::new(a.width(), a.height()).to_physical(scale),
                };
            }
        }
        Self {
            position,
            size,
            scale,
            name: m.name(),
            work,
        }
    }
    pub fn position(&self) -> &PhysicalPosition<i32> {
        &self.position
    }
    pub fn size(&self) -> &PhysicalSize<u32> {
        &self.size
    }
    pub fn scale_factor(&self) -> f64 {
        self.scale
    }
    pub fn name(&self) -> Option<&String> {
        self.name.as_ref()
    }
    pub fn work_area(&self) -> &Area {
        &self.work
    }
}
impl DesktopHost {
    fn with_target<T: Send + 'static>(
        &self,
        read: impl FnOnce(&super::Target) -> T + Send + 'static,
    ) -> Result<T> {
        self.on_main(move || {
            if TARGET.is_set() {
                Ok(TARGET.with(read))
            } else {
                Err(super::Error::Closed)
            }
        })?
    }
    pub fn primary_monitor(&self) -> Result<Option<Monitor>> {
        self.with_target(|t| t.primary_monitor().map(Monitor::read))
    }
    pub fn available_monitors(&self) -> Result<Vec<Monitor>> {
        self.with_target(|t| t.available_monitors().map(Monitor::read).collect())
    }
    pub fn monitor_from_point(&self, x: f64, y: f64) -> Result<Option<Monitor>> {
        self.with_target(move |t| t.monitor_from_point(x, y).map(Monitor::read))
    }
    pub fn cursor_position(&self) -> Result<PhysicalPosition<f64>> {
        Ok(self.with_target(|t| t.cursor_position().map_err(std::io::Error::other))??)
    }
}
