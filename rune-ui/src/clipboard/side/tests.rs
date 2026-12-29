use super::*;
use crate::clipboard::{Item, Kind, Preview, PreviewMenu, model::TextPreview};
use rune::{AppSpec, WindowSpec};

fn scene(theme: &str, mode: &str, size: [f32; 2]) -> State {
    let mut s = State {
        theme: theme.into(),
        language: if mode == "narrow" { "enUs" } else { "zhCn" }.into(),
        ..State::default()
    };
    s.side.placement = place(
        [1200., 60., 420., 760.],
        [0., 0., 1800., 900.],
        2.,
        size,
        None,
    );
    let source = "周五的设计评审改到下午三点，在二楼靠窗的会议室。请带上最新版的交互稿，我们会一起过一遍设备配对和文件传输流程。\n\n如果有时间，也想看一下深色模式下的阅读效果，以及在小屏幕上切换窗口时的表现。";
    let mut preview = Preview::new(
        Item {
            id: 12,
            kind: Kind::Text,
            source_app: Some(
                if mode == "narrow" {
                    "Microsoft Visual Studio Code"
                } else {
                    "Apple Handoff"
                }
                .into(),
            ),
            preview: source.into(),
            character_count: Some(source.chars().count() as u64),
            updated_at_ms: 1_798_441_260_000,
            available: true,
            ..Item::default()
        },
        12,
    );
    preview.loading = false;
    preview.text = Some(TextPreview {
        source: source.into(),
        format: "text".into(),
        safe_html: None,
        render_limited: false,
    });
    if mode == "narrow" {
        preview.selection = "设计评审".into();
        preview.open_menu(PreviewMenu::Drag);
    }
    if mode == "format" {
        preview.open_menu(PreviewMenu::Format);
    }
    if mode == "files" {
        preview.item.kind = Kind::Files;
        preview.item.source_app = Some("Finder".into());
        preview.item.item_count = 2;
        preview.item.size_bytes = 1521436;
        preview.text = None;
        preview.files = vec!["会议纪要.pdf".into(), "设备清单.xlsx".into()];
    }
    if mode == "image" {
        preview.item.kind = Kind::Image;
        preview.item.width = Some(256);
        preview.item.height = Some(256);
        preview.item.size_bytes = 24367;
        preview.text = None;
        preview.image = crate::clipboard::decode_image(&json!(concat!(
            env!("CARGO_MANIFEST_DIR"),
            "/../icons/128x128@2x.png"
        )));
        preview.open_menu(PreviewMenu::Image);
    }
    s.items.push(preview.item.clone());
    s.preview = Some(preview);
    s
}

#[test]
fn capture_clipboard_preview() {
    let Some(output) = std::env::var_os("ARCRELAY_RUNE_SCREENSHOTS") else {
        return;
    };
    let output = std::path::PathBuf::from(output);
    std::fs::create_dir_all(&output).unwrap();
    for (mode, size) in [
        ("text", DEFAULT),
        ("short", [660., 320.]),
        ("narrow", MIN),
        ("format", [502., 380.]),
        ("files", [486., 284.]),
        ("image", [532., 390.]),
    ] {
        for theme in ["light", "dark"] {
            let stem = format!("preview-{mode}-{theme}");
            let path = output.join(format!("{stem}.png"));
            let args = vec![
                "--at".into(),
                "1.0".into(),
                "--snap".to_owned(),
                path.display().to_string(),
                "--tree".into(),
                output.join(format!("{stem}.json")).display().to_string(),
                "--theme".into(),
                theme.into(),
                "--scale".into(),
                "2".into(),
            ];
            let factory = move |_: &[rune::Display]| -> Vec<rune::AnyWindowSpec> {
                let app = AppSpec::new("preview", size.into(), State::default, view::side_window)
                    .with_state(scene(theme, mode, size));
                vec![WindowSpec::from_app("preview", app).into()]
            };
            rune::try_run_windows_with_args(rune::RunOptions::default(), args, factory).unwrap();
            assert!(path.is_file());
        }
    }
}

fn window(mode: &str, size: [f32; 2]) -> rune::Runtime<State> {
    let mut rt = rune::Runtime::new(
        scene("light", mode, size),
        view::side_window,
        size.into(),
        rune::Env::new(false, 1.),
    );
    rt.on_key = Some(State::key);
    rt.set_system_reduced_motion(true);
    rt.frame(0.);
    rt
}

fn click(rt: &mut rune::Runtime<State>, key: &str) {
    let (x, y) = rt.find(key).unwrap_or_else(|| panic!("missing {key}"));
    rt.pointer_down(x, y);
    rt.pointer_up(x, y);
    rt.frame(1. / 60.);
}

fn press(rt: &mut rune::Runtime<State>, key: rune::Key) {
    rt.key(rune::KeyEvent {
        key,
        mods: rune::Mods::default(),
    });
    rt.frame(1. / 60.);
}

#[test]
fn common_controls_stay_in_one_row_across_record_types_and_widths() {
    for size in [MIN, [460., 320.], DEFAULT] {
        let reference = window("text", size);
        for mode in ["text", "image", "files"] {
            let rt = window(mode, size);
            let mut previous = 0.;
            for key in [
                "preview-drag",
                "preview-format",
                "preview-edit",
                "preview-copy",
                "preview-paste",
                "preview-close",
            ] {
                if mode == "files" && matches!(key, "preview-format" | "preview-edit") {
                    continue;
                }
                let (x, y) = rt.find(key).unwrap();
                assert!(
                    x >= previous + 28. && x < size[0] && (y - 31.).abs() < 1.,
                    "{key}: {x}, {y}"
                );
                if key != "preview-drag" {
                    assert_eq!(rt.find(key), reference.find(key));
                }
                previous = x;
            }
        }
    }
}

#[test]
fn format_and_drag_menus_do_not_resize_or_close_the_preview() {
    let mut rt = window("text", MIN);
    let text = rt.find("clipboard-preview-source");
    click(&mut rt, "preview-drag");
    assert_eq!(rt.find("clipboard-preview-source"), text);
    click(&mut rt, "preview-option-text_file");
    assert_eq!(rt.state.preview.as_ref().unwrap().drag_mode, "text_file");
    click(&mut rt, "preview-format");
    press(&mut rt, rune::Key::Up);
    press(&mut rt, rune::Key::Enter);
    assert!(rt.state.preview.as_ref().unwrap().showing_source());
    click(&mut rt, "preview-format");
    click(&mut rt, "preview-option-text");
    assert!(!rt.state.preview.as_ref().unwrap().showing_source());
    click(&mut rt, "preview-format");
    press(&mut rt, rune::Key::Escape);
    assert!(rt.state.preview.as_ref().unwrap().menu.is_none());
    click(&mut rt, "preview-close");
    assert!(rt.state.preview.is_none());
}

#[test]
fn image_tools_rotate_and_zoom_without_changing_the_common_toolbar() {
    let mut rt = window("image", MIN);
    let paste = rt.find("preview-paste");
    click(&mut rt, "rotate-left");
    click(&mut rt, "zoom-in");
    let preview = rt.state.preview.as_ref().unwrap();
    assert_eq!((preview.rotation, preview.zoom), (3, 1.25));
    click(&mut rt, "sync");
    let preview = rt.state.preview.as_ref().unwrap();
    assert_eq!((preview.rotation, preview.zoom), (0, 1.));
    press(&mut rt, rune::Key::Escape);
    assert!(rt.find("preview-image-tools").is_none());
    assert_eq!(rt.find("preview-paste"), paste);
}

#[test]
fn image_drag_hands_off_and_finishes_in_the_preview_window() {
    use crate::protocol::Request;

    let size = [532., 390.];
    let mut state = scene("light", "image", size);
    state.close_preview_menu();
    state.visible = true;
    let (send, requests) = std::sync::mpsc::channel();
    state.host.label = "clipboard".into();
    state.host.requests = Some(send);
    let mut app =
        AppSpec::new("Picker", (420., 560.), State::default, |_, _| rune::el()).with_state(state);
    let preview = app.shared_window(preview_window(crate::Product::Suite, 12, size.into()));
    let key = preview.key().to_owned();
    let mut picker = app.headless_runtime((420., 560.), rune::Env::default());
    picker.state.side.handle = Some(preview);
    picker.frame(0.);
    picker
        .with_window(&key, |w| {
            w.frame(0.);
            let (x, y) = w.find("clipboard-preview-window").unwrap();
            w.pointer_down(x, y);
            w.pointer_move(x + 18., y);
            w.frame(0.03);
        })
        .unwrap();

    let call = |name: &str| {
        requests
            .try_iter()
            .find_map(|req| match req {
                Request::Call {
                    command, tag, args, ..
                } if command == name => Some((tag, args)),
                _ => None,
            })
            .unwrap_or_else(|| panic!("missing {name}"))
    };
    let (prepare, args) = call("clipboard_prepare_drag");
    assert_eq!(args["ids"], json!([12]));
    let token = "preview-image";
    picker.update(|s, _| {
        s.reply(
            prepare,
            Ok(json!({"token": token, "kind": "files", "count": 1})),
        );
    });
    let (start, args) = call("clipboard_start_drag");
    assert_eq!(args["token"], token);

    // Host events arrive on the picker, but only the preview owns this gesture.
    let path = std::env::temp_dir().join("preview-image.png");
    picker.update(|s, tx| {
        s.event_tx("native-drag", json!({"token": token, "files": [path]}), tx);
        s.reply(start, Ok(serde_json::Value::Null));
    });
    assert!(picker.take_drag_out().is_none());
    picker
        .with_window(&key, |w| {
            w.frame(0.05);
            let drag = w.take_drag_out().expect("preview must start the OS drag");
            assert_eq!(drag.item.paths(), &[path]);
            w.drag_end_sink()
                .borrow_mut()
                .push((drag.path, rune::DragOutcome::Copied));
            w.frame(0.08);
        })
        .unwrap();
    let (_, args) = call("native_drag_completed");
    assert_eq!(args, json!({"token": token, "dropped": true}));
    assert!(!picker.state.drag_busy());
}

#[test]
fn selection_buttons_act_on_selected_text_only() {
    for (key, expected) in [
        ("preview-copy", "clipboard_copy_text"),
        ("preview-paste", "clipboard_paste_text"),
        ("Enter", "clipboard_paste_text"),
    ] {
        let mut rt = window("text", DEFAULT);
        let (send, recv) = std::sync::mpsc::channel();
        rt.state.host.requests = Some(send);
        rt.pointer_down(29., 96.);
        rt.pointer_move(163., 96.);
        rt.pointer_up(163., 96.);
        rt.frame(1. / 60.);
        let selection = rt.state.preview.as_ref().unwrap().selection.clone();
        assert!(!selection.is_empty() && selection.chars().count() < 20);
        if key == "Enter" {
            press(&mut rt, rune::Key::Enter);
        } else {
            click(&mut rt, key);
        }
        assert!(recv.try_iter().any(
            |request| matches!(request, crate::protocol::Request::Call{command,args,..}
            if command==expected && args["content"]==selection)
        ));
    }
}

#[test]
fn fallback_uses_the_same_toolbar_and_protected_records_stay_masked() {
    let mut s = scene("light", "text", MIN);
    s.viewport_width = 418.;
    s.viewport_height = 392.;
    s.side.placement = None;
    s.side.fallback = true;
    let mut rt = rune::Runtime::new(s, view::view, (420., 560.), rune::Env::new(false, 1.));
    rt.set_system_reduced_motion(true);
    rt.frame(0.);
    assert!(rt.find("clipboard-preview-source").is_some());
    click(&mut rt, "preview-format");
    let menu = rt
        .elements()
        .into_iter()
        .find(|e| e.role == "menu")
        .unwrap();
    let [x, y, w, h] = menu.rect;
    assert!(x >= 0. && y >= 0. && x + w <= 420. && y + h <= 560.);
    rt.update(|s, _| {
        s.items[0].sensitive = true;
        s.open_preview(12);
    });
    rt.frame(1. / 60.);
    for key in [
        "clipboard-preview-source",
        "preview-format",
        "preview-drag",
        "preview-copy",
    ] {
        assert!(rt.find(key).is_none(), "{key}");
    }
    assert!(rt.find("preview-close").is_some());
}
