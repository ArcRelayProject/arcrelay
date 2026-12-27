//! Exercise AppKit on the process main thread with synthetic data only.
//! Run with ARCRELAY_RUNE_SMOKE=1 on a machine with a graphical session.
use arcrelay_rune_ui::protocol::{self, Message, Request};
use serde_json::{Value, json};
use std::{
    process::{Command, Stdio},
    sync::mpsc,
    thread,
    time::{Duration, Instant},
};

fn main() {
    if std::env::var_os("ARCRELAY_RUNE_SMOKE").is_none() {
        return;
    }
    if std::env::args().nth(1).as_deref() == Some("--child") {
        return arcrelay_rune_ui::run();
    }
    let mut child = Command::new(std::env::current_exe().unwrap())
        .arg("--child")
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .spawn()
        .unwrap();
    let mut sink = child.stdin.take().unwrap();
    let mut stream = child.stdout.take().unwrap();
    let (send, recv) = mpsc::channel();
    thread::spawn(move || {
        while let Ok(req) = protocol::read::<Request>(&mut stream) {
            if send.send(req).is_err() {
                break;
            }
        }
    });
    let mut post = |msg| protocol::write(&mut sink, &msg).unwrap();
    let mut presentations = Vec::new();
    for label in [
        "clipboard",
        "clipboard",
        "tray-transfer",
        "main",
        "permission-guide",
        "clipboard-editor-1",
        "continuous-paste-hud",
        "gaze-calibration-0",
        "main",
        "clipboard",
    ] {
        let start = Instant::now();
        let window = label.to_string();
        post(Message::Show {
            window: window.clone(),
            payload: json!({"focus":false,"frame":[40,60,540,700],"model":{"title":"ArcRelay","position":"1 / 2","preview":"Testing","total":2,"current":1}}),
        });
        loop {
            let req = recv
                .recv_timeout(Duration::from_secs(15).saturating_sub(start.elapsed()))
                .unwrap_or_else(|e| panic!("{label} failed to render: {e}"));
            if let Request::Call {
                window: source,
                command,
                tag,
                args,
            } = req
            {
                if command == "native_test_frame" && source == label {
                    if label == "clipboard" {
                        presentations.push(args.as_u64().unwrap());
                    }
                    eprintln!("{label} frame drawn in {:?}", start.elapsed());
                    break;
                }
                let reply = match command.as_str() {
                    "clipboard_history" => json!({"revision":1,"entries":[],"totalCount":0}),
                    "get_app_settings" => json!({"theme":"light","language":"zhCn"}),
                    "clipboard_labels" | "list_system_share_requests" => json!([]),
                    _ => Value::Null,
                };
                post(Message::Reply {
                    window: source,
                    tag,
                    result: Ok(reply),
                });
            }
        }
        post(Message::Hide {
            window: window.clone(),
        });
        if label.starts_with("clipboard-editor-") || label.starts_with("gaze-calibration-") {
            post(Message::Destroy { window });
        }
        // Keep the first two shows close together. The last show must get
        // a fresh panel after the macOS idle deadline, with the main app alive.
        if cfg!(target_os = "macos") && label == "clipboard" && presentations.len() == 2 {
            thread::sleep(Duration::from_secs(31));
        } else {
            thread::sleep(Duration::from_millis(200));
        }
    }
    assert_eq!(
        presentations,
        [1, 2, if cfg!(target_os = "macos") { 1 } else { 3 }]
    );
    post(Message::Quit);
    drop(sink);
    let stop = Instant::now();
    loop {
        if let Some(status) = child.try_wait().unwrap() {
            assert!(status.success(), "{status}");
            break;
        }
        if stop.elapsed() > Duration::from_secs(8) {
            child.kill().unwrap();
            child.wait().unwrap();
            panic!("Rune did not shut down after Quit");
        }
        thread::sleep(Duration::from_millis(50));
    }
}
