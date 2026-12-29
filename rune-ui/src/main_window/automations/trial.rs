use super::*;
use std::collections::BTreeSet;

const TRIAL: &str = "automation-trial";

impl State {
    pub(super) fn begin_trial(&mut self, index: Option<usize>, from_editor: bool) {
        if flag(self.datum(TRIAL), "submitting") {
            return;
        }
        let draft = self.automation_draft.clone();
        self.sync_automation();
        let mut definition = std::mem::replace(&mut self.automation_draft, draft);
        let steps = list(&definition["steps"]);
        if steps.is_empty() || index.is_some_and(|index| index >= steps.len()) {
            self.feedback(self.tr("尚未添加动作"), true);
            return;
        }
        if let Some(index) = index {
            definition["steps"] = json!([steps[index]]);
        }
        self.store(
            TRIAL,
            json!({
                "definition":definition,
                "fromEditor":from_editor,
                "index":index,
                "sampleId":null,
                "submitting":false,
                "error":null,
                "showSamples":false
            }),
        );
        self.modal = TRIAL;
    }

    pub(in crate::main_window) fn cancel_trial(&mut self) {
        let trial = self.datum(TRIAL);
        if flag(trial, "submitting") {
            return;
        }
        self.modal = if flag(trial, "fromEditor") {
            "automation-editor"
        } else {
            ""
        };
        self.complete_trial();
    }

    pub(in crate::main_window) fn complete_trial(&mut self) {
        self.data.remove(TRIAL);
    }

    pub(in crate::main_window) fn fail_trial(&mut self, error: String) {
        if let Some(trial) = self.data.get_mut(TRIAL) {
            trial["submitting"] = Value::Bool(false);
            trial["error"] = json!(error);
        }
    }

    fn select_trial_sample(&mut self, id: &str) {
        let trial = self.datum(TRIAL);
        if flag(trial, "submitting") {
            return;
        }
        if let Some(trial) = self.data.get_mut(TRIAL) {
            trial["sampleId"] = json!(id);
            trial["showSamples"] = Value::Bool(false);
            trial["error"] = Value::Null;
        }
    }

    fn run_trial(&mut self) {
        let trial = self.datum(TRIAL);
        if self.modal != TRIAL || flag(trial, "submitting") {
            return;
        }
        let definition = &trial["definition"];
        let required = referenced_variables(definition);
        let event = if required.is_empty() {
            Value::Null
        } else {
            let Some(activity) = trial_samples(self, definition, &required)
                .find(|activity| activity["id"] == trial["sampleId"])
            else {
                self.fail_trial(
                    self.tr("需要真实事件样本，请先触发一次再测试；不会使用虚构变量。"),
                );
                return;
            };
            let mut event = activity["event"].clone();
            event["id"] = json!(uuid::Uuid::new_v4().to_string());
            event
        };
        let tag = if flag(trial, "fromEditor") {
            "automation-run-editor"
        } else {
            "automation-run"
        };
        let args = json!({"definition":definition,"event":event});
        if let Some(trial) = self.data.get_mut(TRIAL) {
            trial["submitting"] = Value::Bool(true);
            trial["error"] = Value::Null;
        }
        self.call(tag, "test_automation", args);
    }
}

fn referenced_variables(definition: &Value) -> BTreeSet<&str> {
    let mut keys = BTreeSet::new();
    for step in list(&definition["steps"]) {
        let fields: &[&str] = match str_at(step, "type") {
            "shell" => &["script"],
            "notification" => &["title", "body"],
            _ => &[],
        };
        for field in fields {
            let mut remaining = str_at(step, field);
            while let Some((_, tail)) = remaining.split_once("{{") {
                let Some((key, rest)) = tail.split_once("}}") else {
                    break;
                };
                let key = key.trim();
                if !key.is_empty()
                    && key
                        .bytes()
                        .all(|byte| byte.is_ascii_alphanumeric() || matches!(byte, b'.' | b'_'))
                {
                    keys.insert(key);
                }
                remaining = rest;
            }
        }
    }
    keys
}

fn trigger_event_kind(trigger: &Value) -> Option<String> {
    let kind = str_at(trigger, "type");
    match kind {
        "application" | "system" => Some(format!("{kind}.{}", str_at(trigger, "event"))),
        "device" => trigger["connected"].as_bool().map(|connected| {
            if connected {
                "device.connected"
            } else {
                "device.disconnected"
            }
            .into()
        }),
        "transfer" => trigger["received"].as_bool().map(|received| {
            if received {
                "transfer.received"
            } else {
                "transfer.sent"
            }
            .into()
        }),
        "bluetooth" => Some("bluetooth.far".into()),
        "presence" => Some(format!("presence.{}", str_at(trigger, "state"))),
        "schedule" | "hotkey" => Some(kind.to_owned()),
        _ => None,
    }
}

fn trial_samples<'a>(
    s: &'a State,
    definition: &'a Value,
    required: &'a BTreeSet<&'a str>,
) -> impl Iterator<Item = &'a Value> {
    let trigger = &definition["trigger"];
    let kind = trigger_event_kind(trigger);
    list(s.datum("activities")).iter().filter(move |activity| {
        let event = &activity["event"];
        !str_at(activity, "id").is_empty()
            && kind.as_deref().is_some_and(|kind| event["kind"] == kind)
            && !str_at(event, "id").is_empty()
            && event["originAutomationId"].is_null()
            && chrono::DateTime::parse_from_rfc3339(str_at(event, "occurredAt")).is_ok()
            && required
                .iter()
                .all(|key| event["variables"][key].is_string())
            && sample_matches_trigger(trigger, activity)
    })
}

fn sample_matches_trigger(trigger: &Value, activity: &Value) -> bool {
    let variables = &activity["event"]["variables"];
    let matches_device = || {
        let allowed = list(&trigger["deviceIds"]);
        allowed.is_empty()
            || allowed
                .iter()
                .any(|device| device == &variables["event.device.id"])
    };
    match str_at(trigger, "type") {
        "application" => list(&trigger["apps"]).iter().any(|app| {
            let id = str_at(app, "id");
            !id.is_empty() && variables["event.app.id"] == id
        }),
        "device" => matches_device(),
        "transfer" => {
            let allowed = list(&trigger["fileKinds"]);
            matches_device()
                && (allowed.is_empty()
                    || str_at(variables, "event.file.kinds")
                        .split(',')
                        .any(|kind| allowed.iter().any(|allowed| allowed == kind)))
        }
        "bluetooth" => {
            let id = str_at(&trigger["config"], "deviceId");
            !id.is_empty() && variables["event.bluetooth.deviceId"] == id
        }
        "hotkey" => variables["event.shortcut"] == trigger["shortcut"],
        _ => true,
    }
}

fn sample_label(activity: &Value) -> String {
    let occurred = str_at(&activity["event"], "occurredAt");
    let when = chrono::DateTime::parse_from_rfc3339(occurred)
        .map(|date| {
            date.with_timezone(&chrono::Local)
                .format("%m/%d %H:%M")
                .to_string()
        })
        .unwrap_or_else(|_| occurred.to_owned());
    let name = str_at(&activity["definition"], "name");
    if name.is_empty() {
        when
    } else {
        format!("{when} · {name}")
    }
}

pub(super) fn dialog(s: &State, t: Theme) -> El {
    let trial = s.datum(TRIAL);
    let definition = &trial["definition"];
    let required = referenced_variables(definition);
    let samples = trial_samples(s, definition, &required).collect::<Vec<_>>();
    let selected = samples
        .iter()
        .copied()
        .find(|sample| sample["id"] == trial["sampleId"]);
    let submitting = flag(trial, "submitting");
    let scope = trial["index"].as_u64().map_or_else(
        || s.tr("全部动作"),
        |index| {
            s.tr("第 {index} 个动作")
                .replace("{index}", &(index + 1).to_string())
        },
    );
    let prefix = s.tr("测试会实际执行当前未保存的");
    let space = if prefix.is_ascii() { " " } else { "" };
    let notice = format!(
        "{prefix}{space}{scope}{}",
        s.tr("。不等待触发、不检查附加条件，也不会保存或启用自动化。")
    );
    let mut content = col()
        .gap(14.0)
        .child(
            row()
                .px(12.0)
                .py(11.0)
                .gap(8.0)
                .radius(8.0)
                .fill(t.accent_soft)
                .child(icon("WarningCircle", 20.0, t.accent, false))
                .child(copy(t, notice).grow(1.0).min_w(0.0)),
        )
        .child(copy(
            t,
            s.tr("危险动作仍会要求确认。已完成的动作无法通过“停止”撤销。"),
        ));
    if required.is_empty() {
        content = content.child(
            row()
                .gap(7.0)
                .center_y()
                .child(icon("Info", 18.0, t.secondary, false))
                .child(copy(t, s.tr("本次动作不需要事件变量。"))),
        );
    } else {
        content = content.child(strong(t, s.tr("真实事件样本"))).child(
            button_icon(
                t,
                selected.map_or_else(|| s.tr("选择一条历史触发事件"), sample_label),
                Button::Secondary,
                "CaretDown",
                |s| {
                    let trial = s.data.get_mut(TRIAL).expect("open trial");
                    trial["showSamples"] = json!(!flag(trial, "showSamples"));
                },
            )
            .disabled(submitting || samples.is_empty()),
        );
        if samples.is_empty() {
            content = content.child(
                label_text(
                    s.tr("需要真实事件样本，请先触发一次再测试；不会使用虚构变量。"),
                    13.0,
                    500.0,
                    t.danger,
                )
                .wrap(),
            );
        } else if flag(trial, "showSamples") {
            content = content.child(
                scroller(col().w_full().children(samples.iter().map(|&sample| {
                    let id = id(sample);
                    segment(
                        t,
                        sample_label(sample),
                        sample["id"] == trial["sampleId"],
                        move |s| {
                            s.select_trial_sample(&id);
                        },
                    )
                    .disabled(submitting)
                })))
                .max_h(172.0)
                .border(1.0, t.strong_border)
                .radius(8.0),
            );
        }
        if let Some(sample) = selected {
            let variables =
                serde_json::to_string_pretty(&sample["event"]["variables"]).unwrap_or_default();
            content = content
                .child(strong(t, s.tr("本次使用的事件变量")))
                .child(card(t).padding(10.0).child(copy(t, variables).wrap()));
        }
    }
    let error = str_at(trial, "error");
    if !error.is_empty() {
        content = content.child(
            label_text(error, 13.0, 500.0, t.danger)
                .wrap()
                .role("alert"),
        );
    }
    let start = button_icon(
        t,
        s.tr(if submitting {
            "正在提交…"
        } else {
            "开始测试"
        }),
        Button::Primary,
        "Play",
        State::run_trial,
    )
    .disabled(submitting || (!required.is_empty() && selected.is_none()));
    modal(
        t,
        s.tr("测试这些动作？"),
        content.child(
            row()
                .gap(8.0)
                .justify_end()
                .child(
                    button(t, s.tr("返回编辑"), Button::Secondary, State::cancel_trial)
                        .disabled(submitting),
                )
                .child(start),
        ),
        State::cancel_trial,
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::protocol::Request;

    fn definition() -> Value {
        json!({
            "id":"draft","name":"Before","revision":3,"enabled":false,
            "trigger":{"type":"transfer","received":true,"deviceIds":["phone"],"fileKinds":["pdf"]},
            "conditions":[{"type":"session","locked":false}],
            "steps":[
                {"type":"notification","title":"Old","body":"{{ event.device.name }}","sendToConnectedDevices":false},
                {"type":"notification","title":"Folder","body":"{{ event.file.directory }}","sendToConnectedDevices":false}
            ]
        })
    }

    fn activity(id: &str, kind: &str, peer: &str, file_kind: &str, folder: bool) -> Value {
        let mut variables = json!({
            "event.device.id":peer,"event.device.name":"Phone","event.file.kinds":file_kind
        });
        if folder {
            variables["event.file.directory"] = json!("/Downloads");
        }
        json!({
            "id":id,
            "definition":{"name":"Previous history"},
            "event":{
                "id":format!("{id}-event"),"kind":kind,"occurredAt":"2026-04-29T10:00:00Z",
                "variables":variables,"originAutomationId":null
            }
        })
    }

    #[test]
    fn single_step_uses_only_matching_real_samples_and_preserves_the_editor() {
        let (tx, rx) = std::sync::mpsc::channel::<Request>();
        let mut s = State {
            host: Host {
                label: "main".into(),
                requests: Some(tx),
                ..Default::default()
            },
            ..Default::default()
        };
        let draft = definition();
        s.edit_automation(draft.clone());
        s.field("automation-name", "Edited");
        s.field(&step_key(0, "title"), "Edited notification");
        let first = activity("first", "transfer.received", "phone", "image,pdf", false);
        let complete = activity("complete", "transfer.received", "phone", "pdf", true);
        let mut chained = first.clone();
        chained["id"] = json!("chained");
        chained["event"]["originAutomationId"] = json!("other-rule");
        s.store(
            "activities",
            json!([
                activity("wrong-kind", "transfer.sent", "phone", "pdf", true),
                activity("wrong-peer", "transfer.received", "other", "pdf", true),
                activity("wrong-file", "transfer.received", "phone", "image", true),
                chained,
                first,
                complete
            ]),
        );
        let _ = rx.try_iter().count();
        s.begin_trial(Some(0), true);
        assert_eq!(s.automation_draft, draft);
        let trial = &s.datum(TRIAL)["definition"];
        assert_eq!(trial["steps"][0]["title"], "Edited notification");
        let keys = referenced_variables(trial);
        assert_eq!(keys, BTreeSet::from(["event.device.name"]));
        assert_eq!(
            trial_samples(&s, trial, &keys)
                .map(|sample| str_at(sample, "id"))
                .collect::<Vec<_>>(),
            ["first", "complete"]
        );
        s.run_trial();
        assert!(rx.try_recv().is_err());
        assert!(!str_at(s.datum(TRIAL), "error").is_empty());
        s.select_trial_sample("first");
        s.run_trial();
        let Request::Call {
            tag, command, args, ..
        } = rx.try_recv().unwrap()
        else {
            panic!("expected trial invocation");
        };
        assert_eq!(tag, "automation-run-editor");
        assert_eq!(command, "test_automation");
        assert_eq!(args["definition"]["name"], "Edited");
        assert_eq!(list(&args["definition"]["steps"]).len(), 1);
        assert_eq!(args["definition"]["conditions"], draft["conditions"]);
        assert_eq!(args["event"]["variables"], first["event"]["variables"]);
        let id = str_at(&args["event"], "id");
        assert_ne!(id, "first-event");
        assert!(uuid::Uuid::parse_str(id).is_ok());
        s.run_trial();
        assert!(rx.try_recv().is_err());
        s.cancel_trial();
        assert_eq!(s.modal, TRIAL);
        s.fail_trial("temporarily unavailable".into());
        s.cancel_trial();
        assert_eq!(s.modal, "automation-editor");
        assert_eq!(s.automation_draft, draft);
        assert_eq!(s.field_text("automation-name"), "Edited");
        s.begin_trial(None, true);
        let trial = &s.datum(TRIAL)["definition"];
        let keys = referenced_variables(trial);
        assert_eq!(
            trial_samples(&s, trial, &keys)
                .map(|sample| str_at(sample, "id"))
                .collect::<Vec<_>>(),
            ["complete"]
        );
    }

    #[test]
    fn clicking_real_sample_and_start_uses_the_confirmation_dialog() {
        let (tx, rx) = std::sync::mpsc::channel::<Request>();
        let mut s = State {
            page: Page::Automations,
            host: Host {
                label: "main".into(),
                requests: Some(tx),
                ..Default::default()
            },
            ..Default::default()
        };
        s.store("settings", json!({"language":"zhCn","theme":"light"}));
        s.edit_automation(definition());
        let sample = activity("real", "transfer.received", "phone", "pdf", true);
        let name = sample_label(&sample);
        s.store("activities", json!([sample]));
        s.begin_trial(None, true);
        let mut rt = rune::Runtime::new(
            s,
            crate::main_window::view,
            (1180.0, 760.0),
            rune::Env {
                scale: 1.0,
                system_dark: false,
            },
        );
        rt.frame(0.0);
        assert!(rt.find_by_role("dialog", "测试这些动作？").is_ok());
        let _ = rt.try_click_by_role("button", "开始测试");
        assert!(rx.try_recv().is_err());
        rt.click_by_role("button", "选择一条历史触发事件");
        rt.click_by_role("button", &name);
        rt.click_by_role("button", "开始测试");
        let Request::Call { command, args, .. } = rx.try_recv().unwrap() else {
            panic!("expected trial invocation")
        };
        assert_eq!(command, "test_automation");
        assert_eq!(
            args["event"]["variables"]["event.file.directory"],
            "/Downloads"
        );
        assert_eq!(list(&args["definition"]["steps"]).len(), 2);
    }

    #[test]
    fn a_variable_free_trial_submits_without_an_event_or_a_save() {
        let (tx, rx) = std::sync::mpsc::channel::<Request>();
        let mut s = State {
            host: Host {
                label: "main".into(),
                requests: Some(tx),
                ..Default::default()
            },
            ..Default::default()
        };
        let mut draft = definition();
        draft["steps"] = json!([{"type":"delay","durationSeconds":1}]);
        s.edit_automation(draft.clone());
        let _ = rx.try_iter().count();
        s.begin_trial(None, false);
        assert!(rx.try_recv().is_err());
        s.run_trial();
        let Request::Call {
            tag, command, args, ..
        } = rx.try_recv().unwrap()
        else {
            panic!("expected trial invocation");
        };
        assert_eq!(tag, "automation-run");
        assert_eq!(command, "test_automation");
        assert_eq!(args["event"], Value::Null);
        assert_eq!(args["definition"], draft);
        assert!(rx.try_recv().is_err());
    }
}
