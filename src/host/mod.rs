//! Process-owned services and main-thread dispatch for the windowless host.
//! Rune owns the windows. No second renderer or embedded browser runs here.
use std::{
    io,
    path::PathBuf,
    sync::{mpsc, Arc, OnceLock},
    time::Duration,
};
use tao::event_loop::{EventLoopProxy, EventLoopWindowTarget};
mod clipboard_migration;
pub(crate) mod instance;
mod monitors;
pub(crate) mod ownership;
pub(crate) mod shortcuts;
pub(crate) mod smoke;
pub const VERSION: &str = match option_env!("ARCRELAY_BUILD_VERSION") {
    Some(version) => version,
    None => env!("CARGO_PKG_VERSION"),
};
pub const IDENTIFIER: &str = "com.arcrelay.desktop";
pub type Result<T> = std::result::Result<T, Error>;

#[derive(Debug, thiserror::Error)]
pub enum Error {
    #[error(transparent)]
    Io(#[from] io::Error),
    #[error(transparent)]
    Message(#[from] serde_json::Error),
    #[error(transparent)]
    Tray(#[from] tray_icon::Error),
    #[error(transparent)]
    Menu(#[from] tray_icon::menu::Error),
    #[error(transparent)]
    Image(#[from] image::ImageError),
    #[error(transparent)]
    Icon(#[from] tray_icon::BadIcon),
    #[error("desktop event loop unavailable")]
    Closed,
}
pub fn cache_dir() -> io::Result<PathBuf> {
    dirs::cache_dir()
        .map(|p| p.join(crate::product::bundle_id()))
        .ok_or_else(|| io::Error::other("missing cache directory"))
}
pub fn config_dir() -> io::Result<PathBuf> {
    dirs::config_dir()
        .map(|p| p.join(crate::product::bundle_id()))
        .ok_or_else(|| io::Error::other("missing configuration directory"))
}

pub use crate::ipc::State;

// All service types are known at compile time. Register once during startup;
// a borrow remains valid until the last host owner exits.
pub trait Service: Send + Sync + Sized + 'static {
    fn slot(services: &Services) -> &OnceLock<Self>;
}
macro_rules! services {
    ($($field:ident : $ty:ty),* $(,)?) => {
        #[derive(Default)]
        pub struct Services { $($field:OnceLock<$ty>,)* }
        $(impl Service for $ty { fn slot(s:&Services)->&OnceLock<Self>{&s.$field} })*
    }
}
services! {
    desktop: crate::backend::DesktopState,
    share: Arc<crate::system_share::SystemShareService>,
    input: Arc<crate::arc_input::ArcInputRuntime>,
    gaze: Arc<crate::gaze::GazeService>,
    activations: crate::startup::PendingActivations,
    updates: crate::app_update::AppUpdateState,
    drag: Arc<crate::clipboard_drag::ClipboardDragService>,
    gestures: Arc<crate::gesture_debug::GestureDebugState>,
    editors: crate::commands::ClipboardEditorSessions,
    bridge: crate::native_ui::Bridge,
    tray: crate::windowing::TrayRuntime,
    transfer: crate::windowing::tray_transfer::Runtime,
}

pub enum Event {
    Task(Box<dyn FnOnce() + Send>),
    Exit(i32),
    Restart,
}
pub type Target = EventLoopWindowTarget<Event>;
scoped_tls::scoped_thread_local!(pub static TARGET: Target);

#[derive(Clone)]
pub struct DesktopHost {
    services: Arc<Services>,
    proxy: EventLoopProxy<Event>,
    main: std::thread::ThreadId,
}
impl DesktopHost {
    pub fn new(proxy: EventLoopProxy<Event>) -> Self {
        Self {
            services: Arc::default(),
            proxy,
            main: std::thread::current().id(),
        }
    }
    pub fn manage<T: Service>(&self, value: T) {
        assert!(
            T::slot(&self.services).set(value).is_ok(),
            "duplicate service {}",
            std::any::type_name::<T>()
        );
    }
    pub fn state<T: Service>(&self) -> State<'_, T> {
        self.try_state()
            .unwrap_or_else(|| panic!("service not initialized: {}", std::any::type_name::<T>()))
    }
    pub fn try_state<T: Service>(&self) -> Option<State<'_, T>> {
        T::slot(&self.services).get().map(|data| State { data })
    }
    pub fn emit(&self, name: &str, data: impl serde::Serialize) -> Result<()> {
        if let Some(bridge) = self.try_state::<crate::native_ui::Bridge>() {
            bridge.broadcast(name, data)?;
        }
        Ok(())
    }
    pub fn exit(&self, code: i32) {
        let _ = self.proxy.send_event(Event::Exit(code));
    }
    pub fn restart(&self) {
        let _ = self.proxy.send_event(Event::Restart);
    }
    pub fn run_on_main_thread(&self, f: impl FnOnce() + Send + 'static) -> Result<()> {
        if self.main == std::thread::current().id() && TARGET.is_set() {
            f();
            Ok(())
        } else {
            self.proxy
                .send_event(Event::Task(Box::new(f)))
                .map_err(|_| Error::Closed)
        }
    }
    pub fn on_main<T: Send + 'static>(&self, f: impl FnOnce() -> T + Send + 'static) -> Result<T> {
        if self.main == std::thread::current().id() {
            return Ok(f());
        }
        let (tx, rx) = mpsc::sync_channel(1);
        self.run_on_main_thread(move || {
            let _ = tx.send(f());
        })?;
        rx.recv_timeout(Duration::from_secs(5))
            .map_err(|_| Error::Closed)
    }
    #[cfg(target_os = "macos")]
    pub fn set_dock_visibility(&self, visible: bool) -> Result<()> {
        use tao::platform::macos::EventLoopWindowTargetExtMacOS;
        self.run_on_main_thread(move || TARGET.with(|t| t.set_dock_visibility(visible)))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn service_slots_require_no_runtime_and_do_not_replace_live_state() {
        assert!(tokio::runtime::Handle::try_current().is_err());
        let services = Services::default();
        let cell = crate::startup::PendingActivations::slot(&services);
        assert!(cell.set(Default::default()).is_ok());
        assert!(cell.set(Default::default()).is_err());
        assert!(config_dir().unwrap().ends_with(IDENTIFIER));
        assert!(cache_dir().unwrap().ends_with(IDENTIFIER));
    }
}
