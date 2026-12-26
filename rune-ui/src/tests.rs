//! Native tests use the same typed state, event handlers and render tree as the
//! production shell. No system clipboard, AppKit windows or user data required.
use super::{Host, auxiliary, clipboard, main_window, protocol::Request};
use rune::{Env, Runtime};
use serde_json::{Value, json};
use std::sync::mpsc;

fn host(label: &str) -> (Host, mpsc::Receiver<Request>) {
    let (send, receive) = mpsc::channel();
    (
        Host {
            label: label.to_owned(),
            requests: Some(send),
            ..Default::default()
        },
        receive,
    )
}

fn picker(theme: &str) -> clipboard::State {
    let (host, rx) = host("clipboard");
    let mut state = clipboard::State::default();
    state.host = host;
    state.shown(Value::Null);
    let mut history = false;
    let mut labels = false;
    let mut settings = false;
    let now = chrono::Utc::now().timestamp_millis();
    let mut count = 0;
    while let Ok(request) = rx.try_recv() {
        count += 1;
        assert!(count < 100, "unexpected startup request loop");
        let Request::Call {
            window,
            command,
            args,
            tag,
        } = request
        else {
            continue;
        };
        assert_eq!(window, "clipboard");
        let value = match command.as_str() {
            "get_app_settings" => {
                settings = true;
                json!({"theme":theme,"language":"zhCn","clipboardSortBy":"updatedAt","clipboardAutoFocusSearch":true})
            }
            "clipboard_labels" => {
                labels = true;
                json!([{"id":"work","name":"工作","color":"#3B82F6"}])
            }
            "clipboard_history" => {
                history = true;
                assert!(args["cursor"].is_null());
                assert_eq!(args["favoriteOnly"], false);
                assert_eq!(args["search"], "");
                let rows = [
                    ("text", "https://www.arcrelay.app/clipboard", "Safari"),
                    (
                        "text",
                        "设备列表 · MacBook Pro · iPhone 15 Pro · 在线",
                        "Microsoft Edge",
                    ),
                    ("text", "cargo check --workspace --all-targets", "Terminal"),
                    ("text", "ArcRelay · 本地优先的设备协同", "Notes"),
                    ("text", "周五下午三点，确认设备配对和文件传输。", "Messages"),
                    ("text", "Design review", "Figma"),
                ];
                let entries = rows.into_iter().enumerate().map(|(n,(kind,text,source))| {
                    json!({"id":100+n,"kind":kind,"preview":text,"sourceApp":source,
                        "sourceDeviceName":"此电脑","sizeBytes":text.len(),"characterCount":text.chars().count(),
                        "itemCount":1,"available":true,"favorite":n==1,"sensitive":false,
                        "firstCapturedAtMs":now-60000*(n+1) as i64,"updatedAtMs":now-60000*(n+1) as i64})
                }).collect::<Vec<_>>();
                json!({"revision":1,"entries":entries,"nextCursor":null,"totalCount":rows.len()})
            }
            "clipboard_edit_origins" => json!([]),
            "get_clipboard_window_pinned" => json!(false),
            "get_transfer_state" => json!({"devices":[]}),
            _ => Value::Null,
        };
        state.reply(tag, Ok(value));
    }
    assert!(history && labels && settings);
    state
}

fn main_scene(page: &str, theme: &str) -> main_window::State {
    let mut state = main_window::State::default();
    state.shown(json!({"page":page}));
    main_window::fixture(&mut state);
    state.reply(
        "settings".into(),
        Ok(json!({"theme":theme,"language":"zhCn","deviceName":"MacBook Pro"})),
    );
    state
}

fn auxiliary_scene(label: &str, theme: &str) -> auxiliary::State {
    let mut state = auxiliary::State::default();
    state.label = label.to_owned();
    state.shown(Value::Null);
    state.reply(
        "settings".into(),
        Ok(json!({"theme":theme,"language":"zhCn"})),
    );
    state
}

#[test]
fn render_window_states_without_tokio() {
    let env = Env {
        system_dark: false,
        scale: 1.,
    };
    let mut picker = Runtime::new(picker("light"), clipboard::view, (540., 820.), env);
    picker.frame(0.);
    picker.state.hidden();
    picker.frame(1. / 60.);
    for page in [
        "actions",
        "notifications",
        "automations",
        "privacy",
        "transfer",
        "files",
        "printers",
        "input",
        "settings",
    ] {
        let mut rt = Runtime::new(
            main_scene(page, "dark"),
            main_window::view,
            (1180., 760.),
            env,
        );
        rt.frame(0.);
        rt.state.hidden();
    }
    for label in [
        "permission-guide",
        "gaze-calibration-0",
        "tray-transfer",
        "clipboard-editor-1",
    ] {
        let mut rt = Runtime::new(
            auxiliary_scene(label, "light"),
            auxiliary::view,
            (860., 760.),
            env,
        );
        rt.frame(0.);
        rt.state.hidden();
    }
}

#[cfg(feature = "headless")]
#[test]
fn capture_native_scenes() {
    let Some(output) = std::env::var_os("ARCRELAY_RUNE_SCREENSHOTS") else {
        return;
    };
    let output = std::path::PathBuf::from(output);
    std::fs::create_dir_all(&output).unwrap();
    for theme in ["light", "dark"] {
        for surface in [
            "clipboard",
            "actions",
            "notifications",
            "automations",
            "privacy",
            "transfer",
            "files",
            "printers",
            "input",
            "settings",
            "permission-guide",
            "tray-transfer",
            "clipboard-editor-1",
            "gaze-calibration-0",
        ] {
            let stem = format!("{surface}-{theme}");
            let path = output.join(format!("{stem}.png"));
            let args = vec![
                "--snap".to_owned(),
                path.display().to_string(),
                "--tree".into(),
                output.join(format!("{stem}.json")).display().to_string(),
            ];
            let factory = move |_: &[rune::Display]| {
                use rune::{AnyWindowSpec, AppSpec, WindowSpec};
                let win: AnyWindowSpec = match surface {
                    "clipboard" => WindowSpec::from_app(
                        surface,
                        AppSpec::new(
                            surface,
                            (540., 820.),
                            clipboard::State::default,
                            clipboard::view,
                        )
                        .with_state(picker(theme)),
                    )
                    .into(),
                    "permission-guide" | "tray-transfer" | "clipboard-editor-1"
                    | "gaze-calibration-0" => {
                        let size = match surface {
                            "permission-guide" => (430., 800.),
                            "tray-transfer" => (440., 520.),
                            "clipboard-editor-1" => (1100., 760.),
                            _ => (1180., 760.),
                        };
                        WindowSpec::from_app(
                            surface,
                            AppSpec::new(surface, size, auxiliary::State::default, auxiliary::view)
                                .with_state(auxiliary_scene(surface, theme)),
                        )
                        .into()
                    }
                    _ => WindowSpec::from_app(
                        surface,
                        AppSpec::new(
                            surface,
                            (1180., 760.),
                            main_window::State::default,
                            main_window::view,
                        )
                        .with_state(main_scene(surface, theme)),
                    )
                    .into(),
                };
                vec![win]
            };
            rune::try_run_windows_with_args(rune::RunOptions::default(), args, factory).unwrap();
            assert!(path.is_file(), "{stem} failed");
        }
    }
}
