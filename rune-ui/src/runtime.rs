//! Rune owns the UI thread. The host owns global shortcuts, system services and
//! durable data. All windows share one event loop and one private pair of pipes.
use super::{
    Host, Paint, Preview, auxiliary, clipboard, main_window, preview,
    protocol::{self, Message, Request},
};
use rune::{
    App, AppHandle, AppSpec, CloseResponse, Cx, El, KeyEvent, Tx, WindowOptions, WindowSpec,
};
use serde_json::Value;
use std::{
    collections::HashMap,
    io,
    sync::mpsc::{self, Sender},
    thread,
    time::{Duration, Instant},
};

trait Surface: Default + 'static {
    const POLL: Option<fn(&mut Self, f64, &mut Tx) -> bool> = None;
    fn bind(&mut self, host: Host);
    fn host(&self) -> &Host;
    fn view(&self, cx: &mut Cx<Self>) -> El;
    fn key(&mut self, ev: &KeyEvent, tx: &mut Tx) -> bool;
    fn shown(&mut self, payload: Value);
    fn hidden(&mut self);
    fn event(&mut self, name: &str, payload: Value);
    fn event_tx(&mut self, name: &str, payload: Value, _tx: &mut Tx) {
        self.event(name, payload);
    }
    fn reply(&mut self, tag: String, result: Result<Value, String>);
}

macro_rules! surface {
    ($module:ident, $bind:expr $(, $custom:item)*) => {
        impl Surface for $module::State {
            $($custom)*
            fn bind(&mut self, host: Host) { ($bind)(self, host) }
            fn host(&self) -> &Host { &self.host }
            fn view(&self, cx: &mut Cx<Self>) -> El { $module::view(self, cx) }
            fn key(&mut self, ev: &KeyEvent, tx: &mut Tx) -> bool { self.key(ev, tx) }
            fn shown(&mut self, payload: Value) { self.shown(payload); }
            fn hidden(&mut self) { self.hidden(); }
            fn event(&mut self, name: &str, payload: Value) { self.event(name, payload); }
            fn reply(&mut self, tag: String, result: Result<Value, String>) { self.reply(tag, result); }
        }
    }
}
surface!(main_window, |s: &mut main_window::State, host| s.host =
    host);
surface!(
    clipboard,
    |s: &mut clipboard::State, host| s.host = host,
    fn event_tx(&mut self, name: &str, payload: Value, tx: &mut Tx) {
        clipboard::State::event_tx(self, name, payload, tx);
    },
    const POLL: Option<fn(&mut Self, f64, &mut Tx) -> bool> = Some(clipboard::State::poll);
);
surface!(auxiliary, |s: &mut auxiliary::State, host: Host| {
    s.label = host.label.clone();
    s.host = host;
});

fn app<S: Surface>(title: &str, size: (f32, f32)) -> App<S> {
    App::new(AppSpec {
        on_key: Some(S::key),
        poll: S::POLL,
        ..AppSpec::new(title.to_owned(), size, S::default, |s, cx| {
            let scale = cx.env().scale;
            let dark = cx.system_dark();
            let view = s.view(cx);
            if s.host().label.starts_with("clipboard-editor-") {
                view.on_layout_tx(move |s: &mut S, [_, _, width, height], _| {
                    s.event("native-theme", Value::Bool(dark));
                    s.event(
                        "native-resize",
                        serde_json::json!({"width":width,"height":height,"scaleFactor":scale}),
                    );
                })
            } else {
                view
            }
        })
    })
    .on_close_request(|s, _| {
        s.event("close-requested", Value::Null);
        CloseResponse::Defer
    })
    .on_focus(|s, focused, _| {
        s.host().send(Request::Focus {
            window: s.host().label.clone(),
            focused,
        });
    })
}

fn window<S: Surface>(app: App<S>, host: Host, options: WindowOptions) -> WindowSpec<S> {
    let label = host.label.clone();
    let native = host.native.clone();
    #[cfg(target_os = "windows")]
    let client = host.clone();
    // The desktop smoke test waits for real Rune frames, not just IPC delivery.
    let app = if std::env::var_os("ARCRELAY_RUNE_SMOKE").is_some() {
        let mut previous = 0;
        app.on_frame_drawn(move |rt| {
            let host = rt.state.host();
            let frame = host.presentation.get();
            if frame != previous {
                host.call("frame", "native_test_frame", Value::from(frame));
                previous = frame;
            }
        })
    } else {
        app
    };
    let app = app
        .on_window(move |window| {
            *native.borrow_mut() = Some(window.clone());
            #[cfg(target_os = "windows")]
            if client.label == "clipboard" {
                let _ = window.with_raw_handle(|wh| {
                    if let rune::raw_window_handle::RawWindowHandle::Win32(w) = wh.as_raw() {
                        client.call(
                            "native-hwnd",
                            "native_clipboard_hwnd",
                            serde_json::json!({"hwnd":w.hwnd.get()}),
                        );
                    }
                });
            }
        })
        .init(move || {
            let mut state = S::default();
            state.bind(host);
            state
        });
    WindowSpec::from_app(label, app).options(options)
}

fn auxiliary_window(label: &str) -> (App<auxiliary::State>, WindowOptions) {
    let simple = WindowOptions::default();
    match label {
        "permission-guide" => (
            app("ArcRelay 权限引导", (430., 800.)),
            simple.resizable(false).always_on_top(true).borderless(true),
        ),
        "continuous-paste-hud" => (
            app("ArcRelay Continuous Paste", (320., 92.)),
            WindowOptions::launcher_panel()
                .visible(true)
                .resizable(false)
                .always_on_top(true)
                .windows(|w| w.tool_window(true).skip_taskbar(true).no_activate(true))
                .linux(|l| l.skip_taskbar(true)),
        ),
        "tray-transfer" => (
            app("ArcRelay", (440., 220.)),
            WindowOptions::launcher_panel()
                .visible(true)
                .always_on_top(true),
        ),
        _ if label.starts_with("clipboard-editor-") => (
            app("ArcRelay · Clipboard editor", (1100., 760.)),
            simple.min_size((720., 560.)),
        ),
        _ => (
            app("ArcRelay 眼动标定", (800., 600.)),
            simple.always_on_top(true).borderless(true).resizable(false),
        ),
    }
}

pub(super) type Queue = std::rc::Rc<dyn Fn(Paint)>;
#[derive(Default)]
struct Pending {
    tasks: std::collections::VecDeque<Paint>,
    generation: u64,
}

impl Pending {
    fn push(&mut self, task: Paint) -> Option<String> {
        // Selection drags can produce hundreds of pointer updates per second.
        // Keep the latest location only. A clear is never lost to a full queue.
        match &task {
            Paint::Clear => {
                self.tasks.clear();
                self.generation = self.generation.wrapping_add(1);
            }
            Paint::Select(..) | Paint::Word(..) | Paint::All(..) => {
                self.tasks
                    .retain(|p| !matches!(p, Paint::Select(..) | Paint::Word(..) | Paint::All(..)));
            }
            Paint::Render(tag, _) | Paint::Thumbnail(tag, _) => {
                self.tasks.retain(
                    |p| !matches!(p,Paint::Render(old,_) | Paint::Thumbnail(old,_) if old==tag),
                );
            }
        }
        self.tasks.push_back(task);
        if self.tasks.len() > 24
            && let Some(index) = self
                .tasks
                .iter()
                .position(|p| matches!(p, Paint::Render(..) | Paint::Thumbnail(..)))
            && let Some(Paint::Render(tag, _) | Paint::Thumbnail(tag, _)) = self.tasks.remove(index)
        {
            return Some(tag);
        }
        None
    }
}

fn painter<S: Surface>(
    handle: AppHandle<S>,
    rendered: fn(&mut S, String, Result<Preview, String>),
) -> Queue {
    let (send, receive) = mpsc::sync_channel(1);
    let pending = std::sync::Arc::new(std::sync::Mutex::new(Pending::default()));
    let queue = pending.clone();
    let skipped = handle.clone();
    thread::Builder::new()
        .name("arcrelay-previews".into())
        .stack_size(8 * 1024 * 1024)
        .spawn(move || {
            let mut detail: Option<(String, preview::Document)> = None;
            for () in receive {
                loop {
                    let (task, generation) = {
                        let mut work = queue.lock().unwrap_or_else(|e| e.into_inner());
                        let Some(task) = work.tasks.pop_front() else {
                            break;
                        };
                        (task, work.generation)
                    };
                    let tag = match &task {
                        Paint::Render(tag, _)
                        | Paint::Thumbnail(tag, _)
                        | Paint::All(tag)
                        | Paint::Word(tag, _)
                        | Paint::Select(tag, ..) => tag.clone(),
                        Paint::Clear => {
                            detail = None;
                            continue;
                        }
                    };
                    // Clipboard fragments come from other applications. Isolate a failed
                    // render so subsequent items and the native UI remain usable.
                    let result: Result<Preview, String> =
                        std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| match task {
                            Paint::Thumbnail(_, value) => clipboard::decode_image(&value)
                                .ok_or_else(|| "Thumbnail unavailable".to_owned()),
                            Paint::Render(key, input) => {
                                let retain = input.max_height > 150;
                                let mut doc = preview::Document::new(input)?;
                                let frame = doc.paint();
                                if retain {
                                    detail = Some((key, doc));
                                }
                                Ok(frame)
                            }
                            Paint::All(key) => {
                                let (_, doc) = detail
                                    .as_mut()
                                    .filter(|(id, _)| *id == key)
                                    .ok_or("HTML preview expired")?;
                                doc.select_all();
                                Ok(doc.paint())
                            }
                            Paint::Word(key, at) => {
                                let (_, doc) = detail
                                    .as_mut()
                                    .filter(|(id, _)| *id == key)
                                    .ok_or("HTML preview expired")?;
                                doc.select_word(at);
                                Ok(doc.paint())
                            }
                            Paint::Select(key, start, end) => {
                                let (_, doc) = detail
                                    .as_mut()
                                    .filter(|(id, _)| *id == key)
                                    .ok_or("HTML preview expired")?;
                                doc.select(start, end);
                                Ok(doc.paint())
                            }
                            Paint::Clear => unreachable!(),
                        }))
                        .unwrap_or_else(|_| {
                            detail = None;
                            Err("HTML preview unavailable".into())
                        });
                    let check = queue.clone();
                    handle.update(move |s, _| {
                        if check.lock().unwrap_or_else(|e| e.into_inner()).generation == generation
                        {
                            rendered(s, tag, result);
                        }
                    });
                }
            }
        })
        .expect("HTML worker");
    std::rc::Rc::new(move |task| {
        let omitted = pending.lock().unwrap_or_else(|e| e.into_inner()).push(task);
        if let Some(tag) = omitted {
            skipped.update(move |s, _| rendered(s, tag, Err("preview superseded".into())));
        }
        let _ = send.try_send(());
    })
}

type Deliver = Box<dyn Fn(Message) + Send>;

fn route<S: Surface>(handle: AppHandle<S>) -> Deliver {
    Box::new(move |msg| match msg {
        Message::Show { payload, .. } => {
            let focus = payload["focus"].as_bool().unwrap_or(true);
            handle.update(move |s, tx| {
                s.host()
                    .presentation
                    .set(s.host().presentation.get().wrapping_add(1));
                if let Ok(frame) = serde_json::from_value(payload["frame"].clone()) {
                    tx.instant();
                    tx.set_window_frame(frame);
                }
                if payload["resume"] != true || s.host().label.starts_with("clipboard-editor-") {
                    s.shown(payload);
                }
            });
            if focus {
                handle.open();
            } else {
                handle.show();
            }
        }
        Message::Hide { .. } => {
            handle.hide();
            handle.update(|s, _| {
                if s.host().label == "clipboard"
                    && let Some((width, height)) = s
                        .host()
                        .native
                        .borrow()
                        .as_ref()
                        .and_then(|w| w.outer_size())
                {
                    s.host().call(
                        "native-size",
                        "native_clipboard_size",
                        serde_json::json!({"width":width,"height":height}),
                    );
                }
                s.hidden();
                if let Some(tx) = &s.host().previews {
                    tx(Paint::Clear);
                }
            });
        }
        Message::Destroy { .. } => handle.close(),
        Message::Reply { tag, result, .. } => handle.update(move |s, _| s.reply(tag, result)),
        Message::Event { name, payload, .. } => match name.as_str() {
            "remote-drag-ready" => handle.update(move |s, tx| {
                if let (Some(peer), Some(share), Some(path)) = (
                    payload["peerId"].as_str(),
                    payload["shareId"].as_str(),
                    payload["relativePath"].as_str(),
                ) {
                    let name = path
                        .trim_end_matches('/')
                        .rsplit('/')
                        .next()
                        .unwrap_or("download");
                    tx.handoff_drag_out(s.host().remote_drag(name, peer, share, path));
                }
            }),
            "native-order-out" => handle.hide(),
            "native-order-front" => handle.show(),
            "native-frame" => handle.update(move |_, tx| {
                if let Ok(frame) = serde_json::from_value(payload) {
                    tx.instant();
                    tx.set_window_frame(frame);
                }
            }),
            "native-drag-window" => handle.update(|_, tx| tx.drag_window()),
            _ => handle.update(move |s, tx| {
                if name == "clipboard-window-pin-changed"
                    && let Some(window) = s.host().native.borrow().as_ref()
                {
                    window.set_always_on_top(
                        payload.as_bool().unwrap_or(false) || cfg!(target_os = "windows"),
                    );
                }
                s.event_tx(&name, payload, tx)
            }),
        },
        Message::Quit => handle.quit(),
    })
}

struct Endpoint {
    deliver: Deliver,
    visible: bool,
}

fn dispatch(
    main: AppHandle<main_window::State>,
    picker: AppHandle<clipboard::State>,
    requests: Sender<Request>,
    inbox: mpsc::Receiver<Message>,
) {
    let mut windows: HashMap<String, Endpoint> = HashMap::from([
        (
            "main".into(),
            Endpoint {
                deliver: route(main.clone()),
                visible: false,
            },
        ),
        (
            "clipboard".into(),
            Endpoint {
                deliver: route(picker),
                visible: false,
            },
        ),
    ]);
    let interval = Duration::from_millis(500);
    let mut tick = Instant::now() + interval;
    loop {
        let input = if windows
            .iter()
            .any(|(label, w)| label != "main" && w.visible)
        {
            if Instant::now() >= tick {
                for (label, w) in &windows {
                    if label != "main" && w.visible {
                        (w.deliver)(Message::Event {
                            window: None,
                            name: "tick".into(),
                            payload: Value::Null,
                        });
                    }
                }
                tick = Instant::now() + interval;
            }
            match inbox.recv_timeout(tick.saturating_duration_since(Instant::now())) {
                Ok(msg) => msg,
                Err(mpsc::RecvTimeoutError::Timeout) => continue,
                Err(_) => Message::Quit,
            }
        } else {
            inbox.recv().unwrap_or(Message::Quit)
        };
        let target = match &input {
            Message::Quit => {
                main.quit();
                return;
            }
            Message::Reply { window, tag, .. }
                if window == "main" && tag.starts_with("promise:") =>
            {
                if let Message::Reply { tag, result, .. } = input {
                    crate::promises::complete(&tag, result);
                }
                continue;
            }
            Message::Event {
                window: None,
                name,
                payload,
            } => {
                for w in windows.values().filter(|w| w.visible) {
                    (w.deliver)(Message::Event {
                        window: None,
                        name: name.clone(),
                        payload: payload.clone(),
                    });
                }
                continue;
            }
            Message::Event {
                window: Some(label),
                ..
            }
            | Message::Reply { window: label, .. }
            | Message::Show { window: label, .. }
            | Message::Hide { window: label }
            | Message::Destroy { window: label } => label.clone(),
        };
        if matches!(input, Message::Show { .. }) && !windows.contains_key(&target) {
            let (send, receive) = mpsc::sync_channel(1);
            let label = target.clone();
            let sender = requests.clone();
            let geometry = if let Message::Show { payload, .. } = &input {
                Some((
                    serde_json::from_value(payload["physicalOrigin"].clone()).ok(),
                    serde_json::from_value(payload["physicalSize"].clone()).ok(),
                ))
            } else {
                None
            };
            main.update(move |_, _| {
                let mut host = Host {
                    label,
                    requests: Some(sender),
                    ..Default::default()
                };
                let (app, mut options) = auxiliary_window(&host.label);
                if let Some((position, size)) = geometry {
                    options.position = position;
                    options.physical_size = size;
                }
                let handle = app.handle();
                if host.label.starts_with("clipboard-editor-") {
                    host.previews = Some(painter(handle.clone(), auxiliary::State::rendered));
                }
                rune::open_window(window(app, host, options));
                let _ = send.send(handle);
            });
            let Ok(handle) = receive.recv_timeout(Duration::from_secs(5)) else {
                continue;
            };
            windows.insert(
                target.clone(),
                Endpoint {
                    deliver: route(handle),
                    visible: false,
                },
            );
        }
        let Some(w) = windows.get_mut(&target) else {
            continue;
        };
        let destroy = matches!(input, Message::Destroy { .. });
        match &input {
            Message::Show { .. } => w.visible = true,
            Message::Hide { .. } | Message::Destroy { .. } => w.visible = false,
            _ => {}
        }
        (w.deliver)(input);
        if destroy {
            windows.remove(&target);
        }
    }
}

/// Runs only in the private UI child. No second application runtime or device
/// service is created, and the command channel disconnects when the host exits.
pub fn run() {
    let (requests, outgoing) = mpsc::channel::<Request>();
    let (incoming, inbox) = mpsc::channel();
    let recovery = incoming.clone();
    thread::spawn(move || {
        let mut input = io::stdin().lock();
        while let Ok(msg) = protocol::read(&mut input) {
            if incoming.send(msg).is_err() {
                break;
            }
        }
        let _ = incoming.send(Message::Quit);
    });
    thread::spawn(move || {
        let mut output = io::stdout();
        for message in outgoing {
            if let Err(error) = protocol::write(&mut output, &message) {
                if error.kind() == io::ErrorKind::InvalidData
                    && let Request::Call { window, tag, .. } = message
                {
                    let _ = recovery.send(Message::Reply {
                        window,
                        tag,
                        result: Err("Native request exceeds the window message limit".into()),
                    });
                    continue;
                }
                let _ = recovery.send(Message::Quit);
                break;
            }
        }
    });
    rune::run_windows_with_args(
        rune::RunOptions { accessory: true },
        Vec::<String>::new(),
        move |_| {
            let primary = app::<main_window::State>("ArcRelay", (1180., 760.))
                .on_quit_request(|s, _| {
                    s.host.send(Request::Quit);
                    rune::QuitResponse::Defer
                })
                .chrome(rune::Chrome {
                    full_size_content: true,
                    traffic_lights: Some((20., 20.)),
                    drag_regions: true,
                })
                .windowless();
            // The main window can release its backing store when hidden. Keep the
            // shortcut panel warm so another paste does not require GPU startup.
            #[cfg(target_os = "macos")]
            let primary = primary.release_gpu_when_closed();
            let picker = app::<clipboard::State>("ArcRelay 剪贴板", (540., 820.)).windowless();
            let main_handle = primary.handle();
            let picker_handle = picker.handle();
            // Only the visible diagnostic or calibration page needs a periodic
            // update. With no timer requested this thread sleeps indefinitely.
            let (timer, changes) = mpsc::channel::<Option<Duration>>();
            let target = main_handle.clone();
            thread::spawn(move || {
                let mut interval = None;
                loop {
                    match interval {
                        None => match changes.recv() {
                            Ok(value) => interval = value,
                            Err(_) => break,
                        },
                        Some(delay) => match changes.recv_timeout(delay) {
                            Ok(value) => interval = value,
                            Err(mpsc::RecvTimeoutError::Timeout) => {
                                target.update(|s, _| s.event("tick", Value::Null))
                            }
                            Err(mpsc::RecvTimeoutError::Disconnected) => break,
                        },
                    }
                }
            });
            let main_host = Host {
                label: "main".into(),
                timer: Some(timer),
                requests: Some(requests.clone()),
                ..Host::default()
            };
            let picker_host = Host {
                label: "clipboard".into(),
                requests: Some(requests.clone()),
                previews: Some(painter(picker_handle.clone(), clipboard::State::rendered)),
                ..Host::default()
            };
            thread::spawn(move || dispatch(main_handle, picker_handle, requests, inbox));
            let panel = WindowOptions::launcher_panel();
            // Preserve nonactivation and Spaces behavior, but allow Rune to
            // shrink hidden Metal drawables and discard unused image textures.
            #[cfg(target_os = "macos")]
            let panel = panel.macos(|preset| {
                rune::MacWindowOptions::default()
                    .nonactivating_panel(true)
                    .collection_behavior(preset.panel_collection_behavior())
            });
            vec![
                rune::AnyWindowSpec::from(window(
                    primary,
                    main_host,
                    WindowOptions::default()
                        .visible(false)
                        .min_size((920., 620.))
                        .borderless(!cfg!(target_os = "macos")),
                )),
                window(
                    picker,
                    picker_host,
                    panel
                        .always_on_top(cfg!(target_os = "windows"))
                        .resizable(true)
                        .min_size((420., 560.))
                        .windows(|w| w.tool_window(true).skip_taskbar(true).no_activate(true))
                        .linux(|l| l.skip_taskbar(true)),
                )
                .into(),
            ]
        },
    );
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn clear_supersedes_queued_html_and_coalesces_selection() {
        let mut queue = Pending::default();
        for id in 0..30 {
            let dropped = queue.push(Paint::Render(
                id.to_string(),
                preview::Layout {
                    html: "private".into(),
                    width: 100,
                    max_height: 50,
                    scale: 1.,
                    dark: false,
                },
            ));
            assert_eq!(dropped.is_some(), id >= 24);
        }
        assert_eq!(queue.tasks.len(), 24);
        queue.push(Paint::Clear);
        assert_eq!(queue.generation, 1);
        for id in 0..40 {
            queue.push(Paint::Word("select".into(), (id as f32, 0.)));
        }
        assert_eq!(queue.tasks.len(), 2);
        assert!(matches!(queue.tasks.front(), Some(Paint::Clear)));
        assert!(matches!(
            queue.tasks.back(),
            Some(Paint::Word(_, (39., 0.)))
        ));
    }
}
