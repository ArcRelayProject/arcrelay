use super::DesktopHost;
pub use global_hotkey::{
    hotkey::{HotKey as Shortcut, Modifiers},
    HotKeyState as ShortcutState,
};
use global_hotkey::{GlobalHotKeyEvent, GlobalHotKeyManager};
use std::{cell::RefCell, collections::HashMap, sync::Arc};

type Handler = Arc<dyn Fn(&DesktopHost, &Shortcut, GlobalHotKeyEvent) + Send + Sync>;
struct Registry {
    manager: GlobalHotKeyManager,
    handlers: HashMap<u32, (Shortcut, Handler)>,
}
thread_local! {static KEYS: RefCell<Option<Registry>>=const{RefCell::new(None)};}

pub fn init(app: &DesktopHost) -> Result<(), global_hotkey::Error> {
    let manager = GlobalHotKeyManager::new()?;
    KEYS.with(|slot| {
        slot.replace(Some(Registry {
            manager,
            handlers: HashMap::new(),
        }))
    });
    let app = app.clone();
    GlobalHotKeyEvent::set_event_handler(Some(move |event: GlobalHotKeyEvent| {
        let host = app.clone();
        let _ = app.run_on_main_thread(move || {
            let handler =
                KEYS.with(|keys| keys.borrow().as_ref()?.handlers.get(&event.id).cloned());
            if let Some((key, call)) = handler {
                call(&host, &key, event);
            }
        });
    }));
    Ok(())
}

pub fn shutdown() {
    if let Some(registry) = KEYS.with(|slot| slot.take()) {
        for (key, _) in registry.handlers.into_values() {
            let _ = registry.manager.unregister(key);
        }
    }
}

pub trait Key {
    fn parse_key(self) -> Result<Shortcut, String>;
}
impl Key for Shortcut {
    fn parse_key(self) -> Result<Shortcut, String> {
        Ok(self)
    }
}
impl Key for &str {
    fn parse_key(self) -> Result<Shortcut, String> {
        self.parse::<Shortcut>().map_err(|e| e.to_string())
    }
}

impl DesktopHost {
    pub fn global_shortcut(&self) -> &Self {
        self
    }
    fn with_keys<T: Send + 'static>(
        &self,
        f: impl FnOnce(&mut Registry) -> Result<T, String> + Send + 'static,
    ) -> Result<T, String> {
        self.on_main(move || {
            KEYS.with(|slot| {
                f(slot
                    .borrow_mut()
                    .as_mut()
                    .ok_or("shortcut service unavailable")?)
            })
        })
        .map_err(|e| e.to_string())?
    }
    pub fn is_registered(&self, key: impl Key) -> bool {
        let Ok(key) = key.parse_key() else {
            return false;
        };
        self.with_keys(move |r| Ok(r.handlers.contains_key(&key.id())))
            .unwrap_or(false)
    }
    pub fn on_shortcut(
        &self,
        key: impl Key,
        handler: impl Fn(&DesktopHost, &Shortcut, GlobalHotKeyEvent) + Send + Sync + 'static,
    ) -> Result<(), String> {
        let key = key.parse_key()?;
        self.with_keys(move |r| {
            if r.handlers.contains_key(&key.id()) {
                return Err("shortcut already registered".into());
            }
            r.manager.register(key).map_err(|e| e.to_string())?;
            r.handlers.insert(key.id(), (key, Arc::new(handler)));
            Ok(())
        })
    }
    pub fn unregister(&self, key: impl Key) -> Result<(), String> {
        let key = key.parse_key()?;
        self.with_keys(move |r| {
            if r.handlers.contains_key(&key.id()) {
                r.manager.unregister(key).map_err(|e| e.to_string())?;
                r.handlers.remove(&key.id());
            }
            Ok(())
        })
    }
}
