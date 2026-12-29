//! Rune owns the UI thread. The host owns global shortcuts, system services and
//! durable data. All windows share one event loop and one private pair of pipes.
use super::{
    Host, Paint, Preview, Product, auxiliary, clipboard, main_window, preview,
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
    fn focus(&mut self, focused: bool) {
        self.host().send(Request::Focus {
            window: self.host().label.clone(),
            focused,
        });
    }
    fn event(&mut self, name: &str, payload: Value) -> bool;
    fn event_tx(&mut self, name: &str, payload: Value, _tx: &mut Tx) -> bool {
        self.event(name, payload)
    }
    fn reply(&mut self, tag: String, result: Result<Value, String>) -> bool;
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
            fn event(&mut self, name: &str, payload: Value) -> bool { self.event(name, payload) }
            fn reply(&mut self, tag: String, result: Result<Value, String>) -> bool { self.reply_changed(tag, result) }
        }
    }
}
surface!(
    main_window,
    |s: &mut main_window::State, host| s.bind_host(host),
    const POLL: Option<fn(&mut Self, f64, &mut Tx) -> bool> = Some(main_window::State::poll);
);
surface!(
    clipboard,
    |s: &mut clipboard::State, host| s.host = host,
    fn event_tx(&mut self, name: &str, payload: Value, tx: &mut Tx) -> bool {
        clipboard::State::event_tx(self, name, payload, tx)
    },
    fn focus(&mut self, focused: bool) {
        self.panel_focus(false, focused);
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
    .on_focus(|s, focused, _| s.focus(focused))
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

fn clipboard_window(
    product: Product,
    requests: Sender<Request>,
) -> (WindowSpec<clipboard::State>, AppHandle<clipboard::State>) {
    let picker = app::<clipboard::State>(
        if product == Product::Suite {
            "ArcRelay 剪贴板"
        } else {
            product.name()
        },
        (540., 820.),
    );
    // Windowless implies keep_running, which would prevent closing a hidden
    // panel. On macOS open an independent window lazily and retire it on idle.
    #[cfg(not(target_os = "macos"))]
    let picker = picker.windowless();
    #[cfg(target_os = "windows")]
    let picker = picker.on_placement(|s, _, _| s.follow_side());
    let handle = picker.handle();
    let host = Host {
        product,
        label: "clipboard".into(),
        requests: Some(requests),
        previews: Some(painter(handle.clone(), clipboard::State::rendered)),
        ..Host::default()
    };
    let panel = WindowOptions::launcher_panel();
    #[cfg(target_os = "macos")]
    let panel = panel.macos(|preset| {
        rune::MacWindowOptions::default()
            .nonactivating_panel(true)
            .collection_behavior(preset.panel_collection_behavior())
    });
    let options = panel
        .always_on_top(cfg!(target_os = "windows"))
        .resizable(true)
        .min_size((420., 560.))
        .windows(|w| w.tool_window(true).skip_taskbar(true).no_activate(true))
        .linux(|l| l.skip_taskbar(true));
    (window(picker, host, options), handle)
}

fn auxiliary_window(product: Product, label: &str) -> (App<auxiliary::State>, WindowOptions) {
    let simple = WindowOptions::default();
    match label {
        "permission-guide" => (
            app(&format!("{} · 权限引导", product.name()), (430., 800.)),
            simple.resizable(false).always_on_top(true).borderless(true),
        ),
        "continuous-paste-hud" => (
            app(
                &format!("{} · Continuous Paste", product.name()),
                (320., 92.),
            ),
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
        _ if label.starts_with("clipboard-editor-") => {
            let editor = app(
                &format!("{} · Clipboard editor", product.name()),
                (1100., 760.),
            );
            #[cfg(target_os = "macos")]
            let editor = editor.titlebar(rune::Titlebar::new(auxiliary::EDITOR_BAR_HEIGHT));
            (editor, simple.min_size((720., 560.)))
        }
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
            Paint::DropDetail => {
                self.tasks.retain(|p| match p {
                    Paint::Render(key, _) => !key.starts_with("preview:"),
                    Paint::Clear | Paint::Thumbnail(..) => true,
                    _ => false,
                });
            }
            Paint::Clear => {
                self.tasks.clear();
                self.generation = self.generation.wrapping_add(1);
            }
            Paint::Select(..) | Paint::Word(..) | Paint::All(..) => {
                self.tasks
                    .retain(|p| !matches!(p, Paint::Select(..) | Paint::Word(..) | Paint::All(..)));
            }
            Paint::Render(tag, _) | Paint::Thumbnail(tag, _) => {
                self.tasks.retain(|p| match p {
                    Paint::Render(old, _) | Paint::Thumbnail(old, _) => {
                        old != tag && !(old.starts_with("preview:") && tag.starts_with("preview:"))
                    }
                    _ => true,
                });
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
                        Paint::DropDetail | Paint::Clear => {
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
                            Paint::DropDetail | Paint::Clear => unreachable!(),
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
                let previous = s.host().presentation.get();
                s.host().presentation.set(previous.wrapping_add(1));
                if let Ok(frame) = serde_json::from_value(payload["frame"].clone()) {
                    tx.instant();
                    tx.set_window_frame(frame);
                }
                if payload["resume"] != true
                    || s.host().label.starts_with("clipboard-editor-")
                    || (previous == 0 && s.host().label == "clipboard")
                {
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
        Message::Reply { tag, result, .. } => handle.update_if(move |s, _| s.reply(tag, result)),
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
            "native-order-out" | "native-order-front" => {
                // Pinned paste temporarily orders the picker out without
                // ending the session. Windows has a separate preview HWND.
                let front = name == "native-order-front";
                #[cfg(target_os = "windows")]
                handle.update_if(move |s, _| {
                    s.host().label == "clipboard" && s.event(&name, payload)
                });
                if front {
                    handle.show();
                } else {
                    handle.hide();
                }
            }
            "native-frame" => handle.update(move |_, tx| {
                if let Ok(frame) = serde_json::from_value(payload) {
                    tx.instant();
                    tx.set_window_frame(frame);
                }
            }),
            "native-drag-window" => handle.update(|_, tx| tx.drag_window()),
            _ => handle.update_if(move |s, tx| {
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

const CLIPBOARD_IDLE: Duration = Duration::from_secs(30);

#[derive(Default)]
struct ClipboardIdle {
    deadline: Option<Instant>,
}

impl ClipboardIdle {
    fn observe(&mut self, message: &Message, was_visible: bool, now: Instant) {
        match message {
            Message::Hide { .. } if was_visible => self.deadline = Some(now + CLIPBOARD_IDLE),
            Message::Show { .. } | Message::Destroy { .. } => self.deadline = None,
            _ => {}
        }
    }

    fn expired(&mut self, now: Instant) -> bool {
        self.deadline.take_if(|at| now >= *at).is_some()
    }
}

fn needs_tick(label: &str) -> bool {
    matches!(label, "clipboard" | "permission-guide")
        || label.starts_with("gaze-calibration-")
        || label.starts_with("clipboard-editor-")
}

fn broadcast(windows: &HashMap<String, Endpoint>, name: String, payload: Value) {
    // Deliver the small projection first so the original snapshot can
    // always be moved into the final full listener.
    let peers_only = name == "transfer-state";
    if peers_only && let Some(panel) = windows.get("clipboard").filter(|w| w.visible) {
        (panel.deliver)(Message::Event {
            window: None,
            name: name.clone(),
            payload: protocol::peer_snapshot(&payload),
        });
    }
    let mut targets = windows
        .iter()
        .filter(|(label, w)| {
            w.visible
                && !(peers_only && *label == "clipboard")
                && protocol::subscribed(label, &name)
        })
        .peekable();
    while let Some((_, w)) = targets.next() {
        if targets.peek().is_none() {
            (w.deliver)(Message::Event {
                window: None,
                name,
                payload,
            });
            break;
        } else {
            (w.deliver)(Message::Event {
                window: None,
                name: name.clone(),
                payload: payload.clone(),
            });
        }
    }
}

fn dispatch(
    product: Product,
    main: AppHandle<main_window::State>,
    picker: Option<AppHandle<clipboard::State>>,
    requests: Sender<Request>,
    inbox: mpsc::Receiver<Message>,
) {
    let mut windows = HashMap::from([(
        "main".to_string(),
        Endpoint {
            deliver: route(main.clone()),
            visible: false,
        },
    )]);
    if let Some(picker) = picker {
        windows.insert(
            "clipboard".into(),
            Endpoint {
                deliver: route(picker),
                visible: false,
            },
        );
    }
    let mut idle = ClipboardIdle::default();
    let interval = Duration::from_millis(500);
    let mut tick = Instant::now() + interval;
    loop {
        // One deadline on the dispatcher, even when no window needs ticks.
        // Reopening and expiry are serialized with all window messages.
        let now = Instant::now();
        if idle.expired(now)
            && let Some(panel) = windows.remove("clipboard")
        {
            (panel.deliver)(Message::Destroy {
                window: "clipboard".into(),
            });
        }
        let ticking = windows
            .iter()
            .any(|(label, w)| needs_tick(label) && w.visible);
        if ticking && now >= tick {
            for (label, w) in &windows {
                if needs_tick(label) && w.visible {
                    (w.deliver)(Message::Event {
                        window: None,
                        name: "tick".into(),
                        payload: Value::Null,
                    });
                }
            }
            tick = now + interval;
        }
        let wake = idle
            .deadline
            .into_iter()
            .chain(ticking.then_some(tick))
            .min();
        let input = if let Some(at) = wake {
            match inbox.recv_timeout(at.saturating_duration_since(Instant::now())) {
                Ok(msg) => msg,
                Err(mpsc::RecvTimeoutError::Timeout) => continue,
                Err(_) => Message::Quit,
            }
        } else {
            inbox.recv().unwrap_or(Message::Quit)
        };
        let target = match input {
            Message::Quit => {
                main.quit();
                return;
            }
            Message::Reply {
                ref window,
                ref tag,
                ..
            } if window == "main" && tag.starts_with("promise:") => {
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
                broadcast(&windows, name, payload);
                continue;
            }
            Message::Event {
                window: Some(ref label),
                ..
            }
            | Message::Reply {
                window: ref label, ..
            }
            | Message::Show {
                window: ref label, ..
            }
            | Message::Hide { window: ref label }
            | Message::Destroy { window: ref label } => label.clone(),
        };
        if !product.allows_window(&target) {
            continue;
        }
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
                if label == "clipboard" {
                    let (mut spec, handle) = clipboard_window(product, sender);
                    // The previous panel may still be closing on this UI turn.
                    // The host protocol always uses the stable "clipboard" label.
                    spec.key = format!("clipboard-{}", uuid::Uuid::new_v4());
                    rune::open_window(spec);
                    let _ = send.send(route(handle));
                    return;
                }
                let mut host = Host {
                    product,
                    label,
                    requests: Some(sender),
                    ..Default::default()
                };
                let (app, mut options) = auxiliary_window(product, &host.label);
                if let Some((position, size)) = geometry {
                    options.position = position;
                    options.physical_size = size;
                }
                let handle = app.handle();
                if host.label.starts_with("clipboard-editor-") {
                    host.previews = Some(painter(handle.clone(), auxiliary::State::rendered));
                }
                rune::open_window(window(app, host, options));
                let _ = send.send(route(handle));
            });
            let Ok(deliver) = receive.recv_timeout(Duration::from_secs(5)) else {
                continue;
            };
            windows.insert(
                target.clone(),
                Endpoint {
                    deliver,
                    visible: false,
                },
            );
        }
        let Some(w) = windows.get_mut(&target) else {
            continue;
        };
        if cfg!(target_os = "macos") && target == "clipboard" {
            idle.observe(&input, w.visible, Instant::now());
        }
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
pub(super) fn run(product: Product, version: String) {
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
            let primary = app::<main_window::State>(product.name(), (1180., 760.))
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
            // The main window releases its backing store immediately on hide.
            #[cfg(target_os = "macos")]
            let primary = primary.release_gpu_when_closed();
            let main_handle = primary.handle();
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
                                target.update_if(|s, _| s.event("tick", Value::Null))
                            }
                            Err(mpsc::RecvTimeoutError::Disconnected) => break,
                        },
                    }
                }
            });
            let main_host = Host {
                product,
                version,
                label: "main".into(),
                timer: Some(timer),
                requests: Some(requests.clone()),
                ..Host::default()
            };
            let mut windows = vec![rune::AnyWindowSpec::from(window(
                primary,
                main_host,
                WindowOptions::default()
                    .visible(false)
                    .min_size((920., 620.))
                    .borderless(!cfg!(target_os = "macos")),
            ))];
            let picker = if cfg!(target_os = "macos") || !product.allows_window("clipboard") {
                None
            } else {
                let (spec, handle) = clipboard_window(product, requests.clone());
                windows.push(spec.into());
                Some(handle)
            };
            thread::spawn(move || dispatch(product, main_handle, picker, requests, inbox));
            windows
        },
    );
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn subscriptions_keep_native_windows_isolated() {
        use protocol::subscribed;
        for label in [
            "clipboard",
            "permission-guide",
            "clipboard-editor-5",
            "gaze-calibration-2",
        ] {
            assert!(needs_tick(label));
            assert!(!subscribed(label, "transfer-progress"));
            assert!(!subscribed(label, "gaze-preview"));
        }
        for label in ["main", "continuous-paste-hud", "tray-transfer"] {
            assert!(!needs_tick(label));
        }
        assert!(subscribed("main", "gaze-preview"));
        assert!(subscribed("main", "gaze-calibration-cancel"));
        assert!(subscribed("tray-transfer", "transfer-progress"));
        assert!(subscribed("clipboard-editor-5", "app-settings-changed"));
        assert!(subscribed("gaze-calibration-2", "gaze-calibration-flow"));
        assert!(subscribed("clipboard", "transfer-state"));
        assert!(!subscribed("continuous-paste-hud", "transfer-state"));
        let peers = serde_json::json!({"revision":9,"peers":[{"id":"peer"}]});
        let mut full = peers.clone();
        full["transfers"] = serde_json::json!([{"files":[{"name":"private"}]}]);
        assert_eq!(protocol::peer_snapshot(&full), peers);
    }

    #[test]
    fn broadcasts_skip_hidden_and_unrelated_windows_and_only_share_peers_with_clipboard() {
        let (send, events) = mpsc::channel();
        let windows = ["main", "clipboard", "tray-transfer", "clipboard-editor-1"]
            .into_iter()
            .map(|label| {
                let tx = send.clone();
                (
                    label.to_owned(),
                    Endpoint {
                        visible: label != "tray-transfer",
                        deliver: Box::new(move |msg| {
                            let Message::Event { payload, .. } = msg else {
                                panic!("expected event")
                            };
                            tx.send((label, payload)).unwrap();
                        }),
                    },
                )
            })
            .collect();
        for n in 1..=25 {
            broadcast(&windows, "transfer-progress".into(), serde_json::json!(n));
            assert_eq!(events.try_recv().unwrap(), ("main", serde_json::json!(n)));
        }
        assert!(events.try_recv().is_err());
        let snapshot = serde_json::json!({"revision":26,"peers":[],"transfers":[{"id":"a"}]});
        broadcast(&windows, "transfer-state".into(), snapshot.clone());
        let received = events.try_iter().collect::<HashMap<_, _>>();
        assert_eq!(received.len(), 2);
        assert_eq!(received["main"], snapshot);
        assert_eq!(
            received["clipboard"],
            serde_json::json!({"revision":26,"peers":[]})
        );
    }

    #[test]
    fn clipboard_idle_deadline_cancels_on_reopen_and_fires_once_per_hide() {
        let mut idle = ClipboardIdle::default();
        let start = Instant::now();
        let hide = Message::Hide {
            window: "clipboard".into(),
        };
        let show = Message::Show {
            window: "clipboard".into(),
            payload: Value::Null,
        };
        idle.observe(&hide, false, start);
        assert!(idle.deadline.is_none());
        idle.observe(&hide, true, start);
        let almost = start + CLIPBOARD_IDLE - Duration::from_millis(1);
        assert!(!idle.expired(almost));
        idle.observe(&show, false, almost);
        let later = start + CLIPBOARD_IDLE;
        assert!(!idle.expired(later));
        idle.observe(&hide, true, later);
        idle.observe(&hide, false, later + Duration::from_secs(1));
        assert!(!idle.expired(later + Duration::from_secs(1)));
        assert!(idle.expired(later + CLIPBOARD_IDLE));
        assert!(!idle.expired(later + CLIPBOARD_IDLE));
        idle.observe(&hide, true, later);
        idle.observe(
            &Message::Destroy {
                window: "clipboard".into(),
            },
            false,
            later,
        );
        assert!(idle.deadline.is_none());
    }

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
