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

fn picker(theme: &str, mut fixture: Value) -> clipboard::State {
    let (mut host, rx) = host("clipboard");
    let (paint, tasks) = mpsc::channel();
    host.previews = Some(std::rc::Rc::new(move |task| paint.send(task).unwrap()));
    let now = chrono::Utc::now().timestamp_millis();
    // Preserve the ages seen by the browser even if the native test runs later.
    if let Some(stamp) = fixture["now"].as_i64() {
        for item in fixture["history"]["entries"].as_array_mut().unwrap() {
            for field in ["firstCapturedAtMs", "capturedAtMs", "updatedAtMs"] {
                if let Some(old) = item[field].as_i64() {
                    item[field] = json!(now - (stamp - old));
                }
            }
        }
    }
    let mut state = clipboard::State::default();
    state.host = host;
    state.shown(json!({"viewportWidth":538.0,"viewportHeight":650.0,"scale":2.0,"systemDark":theme=="dark"}));
    let mut history = false;
    let mut labels = false;
    let mut settings = false;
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
        if command == "clipboard_history" {
            assert!(
                !history,
                "initial settings must not repeat the history query"
            );
            history = true;
        }
        let value = match command.as_str() {
            "get_app_settings" => {
                settings = true;
                json!({"theme":theme,"language":"zhCn","clipboardSortBy":"updatedAt","clipboardAutoFocusSearch":true})
            }
            "clipboard_labels" if !fixture.is_null() => {
                labels = true;
                fixture["labels"].take()
            }
            "clipboard_history" if !fixture.is_null() => fixture["history"].clone(),
            "clipboard_thumbnail" | "clipboard_html_preview" if !fixture.is_null() => {
                let id = args["id"].as_u64().unwrap().to_string();
                fixture["rows"]
                    .get_mut(&id)
                    .map(Value::take)
                    .unwrap_or_default()
            }
            "clipboard_labels" => {
                labels = true;
                json!([{"id":"work","name":"工作","color":"#3B82F6"}])
            }
            "clipboard_history" => {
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
    let mut painted = false;
    while let Ok(task) = tasks.try_recv() {
        match task {
            crate::Paint::Render(tag, layout) => {
                let mut document = crate::preview::Document::new(layout).unwrap();
                state.rendered(tag, Ok(document.paint()));
                painted = true;
            }
            crate::Paint::Thumbnail(tag, value) => state.rendered(
                tag,
                Ok(clipboard::decode_image(&value).expect("fixture thumbnail")),
            ),
            _ => {}
        }
    }
    if !fixture.is_null() {
        assert!(painted, "the browser HTML fixture did not reach Blitz");
    }
    state.host.previews = None;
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

#[cfg(feature = "headless")]
fn captured_main(page: &str, theme: &str, fixture: &std::path::Path) -> main_window::State {
    if let Some(product) = page.strip_prefix("standalone-") {
        let mut state = main_window::State::default();
        let input = product == "input";
        state.bind_host(Host {
            product: if input {
                super::Product::Input
            } else {
                super::Product::Clipboard
            },
            label: "main".into(),
            ..Default::default()
        });
        state.shown(Value::Null);
        state.reply(
            "settings".into(),
            Ok(json!({
                "theme":theme, "language":"zhCn",
                "inputActive":input, "clipboardActive":!input,
                "clipboardShortcut":"CmdOrCtrl+Shift+V",
                "clipboardEnabled":true, "clipboardSyncEnabled":false,
                "clipboardNetworkEnabled":false, "clipboardSortBy":"updatedAt"
            })),
        );
        state.reply(
            "desktop".into(),
            Ok(json!({
                "revision":1, "localDeviceName":"Studio", "serverRunning":input,
                "connectedDevices":if input { vec![json!({"id":"pc","name":"PC"})] } else { vec![] }
            })),
        );
        if input {
            state.reply("input".into(), Ok(json!({
                "revision":1, "serviceInstanceId":"mac",
                "nearbyPeers":[{"serviceInstanceId":"pc", "displayName":"Office PC"}],
                "configuration":{"inputSharingEnabled":true, "layout":{"displays":{
                    "a":{"displayId":"a","deviceId":"mac","deskRectUm":{"x":0,"y":40000,"width":400000,"height":250000}},
                    "b":{"displayId":"b","deviceId":"pc","deskRectUm":{"x":400000,"y":0,"width":500000,"height":290000}}
                }}}
            })));
        } else {
            state.reply("capture:retention-load".into(), Ok(json!(30)));
            state.reply(
                "capture:sensitive".into(),
                Ok(json!({"enabled":true,"customKeywords":[]})),
            );
        }
        return state;
    }
    let history = page == "automations-history";
    let mut rule_editor = page
        .strip_prefix("automations-")
        .filter(|v| matches!(*v, "edit" | "trigger" | "conditions" | "check"));
    let page = if page.starts_with("automations-") {
        "automations"
    } else {
        page
    };
    if !fixture.is_file() {
        let mut state = main_scene(page, theme);
        if let Some(tab) = page.strip_prefix("settings-") {
            state.capture_settings_tab(tab);
        }
        return state;
    }
    let data: Value = serde_json::from_slice(&std::fs::read(fixture).unwrap()).unwrap();
    let (host, rx) = host("main");
    let mut state = main_window::State::default();
    state.host = host;
    state.shown(json!({"page":page}));
    if let Some(tab) = page.strip_prefix("settings-") {
        state.capture_settings_tab(tab);
    }
    if history {
        state.open_history("", "");
    }
    let mut calls = 0;
    let mut sample_folder = data["sampleFolder"].as_str();
    loop {
        let Ok(request) = rx.try_recv() else {
            if let Some(scene) = rule_editor.take() {
                state.capture_rule_editor(scene);
                continue;
            }
            if let Some(path) = sample_folder.take() {
                state.capture_file_path(path);
                continue;
            }
            break;
        };
        calls += 1;
        assert!(calls < 100, "unexpected {page} startup request loop");
        if let Request::Call {
            command, tag, args, ..
        } = request
        {
            let value = match command.as_str() {
                "list_remote_directory" => data["list_remote_directory"]
                    .get(args["relativePath"].as_str().unwrap())
                    .unwrap()
                    .clone(),
                "cancel_remote_thumbnails" | "get_remote_file_thumbnail" => Value::Null,
                "native_agent_preset" => json!("daily"),
                "list_system_share_requests" => json!([]),
                "take_pending_tray_navigation"
                | "take_pending_transfer_request"
                | "observe_print_jobs"
                | "observe_action_output" => Value::Null,
                _ => data
                    .get(&command)
                    .unwrap_or_else(|| panic!("{page} fixture missing {command}"))
                    .clone(),
            };
            state.reply(tag, Ok(value));
        }
    }
    assert!(calls >= 3);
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
    let mut picker = Runtime::new(
        picker("light", Value::Null),
        clipboard::view,
        (540., 820.),
        env,
    );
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
            "clipboard-selection",
            "standalone-clipboard",
            "standalone-input",
            "actions",
            "notifications",
            "automations",
            "automations-dashboard",
            "automations-history",
            "automations-edit",
            "automations-trigger",
            "automations-conditions",
            "automations-check",
            "privacy",
            "transfer",
            "files",
            "printers",
            "input",
            "settings",
            "settings-general",
            "settings-files",
            "settings-clipboard",
            "settings-screenshot",
            "settings-notifications",
            "settings-agent",
            "permission-guide",
            "tray-transfer",
            "clipboard-editor-1",
            "gaze-calibration-0",
        ] {
            if let Ok(filter) = std::env::var("ARCRELAY_CAPTURE_FILTER")
                && !filter.is_empty()
                && !filter.split(',').any(|part| surface.starts_with(part))
            {
                continue;
            }
            let stem = format!("{surface}-{theme}");
            let path = output.join(format!("{stem}.png"));
            let args = vec![
                "--at".into(),
                "1.0".into(),
                "--snap".to_owned(),
                path.display().to_string(),
                "--tree".into(),
                output.join(format!("{stem}.json")).display().to_string(),
            ];
            let fixture = if surface == "clipboard-selection" {
                output.join(format!("clipboard-{theme}-fixture.json"))
            } else {
                output.join(format!("{stem}-fixture.json"))
            };
            let factory = move |_: &[rune::Display]| {
                use rune::{AnyWindowSpec, AppSpec, WindowSpec};
                let win: AnyWindowSpec = match surface {
                    "clipboard" | "clipboard-selection" => WindowSpec::from_app(
                        surface,
                        AppSpec::new(
                            surface,
                            (540., 820.),
                            clipboard::State::default,
                            clipboard::view,
                        )
                        .with_state({
                            let mut state = picker(
                                theme,
                                if fixture.is_file() {
                                    serde_json::from_slice(&std::fs::read(&fixture).unwrap())
                                        .unwrap()
                                } else {
                                    Value::Null
                                },
                            );
                            if surface == "clipboard-selection" {
                                state.capture_multi_selection();
                            }
                            state
                        }),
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
                        .with_state(captured_main(surface, theme, &fixture)),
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
