//! Startup check on a graphical runner. No user profile, network or hotkeys.
use super::{DesktopHost, Event, TARGET};
use tao::{
    event::{Event as NativeEvent, StartCause},
    event_loop::{ControlFlow, EventLoop},
    platform::run_return::EventLoopExtRunReturn,
};

pub fn run(mut events: EventLoop<Event>, host: DesktopHost) {
    let main = std::thread::current().id();
    let mut worker = None;
    let code = events.run_return(|event, target, flow| {
        TARGET.set(target, || match event {
            NativeEvent::NewEvents(StartCause::Init) => {
                *flow = ControlFlow::Wait;
                if !crate::product::is_suite() {
                    let id = crate::product::bundle_id();
                    assert_ne!(id, super::IDENTIFIER);
                    assert!(super::config_dir()
                        .expect("configuration path")
                        .ends_with(id));
                    assert!(super::cache_dir().expect("cache path").ends_with(id));
                    crate::windowing::smoke_standalone_tray().expect("native product tray");
                    println!("{} ({id}) tray and paths passed", crate::product::name());
                }
                let app = host.clone();
                worker = Some(std::thread::spawn(move || {
                    let result =
                        app.on_main(move || std::thread::current().id() == main && TARGET.is_set());
                    let monitors = app.available_monitors();
                    let ok = matches!(result, Ok(true)) && monitors.is_ok_and(|v| !v.is_empty());
                    app.exit(i32::from(!ok));
                }));
            }
            NativeEvent::UserEvent(Event::Task(task)) => task(),
            NativeEvent::UserEvent(Event::Exit(status)) => {
                *flow = ControlFlow::ExitWithCode(status)
            }
            _ => {}
        })
    });
    worker.expect("event loop started").join().unwrap();
    assert_eq!(code, 0);
    println!("Native host dispatch, monitor query and shutdown passed");
}
