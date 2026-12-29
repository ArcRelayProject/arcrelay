use rune::{AnyWindowSpec, AppSpec, WindowSpec};
use serde_json::{Value, json};

use super::{State, view};

const TEXT: &str = "# ArcRelay · 剪贴板工作台\n\n自动换行测试 · 用同一套鼠标和键盘在多台设备间工作。这里重复一段中英文文本来验证超出一行时的逻辑行号 alignment of wrapped logical line and subsequent lines. 这是一个长句，使用相同的宽度和编辑控件测试，原有换行保持不变。\n\n- 把文件发送到附近设备\n- 在设备之间同步剪贴板\n\n`ArcRelay` 会保留原始记录。\n";
const IMAGE: &[u8] =
    include_bytes!("../../../frontend/src/assets/illustrations/gaze-calibration-monitor.png");

fn window(label: &str) -> State {
    let mut s = State {
        label: label.into(),
        ..State::default()
    };
    s.shown(Value::Null);
    s.reply(
        "settings".into(),
        Ok(json!({"theme":"light","language":"zhCn"})),
    );
    s
}

fn tray(hovering: bool) -> State {
    let mut state = window("tray-transfer");
    state.reply(
        "tray-network".into(),
        Ok(json!({
            "revision":0, "discoverable": true, "transfers": [],
            "peers":[
                {"id":"mac","name":"办公室 MacBook Pro","platform":"macOS","model":"MacBook Pro","paired":true,"automaticReceive":true},
                {"id":"phone","name":"我的 iPhone","platform":"iOS","model":"iPhone","paired":true,"automaticReceive":false}
            ]
        })),
    );
    let path = "/preview/设计稿.zip";
    let paths = if hovering { vec![] } else { vec![path] };
    state.reply(
        "tray-drop".into(),
        Ok(json!({"revision":1,"hovering":hovering,"paths":paths})),
    );
    if !hovering {
        state.reply(
            "tray-inspect:1:1".into(),
            Ok(json!([{
                "path":path,"canonicalPath":path,"name":"设计稿.zip","size":84 * 1024 * 1024,
                "modifiedAtMs":1,"kind":"archive","thumbnailDataUrl":null,"error":null
            }])),
        );
    }
    state
}

fn gaze_flow(stage: &str) -> Value {
    let transition = stage == "transition";
    json!({
        "sessionId":"reference-gaze",
        "sourceDeviceId":"reference-source",
        "targetDeviceId":"reference-target",
        "stage": if stage == "waiting" { "calibrating" } else { stage },
        "screenIndex": if transition || stage == "waiting" { 1 } else { 0 },
        "nextScreenIndex": transition.then_some(0),
        "screenName":"Studio Display",
        "nextScreenName": transition.then_some("Dell U2723QE"),
        "u":0.72,
        "v":0.36,
        "dwellProgress":0.68,
        "current":7,
        "total":15,
    })
}

#[test]
fn capture_auxiliary_reference_states() {
    use base64::Engine;
    let Some(output) = std::env::var_os("ARCRELAY_AUX_REFERENCE_DIR") else {
        return;
    };
    let output = std::path::PathBuf::from(output);
    let native = output.join("rune");
    std::fs::create_dir_all(&native).unwrap();
    let (width, height) = image::load_from_memory(IMAGE)
        .unwrap()
        .into_rgba8()
        .dimensions();
    let snapshots = [
        json!({"sourceId":100,"kind":"text","text":TEXT,"image":null,"width":null,"height":null,"plainCopy":false}),
        json!({"sourceId":101,"kind":"image","text":null,"image":format!("data:image/png;base64,{}", base64::engine::general_purpose::STANDARD.encode(IMAGE)),"width":width,"height":height,"plainCopy":false}),
    ];
    let scenes = [
        (
            "editor-text",
            "clipboard-editor-100",
            (1100, 760),
            "/clipboard-editor.html",
        ),
        (
            "editor-image",
            "clipboard-editor-101",
            (1100, 760),
            "/clipboard-editor.html",
        ),
        (
            "permission-missing",
            "permission-guide",
            (430, 800),
            "/permission-guide.html?preview=missing",
        ),
        (
            "permission-settings",
            "permission-guide",
            (430, 800),
            "/permission-guide.html?preview=settings",
        ),
        (
            "tray-hover",
            "tray-transfer",
            (440, 196),
            "/tray-transfer.html?state=hover",
        ),
        (
            "tray-choose",
            "tray-transfer",
            (440, 520),
            "/tray-transfer.html?state=choose",
        ),
        (
            "gaze-waiting",
            "gaze-calibration-0",
            (1180, 760),
            "/gaze-calibration.html?screen=0",
        ),
        (
            "gaze-calibrating",
            "gaze-calibration-0",
            (1180, 760),
            "/gaze-calibration.html?screen=0",
        ),
        (
            "gaze-paused",
            "gaze-calibration-0",
            (1180, 760),
            "/gaze-calibration.html?screen=0",
        ),
        (
            "gaze-transition",
            "gaze-calibration-0",
            (1180, 760),
            "/gaze-calibration.html?screen=0",
        ),
    ];
    let manifest = scenes
        .iter()
        .enumerate()
        .map(|(i, (id, _, (width, height), path))| {
            json!({"id":id,"width":width,"height":height,"path":path,"snapshot":snapshots.get(i),
            "gazeFlow":id.strip_prefix("gaze-").map(gaze_flow)})
        })
        .collect::<Vec<_>>();
    std::fs::write(
        output.join("scenes.json"),
        serde_json::to_vec(&manifest).unwrap(),
    )
    .unwrap();

    for (index, (id, label, (width, height), _)) in scenes.into_iter().enumerate() {
        let path = native.join(format!("{id}.png"));
        let mut args = vec![
            "--at".into(),
            "1.0".into(),
            "--snap".to_owned(),
            path.display().to_string(),
            "--tree".into(),
            native.join(format!("{id}.json")).display().to_string(),
            "--theme".into(),
            "light".into(),
            "--scale".into(),
            "2".into(),
        ];
        if id.starts_with("gaze-") {
            args.extend(["--prefer".into(), "reduce-motion".into()]);
        }
        let snapshot = snapshots.get(index).cloned();
        let windows = move |_: &[rune::Display]| {
            let mut s = if label == "tray-transfer" {
                tray(id == "tray-hover")
            } else {
                window(label)
            };
            if let Some(snapshot) = &snapshot {
                s.reply("editor-snapshot".into(), Ok(snapshot.clone()));
            }
            if let Some(stage) = id.strip_prefix("gaze-") {
                s.event("gaze-calibration-flow", gaze_flow(stage));
            }
            if label == "permission-guide" {
                s.reply(
                    "permission-bundle".into(),
                    Ok(json!("/Applications/ArcRelay.app")),
                );
                s.reply("permission-refresh".into(), Ok(json!("Denied")));
                if id == "permission-settings" {
                    s.permission.open_settings_for_capture(&s.host);
                }
            }
            let spec = AppSpec::new(label, (width as f32, height as f32), State::default, view)
                .with_state(s);
            vec![AnyWindowSpec::from(WindowSpec::from_app(label, spec))]
        };
        rune::try_run_windows_with_args(rune::RunOptions::default(), args, windows).unwrap();
        assert!(path.is_file(), "{id} did not render");
    }
}
