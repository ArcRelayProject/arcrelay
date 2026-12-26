use super::*;

mod dashboard;
mod description;
pub(super) mod history;
mod trial;
use description::*;

const TRIGGERS: [(&str, &str); 9] = [
    ("manual", "手动运行"),
    ("schedule", "定时"),
    ("application", "应用"),
    ("system", "系统"),
    ("device", "设备"),
    ("transfer", "文件传输"),
    ("hotkey", "快捷键"),
    ("presence", "在场检测"),
    ("bluetooth", "蓝牙"),
];

fn local_timezone() -> String {
    std::env::var("TZ")
        .ok()
        .filter(|value| !value.is_empty())
        .or_else(|| {
            let path = std::fs::read_link("/etc/localtime").ok()?;
            let (_, name) = path.to_str()?.split_once("zoneinfo/")?;
            Some(name.to_owned())
        })
        .unwrap_or_else(|| "UTC".to_owned())
}

fn trigger_default(kind: &str) -> Value {
    match kind {
        "schedule" => {
            json!({"type":kind,"time":"09:00","weekdays":[1,2,3,4,5],"timezone":local_timezone(),"catchUp":false})
        }
        "application" => json!({"type":kind,"event":"foreground","apps":[]}),
        "system" => json!({"type":kind,"event":"unlocked"}),
        "device" => json!({"type":kind,"connected":true,"deviceIds":[]}),
        "transfer" => json!({"type":kind,"received":true,"deviceIds":[],"fileKinds":[]}),
        "hotkey" => json!({"type":kind,"shortcut":""}),
        "presence" => json!({"type":kind,"state":"ownerPresent"}),
        "bluetooth" => {
            json!({"type":kind,"config":{"deviceId":"","deviceName":"","calibration":null,"durationSeconds":10,"signalLossSeconds":null}})
        }
        _ => json!({"type":"manual"}),
    }
}

impl State {
    pub(crate) fn open_history(&mut self, automation: &str, activity: &str) {
        self.data.remove("automation-menu");
        self.field("automation-history-search", "");
        self.selected_activity = activity.to_owned();
        self.dialog_value =
            json!({"automationsPage":"activity","automationId":automation,"status":"all"});
        self.refresh_automations();
    }

    fn toggle_automation(&mut self, rule: &Value) {
        if !self.datum("automation-pending").is_null() {
            return;
        }
        let mut candidate = rule.clone();
        let enabled = !flag(rule, "enabled");
        candidate["enabled"] = json!(enabled);
        self.store("automation-pending", candidate.clone());
        if enabled {
            self.call(
                "automation-change:toggle",
                "check_automation",
                json!({"definition":candidate}),
            );
        } else {
            self.call(
                "automation-change:done",
                "set_automation_enabled",
                json!({"automationId":rule["id"],"enabled":false}),
            );
        }
    }

    fn save_automation(&mut self, enabled: bool) {
        if !self.datum("automation-pending").is_null() {
            return;
        }
        let mut candidate = self.automation_draft.clone();
        candidate["enabled"] = json!(enabled);
        self.store("automation-pending", candidate.clone());
        if enabled {
            self.call(
                "automation-change:save",
                "check_automation",
                json!({"definition":candidate}),
            );
        } else {
            self.call(
                "automation-change:saved",
                "save_automation",
                json!({"definition":candidate}),
            );
        }
    }

    pub(super) fn automation_change_reply(&mut self, tag: &str, result: Result<Value, String>) {
        let Some(candidate) = self.data.remove("automation-pending") else {
            return;
        };
        let response = match result {
            Ok(v) => v,
            Err(e) => {
                self.feedback(e, true);
                return;
            }
        };
        let on_screen = self.page == Page::Automations && self.open;
        let mut current = self.automation_draft.clone();
        if current.is_object() {
            current["enabled"] = candidate["enabled"].clone();
        }
        let same_draft = self.modal == "automation-check" && current == candidate;
        match tag {
            "automation-change:done" | "automation-change:saved" => {
                if tag == "automation-change:saved" && same_draft {
                    self.modal = "";
                    self.selected_automation = id(&candidate);
                }
                self.refresh_automations();
            }
            "automation-change:toggle" | "automation-change:save" => {
                let toggle = tag == "automation-change:toggle";
                if !on_screen || (!toggle && !same_draft) {
                    return;
                }
                if toggle
                    && !list(self.datum("automations")).iter().any(|r| {
                        r["id"] == candidate["id"]
                            && r["revision"] == candidate["revision"]
                            && !flag(r, "enabled")
                    })
                {
                    return;
                }
                if !response.as_array().is_some_and(Vec::is_empty) {
                    if toggle && !self.modal.is_empty() {
                        self.feedback(self.tr("需要处理"), true);
                        return;
                    }
                    self.edit_automation(candidate);
                    self.store("automation-issues", response);
                    self.modal = "automation-check";
                    return;
                }
                self.store("automation-pending", candidate.clone());
                if toggle {
                    self.call(
                        "automation-change:done",
                        "set_automation_enabled",
                        json!({"automationId":candidate["id"],"enabled":true}),
                    );
                } else {
                    self.call(
                        "automation-change:saved",
                        "save_automation",
                        json!({"definition":candidate}),
                    );
                }
            }
            _ => {}
        }
    }

    pub(super) fn refresh_automations(&self) {
        self.call("automations", "list_automations", Value::Null);
        self.call(
            "activities",
            "list_automation_activities",
            json!({"automationId":null,"limit":100}),
        );
        self.retrieve("automation_capabilities");
    }

    pub(super) fn check_loaded_automations(&self) {
        let definitions = self.datum("automations");
        let capabilities = self.datum("automation_capabilities");
        if definitions.is_array() && capabilities.is_array() && !list(definitions).is_empty() {
            self.call(
                "automation-list-issues",
                "check_automations",
                json!({"definitions":definitions,"capabilities":capabilities}),
            );
        }
    }

    fn template_action(&mut self, name: &str, action_type: Value) -> Value {
        if let Some(existing) = self
            .actions
            .iter()
            .find(|action| action["action_type"] == action_type)
        {
            return json!({"type":"quickAction","actionId":id(existing)});
        }
        let id = uuid::Uuid::new_v4().to_string();
        let action = json!({"id":id,"revision":0,"name":name,"icon_id":"zap","icon_svg":"","color":"#5b5ff0","group":"",
            "sort_order":self.actions.len(),"source_preset_id":null,"confirm_before_run":false,"global_shortcut":null,"action_type":action_type});
        self.call(
            "automation-template-action",
            "save_action",
            json!({"action":action}),
        );
        json!({"type":"quickAction","actionId":id})
    }

    pub(super) fn fill_meeting_apps(&mut self) {
        if self.modal != "automation-editor"
            || self.datum("meeting-discovery").is_null()
            || *self.datum("meeting-discovery") != self.automation_draft["id"]
            || self.automation_draft["trigger"]["type"] != "application"
            || !list(&self.automation_draft["trigger"]["apps"]).is_empty()
        {
            return;
        }
        let apps = list(self.datum("installed-apps"))
            .iter()
            .filter(|app| {
                let label = str_at(app, "name").to_lowercase();
                [
                    "zoom",
                    "teams",
                    "腾讯会议",
                    "tencent meeting",
                    "wemeet",
                    "飞书",
                    "feishu",
                    "lark",
                ]
                .iter()
                .any(|needle| label.contains(needle))
            })
            .map(app_identity)
            .collect::<Vec<_>>();

        if !apps.is_empty() {
            self.data.remove("meeting-discovery");
            self.automation_draft["trigger"]["apps"] = json!(apps);
        }
    }

    fn use_template(&mut self, template: &str) {
        let (trigger, name) = match template {
            "meeting" => ("application", "会议模式"),
            "meeting-end" => ("application", "离开会议"),
            "workday" => ("schedule", "工作日开工"),
            "leaving" => ("bluetooth", "离开锁屏"),
            "quiet" => ("system", "锁屏安静模式"),
            _ => ("transfer", "收到文件"),
        };
        self.new_automation(trigger, &self.tr(name));
        match template {
            "meeting" | "meeting-end" => {
                // Discovery can complete after the user has selected another rule.
                self.store("meeting-discovery", self.automation_draft["id"].clone());
                self.fill_meeting_apps();
                let first = template == "meeting";

                if first {
                    let pause = self
                        .template_action("暂停音乐", json!({"type":"Media","operation":"pause"}));
                    self.add_step(pause);
                } else {
                    self.automation_draft["trigger"]["event"] = json!("exited");
                }
                self.add_step(json!({"type":"quickAction","actionId":if first{"builtin-automation-privacy-on"}else{"builtin-automation-privacy-off"}}));
            }
            "workday" => {
                self.field("automation-workday-project", "");
                self.field("automation-workday-app", "");
                self.field("automation-workday-action", "");
                self.call(
                    "installed-apps",
                    "list_installed_apps",
                    json!({"refresh":false}),
                );
                self.modal = "automation-workday";
            }
            "leaving" => {
                self.automation_draft["trigger"]["config"]["durationSeconds"] = json!(15);
                self.field("automation-bluetooth-seconds", "15");
                let lock = self.template_action(
                    "锁定电脑",
                    json!({"type":"System","operation":"lock_screen"}),
                );
                self.add_step(lock);
            }
            "quiet" => {
                self.automation_draft["trigger"]["event"] = json!("locked");
                let pause =
                    self.template_action("暂停音乐", json!({"type":"Media","operation":"pause"}));
                self.add_step(pause);
                let mute = self
                    .template_action("麦克风静音", json!({"type":"SetMicrophone","active":false}));
                self.add_step(mute);
            }
            _ => {
                self.add_step(json!({"type":"notification","title":"收到文件",
                    "body":"来自 {{ event.device.name }} 的 {{ event.file.count }} 个文件已保存到 {{ event.file.directory }}","sendToConnectedDevices":false}));
                let script = if cfg!(target_os = "windows") {
                    "Invoke-Item -LiteralPath \"{{ event.file.directory }}\""
                } else if cfg!(target_os = "macos") {
                    "open -- \"{{ event.file.directory }}\""
                } else {
                    "xdg-open \"{{ event.file.directory }}\""
                };
                self.add_step(json!({"type":"shell","shell":"system","script":script,"workingDirectory":null,"timeoutSeconds":30}));
            }
        }
    }

    fn apply_workday(&mut self) {
        let action = self.field_text("automation-workday-action").to_owned();
        let directory = self.field_text("automation-workday-project").to_owned();
        let path = self.field_text("automation-workday-app").to_owned();
        let name = list(self.datum("installed-apps"))
            .iter()
            .find(|app| app["path"] == path)
            .map_or("", |app| str_at(app, "name"))
            .to_owned();
        if action.is_empty() || directory.is_empty() || path.is_empty() {
            return;
        }
        let launch = self.template_action(
            "打开编辑器",
            json!({"type":"LaunchApp","app_name":name,"app_path":path}),
        );
        self.add_step(launch);
        let folder = self.template_action(
            "打开项目文件夹",
            json!({"type":"OpenPath","path":directory}),
        );
        self.add_step(folder);
        self.add_step(json!({"type":"quickAction","actionId":action}));
        self.modal = "automation-editor";
    }

    fn new_automation(&mut self, kind: &str, name: &str) {
        let now = chrono::Utc::now().to_rfc3339();
        self.edit_automation(json!({"id":uuid::Uuid::new_v4().to_string(),"revision":0,
            "createdAt":now,"updatedAt":now,"legacyId":null,"trigger":trigger_default(kind),
            "name":name,"conditions":[],"steps":[],"enabled":true,"runMode":"automatic"}));
    }

    fn edit_automation(&mut self, definition: Value) {
        self.data.remove("meeting-discovery");
        self.field("automation-name", str_at(&definition, "name"));
        self.automation_draft = definition;
        self.prepare_trigger_fields();
        self.prepare_step_fields();
        self.modal = "automation-editor";
    }

    fn update_trigger_type(&mut self, kind: &str) {
        self.sync_automation();
        self.data.remove("meeting-discovery");
        self.automation_draft["trigger"] = trigger_default(kind);
        self.prepare_trigger_fields();
    }

    fn prepare_trigger_fields(&mut self) {
        let trigger = self.automation_draft["trigger"].clone();
        for (field, key) in [
            ("automation-time", "time"),
            ("automation-timezone", "timezone"),
            ("automation-shortcut", "shortcut"),
        ] {
            self.field(field, str_at(&trigger, key));
        }
        self.field(
            "automation-bluetooth-seconds",
            num(&trigger["config"], "durationSeconds").to_string(),
        );
        self.field(
            "automation-bluetooth-loss",
            trigger["config"]["signalLossSeconds"]
                .as_u64()
                .map_or(String::new(), |n| n.to_string()),
        );
        match str_at(&trigger, "type") {
            "application" => self.call(
                "installed-apps",
                "list_installed_apps",
                json!({"refresh":false}),
            ),
            "bluetooth" => self.call(
                "bluetooth",
                "bluetooth_snapshot",
                json!({"pausedAutomationId":null}),
            ),
            _ => {}
        }
    }

    fn prepare_step_fields(&mut self) {
        let steps = list(&self.automation_draft["steps"]).to_vec();
        for (index, step) in steps.iter().enumerate() {
            for key in [
                "script",
                "workingDirectory",
                "title",
                "body",
                "durationSeconds",
                "timeoutSeconds",
            ] {
                let value = if step[key].is_null() {
                    String::new()
                } else {
                    compact(&step[key])
                };
                self.field(&step_key(index, key), value);
            }
        }
        let conditions = list(&self.automation_draft["conditions"]).to_vec();
        for (index, condition) in conditions.iter().enumerate() {
            for key in ["start", "end", "timezone"] {
                self.field(&condition_key(index, key), str_at(condition, key));
            }
        }
    }

    fn sync_automation(&mut self) {
        let mut draft = self.automation_draft.clone();
        let name = self.field_text("automation-name").trim();
        draft["name"] = if name.is_empty() {
            Value::Null
        } else {
            json!(name)
        };
        let trigger = &mut draft["trigger"];
        match str_at(trigger, "type") {
            "hotkey" => trigger["shortcut"] = json!(self.field_text("automation-shortcut").trim()),
            "schedule" => {
                trigger["time"] = json!(self.field_text("automation-time").trim());
                trigger["timezone"] = json!(self.field_text("automation-timezone").trim());
            }
            "bluetooth" => {
                trigger["config"]["durationSeconds"] = json!(
                    self.field_text("automation-bluetooth-seconds")
                        .parse::<u32>()
                        .unwrap_or(10)
                );
                trigger["config"]["signalLossSeconds"] = json!(
                    self.field_text("automation-bluetooth-loss")
                        .parse::<u32>()
                        .ok()
                );
            }
            _ => {}
        }
        if let Some(steps) = draft["steps"].as_array_mut() {
            for (index, step) in steps.iter_mut().enumerate() {
                let data = |key| self.field_text(&step_key(index, key));
                match str_at(step, "type") {
                    "shell" => {
                        step["script"] = json!(data("script"));
                        let cwd = data("workingDirectory").trim();
                        step["workingDirectory"] = if cwd.is_empty() {
                            Value::Null
                        } else {
                            json!(cwd)
                        };
                        step["timeoutSeconds"] =
                            json!(data("timeoutSeconds").parse::<u32>().unwrap_or(30));
                    }
                    "delay" => {
                        step["durationSeconds"] =
                            json!(data("durationSeconds").parse::<u32>().unwrap_or(1))
                    }
                    "notification" => {
                        step["title"] = json!(data("title"));
                        step["body"] = json!(data("body"));
                    }
                    _ => {}
                }
            }
        }
        if let Some(conditions) = draft["conditions"].as_array_mut() {
            for (index, condition) in conditions.iter_mut().enumerate() {
                if condition["type"] == "timeRange" {
                    for key in ["start", "end", "timezone"] {
                        condition[key] = json!(self.field_text(&condition_key(index, key)).trim());
                    }
                }
            }
        }
        if name.is_empty() {
            draft["name"] = json!(generated_name(self, &draft));
        }
        self.automation_draft = draft;
    }

    fn alter_step(&mut self, index: usize, offset: isize) {
        self.sync_automation();
        if let Some(steps) = self.automation_draft["steps"].as_array_mut() {
            if offset == 0 && index < steps.len() {
                steps.remove(index);
            } else if let Some(target) = index
                .checked_add_signed(offset)
                .filter(|&target| target < steps.len())
            {
                steps.swap(index, target);
            }
        }
        self.prepare_step_fields();
    }

    fn add_step(&mut self, step: Value) {
        self.sync_automation();
        if let Some(steps) = self.automation_draft["steps"].as_array_mut() {
            steps.push(step);
        }
        self.prepare_step_fields();
    }

    fn add_condition(&mut self, condition: Value) {
        self.sync_automation();
        if let Some(conditions) = self.automation_draft["conditions"].as_array_mut() {
            conditions.push(condition);
        }
        self.prepare_step_fields();
    }

    fn check_automation(&mut self) {
        self.sync_automation();
        self.automation_draft["enabled"] = json!(true);
        self.data.remove("automation-issues");
        self.modal = "automation-check";
        let tag = format!("automation-preflight:{}", uuid::Uuid::new_v4());
        self.store("automation-preflight", json!(tag));
        self.call(
            tag,
            "check_automation",
            json!({"definition":self.automation_draft}),
        );
    }

    pub(super) fn bluetooth_calibration(&mut self, result: Value) {
        let near = self.datum("automation-near").as_i64();
        let config = &mut self.automation_draft["trigger"]["config"];
        if config.is_object() && config["deviceId"] == result["deviceId"] {
            let Some(rssi) = result["rssi"].as_i64() else {
                return;
            };
            config["calibration"] = if let Some(near) = near {
                if near > rssi {
                    json!({"nearRssi":near,"farRssi":rssi})
                } else {
                    self.feedback(self.tr("远处信号必须弱于近处信号"), true);
                    return;
                }
            } else {
                self.store("automation-near", json!(rssi));
                return;
            };
            self.data.remove("automation-near");
        }
    }
}

fn step_key(index: usize, key: &str) -> String {
    format!("step-{index}-{key}")
}
fn condition_key(index: usize, key: &str) -> String {
    format!("condition-{index}-{key}")
}

fn keyed_field(s: &State, t: Theme, key: String, label: String, multi: bool) -> El {
    let empty = TextEdit::new("");
    let edit = s.fields.get(&key).unwrap_or(&empty);
    let base = rune::text_input(edit, rune::tok::TextStyle::new(13.0, 440.0))
        .key(key.clone())
        .label(label.clone())
        .placeholder(label, t.muted)
        .color(t.text)
        .min_w(0.0)
        .px(10.0)
        .radius(8.0)
        .fill(t.surface)
        .border(1.0, t.strong_border)
        .on_edit(rune::edit_access(move |s: &mut State| {
            s.fields
                .entry(key.clone())
                .or_insert_with(|| TextEdit::new(""))
        }));
    if multi {
        base.h(76.0).py(6.0).wrap()
    } else {
        base.h(36.0).single_line()
    }
}

pub(super) fn view(s: &State, t: Theme) -> El {
    let source = list(s.datum("automations"));
    if s.dialog_value["automationsPage"] == "activity" && s.modal.is_empty() {
        return history::activities(s, t);
    }
    let awaiting = list(s.datum("activities"))
        .iter()
        .filter(|a| a["status"] == "awaitingConfirmation")
        .count();
    let mut activity = button_icon(
        t,
        s.tr("活动记录"),
        Button::Secondary,
        "ClockCounterClockwise",
        |s| s.open_history("", ""),
    )
    .h(44.0)
    .px(16.0);
    if awaiting > 0 {
        activity = activity.child(chip(t, awaiting.to_string()));
    }
    let controls = row().gap(12.0).child(activity).child(
        button_icon(t, s.tr("新建自动化"), Button::Primary, "Plus", |s| {
            s.modal = "automation-templates"
        })
        .h(44.0)
        .px(16.0),
    );
    let padding = if t.narrow { 18.0 } else { 32.0 };
    let root = col().min_w(0.0).min_h(0.0).px(padding).child(
        row()
            .w_full()
            .center_y()
            .gap(12.0)
            .pt(28.0)
            .pb(37.0)
            .child(
                col()
                    .min_w(0.0)
                    .grow(1.0)
                    .gap(9.0)
                    .child(heading(t, s.tr("自动化"), 28.0))
                    .child(
                        label_text(
                            s.tr("让重复的小事，按你的节奏完成。"),
                            15.0,
                            400.0,
                            t.secondary,
                        )
                        .wrap(),
                    ),
            )
            .child(controls),
    );
    if !source.is_empty() {
        return root.child(dashboard::dashboard(s, t));
    }
    let hero = col()
        .w_full()
        .items_center()
        .gap(13.0)
        .pt(16.0)
        .pb(20.0)
        .child(
            row()
                .size(70.0, 70.0)
                .center_y()
                .justify_center()
                .radius(19.0)
                .fill(t.accent_soft)
                .child(icon("Lightning", 34.0, t.accent, false)),
        )
        .child(
            col()
                .pt(9.0)
                .child(heading(t, s.tr("让日常小事自动完成"), 25.0)),
        )
        .child(label_text(
            s.tr("选一个熟悉的场景，或从自己的想法开始。"),
            15.0,
            400.0,
            t.secondary,
        ))
        .child(
            row().center_y().gap(12.0).pt(17.0).children(
                ["当会议应用进入前台", "暂停音乐", "开启投屏隐私"]
                    .into_iter()
                    .enumerate()
                    .flat_map(|(index, label)| {
                        let chip = row()
                            .h(35.0)
                            .px(12.0)
                            .radius(7.0)
                            .center_y()
                            .fill(t.sidebar)
                            .child(copy(t, s.tr(label)));
                        if index == 0 {
                            vec![chip]
                        } else {
                            vec![icon("CaretRight", 16.0, t.muted, false), chip]
                        }
                    }),
            ),
        );
    let body = col()
        .w_full()
        .gap(16.0)
        .pb(24.0)
        .child(hero)
        .child(template_tiles(s, t))
        .child(row().justify_center().child(button_icon(
            t,
            s.tr("从空白创建"),
            Button::Primary,
            "Plus",
            |s| s.new_automation("manual", ""),
        )))
        .child(
            row()
                .justify_center()
                .child(copy(t, s.tr("在这台电脑上运行，创建后可先测试，再启用。"))),
        );
    root.child(scroller(body).grow(1.0))
}

fn template_tiles(s: &State, t: Theme) -> El {
    let templates = [
        (
            "meeting",
            "会议模式",
            "会议应用进入前台，暂停音乐并开启投屏隐私",
            "VideoCamera",
            t.accent,
        ),
        (
            "meeting-end",
            "离开会议",
            "会议应用退出后，询问是否关闭投屏隐私",
            "ArrowSquareOut",
            rune::hex("#5284f3").unwrap(),
        ),
        (
            "workday",
            "工作日开工",
            "工作日早晨，打开你的常用工作环境",
            "Briefcase",
            t.success,
        ),
        (
            "transfer",
            "收到文件",
            "接收完成后通知你，并打开接收文件夹",
            "FileArrowDown",
            rune::hex("#d67800").unwrap(),
        ),
        (
            "quiet",
            "锁屏安静模式",
            "锁定电脑时，暂停音乐并静音麦克风",
            "Moon",
            t.accent,
        ),
        (
            "leaving",
            "离开锁屏",
            "随身蓝牙设备远离后，自动锁定电脑",
            "Bluetooth",
            t.accent,
        ),
    ];
    col()
        .w_full()
        .gap(12.0)
        .children(templates.chunks(3).map(|chunk| {
            row().w_full().gap(12.0).children(chunk.iter().map(
                |&(kind, label, description, symbol, hue)| {
                    let title = s.tr(label);
                    card(t)
                        .grow(1.0)
                        .min_w(0.0)
                        .min_h(228.0)
                        .padding(21.0)
                        .gap(13.0)
                        .radius(11.0)
                        .hover(t.hover)
                        .label(title.clone())
                        .role("button")
                        .on_press(move |s: &mut State| s.use_template(kind))
                        .child(
                            row()
                                .size(46.0, 46.0)
                                .center_y()
                                .justify_center()
                                .radius(11.0)
                                .fill(hue.alpha(0.11))
                                .child(icon(symbol, 25.0, hue, false)),
                        )
                        .child(label_text(title, 16.0, 650.0, t.text))
                        .child(copy(t, s.tr(description)).grow(1.0))
                        .child(
                            row()
                                .center_y()
                                .gap(7.0)
                                .child(label_text(s.tr("使用模板"), 14.0, 540.0, t.accent_text))
                                .child(icon("CaretRight", 15.0, t.accent, false)),
                        )
                },
            ))
        }))
}

fn selection(
    s: &State,
    t: Theme,
    current: &Value,
    options: &[(&'static str, &str)],
    set: impl Fn(&mut State, &str) + 'static + Copy,
) -> El {
    row().gap(3.0).children(
        options
            .iter()
            .map(|&(key, label)| segment(t, s.tr(label), current == key, move |s| set(s, key))),
    )
}

fn trigger_controls(s: &State, t: Theme) -> El {
    let trigger = &s.automation_draft["trigger"];
    let mut controls = col().gap(7.0);
    for chunk in TRIGGERS.chunks(4) {
        controls = controls.child(selection(s, t, &trigger["type"], chunk, |s, key| {
            s.update_trigger_type(key)
        }));
    }
    match str_at(trigger, "type") {
        "schedule" => {
            controls = controls.child(
                row()
                    .gap(7.0)
                    .child(field(s, t, "automation-time", s.tr("时间"), false).w(112.0))
                    .child(field(s, t, "automation-timezone", s.tr("时区"), false).grow(1.0))
                    .child(button(t, s.tr("预览"), Button::Secondary, |s| {
                        s.sync_automation();
                        s.call(
                            "automation-schedule",
                            "preview_automation_schedule",
                            json!({"trigger":s.automation_draft["trigger"]}),
                        );
                    })),
            );
            let days = [
                (1, "一"),
                (2, "二"),
                (3, "三"),
                (4, "四"),
                (5, "五"),
                (6, "六"),
                (7, "日"),
            ];
            controls = controls
                .child(
                    row()
                        .gap(5.0)
                        .children(days.into_iter().map(|(day, label)| {
                            let active = list(&trigger["weekdays"]).contains(&json!(day));
                            segment(t, s.tr(label), active, move |s| {
                                if let Some(days) =
                                    s.automation_draft["trigger"]["weekdays"].as_array_mut()
                                {
                                    if active {
                                        days.retain(|x| x != &json!(day));
                                    } else {
                                        days.push(json!(day));
                                    }
                                }
                            })
                        })),
                )
                .child(toggle_row(
                    t,
                    s.tr("补跑"),
                    "",
                    flag(trigger, "catchUp"),
                    |s| {
                        let trigger = &mut s.automation_draft["trigger"];
                        trigger["catchUp"] = json!(!flag(trigger, "catchUp"));
                    },
                ));
            if !s.datum("automation-schedule").is_null() {
                controls = controls.child(copy(t, compact(s.datum("automation-schedule"))));
            }
        }
        "hotkey" => {
            controls = controls.child(field(s, t, "automation-shortcut", s.tr("快捷键"), false))
        }
        "system" => {
            controls = controls.child(selection(
                s,
                t,
                &trigger["event"],
                &[
                    ("locked", "系统锁定"),
                    ("unlocked", "系统解锁"),
                    ("sleeping", "进入睡眠"),
                    ("resumed", "从睡眠恢复"),
                    ("started", "ArcRelay 启动"),
                ],
                |s, key| s.automation_draft["trigger"]["event"] = json!(key),
            ))
        }
        "presence" => {
            controls = controls.child(selection(
                s,
                t,
                &trigger["state"],
                &[
                    ("ownerPresent", "本人在场"),
                    ("absent", "无人"),
                    ("unknownPresent", "陌生人在场"),
                    ("multiplePeople", "多人在场"),
                    ("uncertain", "无法确认身份"),
                ],
                |s, key| s.automation_draft["trigger"]["state"] = json!(key),
            ))
        }
        "application" => {
            controls = controls
                .child(selection(
                    s,
                    t,
                    &trigger["event"],
                    &[
                        ("started", "启动"),
                        ("exited", "退出"),
                        ("foreground", "成为前台"),
                        ("background", "离开前台"),
                    ],
                    |s, key| s.automation_draft["trigger"]["event"] = json!(key),
                ))
                .child(field(
                    s,
                    t,
                    "automation-app-search",
                    s.tr("搜索应用"),
                    false,
                ));
            let search = s.field_text("automation-app-search").to_lowercase();
            for app in list(s.datum("installed-apps"))
                .iter()
                .filter(|app| str_at(app, "name").to_lowercase().contains(&search))
                .take(10)
            {
                let identity = app_identity(app);
                let active = list(&trigger["apps"])
                    .iter()
                    .any(|value| value["id"] == identity["id"]);
                controls =
                    controls.child(toggle_row(t, str_at(app, "name"), "", active, move |s| {
                        if let Some(apps) = s.automation_draft["trigger"]["apps"].as_array_mut() {
                            if active {
                                apps.retain(|app| app["id"] != identity["id"]);
                            } else {
                                apps.push(identity.clone());
                            }
                        }
                    }));
            }
        }
        "device" | "transfer" => {
            let transfer = trigger["type"] == "transfer";
            let key = if transfer { "received" } else { "connected" };
            let on = flag(trigger, key);
            controls = controls.child(toggle_row(
                t,
                s.tr(if transfer {
                    "收到文件"
                } else {
                    "设备已连接"
                }),
                "",
                on,
                move |s| s.automation_draft["trigger"][key] = json!(!on),
            ));
            for peer in list(&s.desktop["pairedDevices"]) {
                let id = id(peer);
                let active = list(&trigger["deviceIds"])
                    .iter()
                    .any(|device| device == &id);
                controls =
                    controls.child(toggle_row(t, str_at(peer, "name"), "", active, move |s| {
                        if let Some(devices) =
                            s.automation_draft["trigger"]["deviceIds"].as_array_mut()
                        {
                            if active {
                                devices.retain(|device| device != &id);
                            } else {
                                devices.push(json!(id));
                            }
                        }
                    }));
            }
        }
        "bluetooth" => {
            controls = controls.child(
                row()
                    .gap(7.0)
                    .child(
                        field(
                            s,
                            t,
                            "automation-bluetooth-seconds",
                            s.tr("远离时长（秒）"),
                            false,
                        )
                        .grow(1.0),
                    )
                    .child(
                        field(
                            s,
                            t,
                            "automation-bluetooth-loss",
                            s.tr("信号消失时长（秒）"),
                            false,
                        )
                        .grow(1.0),
                    )
                    .child(button(t, s.tr("刷新"), Button::Secondary, |s| {
                        s.call(
                            "bluetooth",
                            "bluetooth_snapshot",
                            json!({"pausedAutomationId":null}),
                        )
                    })),
            );
            for device in list(&s.datum("bluetooth")["devices"]) {
                let id = id(device);
                let name = str_at(device, "name").to_owned();
                let active = trigger["config"]["deviceId"] == id;
                controls = controls.child(segment(t, &name, active, {
                    let name = name.clone();
                    move |s| {
                        s.data.remove("automation-near");
                        s.automation_draft["trigger"]["config"]["calibration"] = Value::Null;
                        s.automation_draft["trigger"]["config"]["deviceId"] = json!(id);
                        s.automation_draft["trigger"]["config"]["deviceName"] = json!(name);
                    }
                }));
            }
            if trigger["config"]["deviceId"]
                .as_str()
                .is_some_and(|key| !key.is_empty())
            {
                controls = controls.child(button(
                    t,
                    s.tr(if s.datum("automation-near").is_number() {
                        "采集远处信号"
                    } else {
                        "采集近处信号"
                    }),
                    Button::Secondary,
                    |s| {
                        s.call(
                            "automation-calibration",
                            "calibrate_bluetooth",
                            json!({"deviceId":s.automation_draft["trigger"]["config"]["deviceId"]}),
                        );
                    },
                ));
            }
            if trigger["config"]["calibration"].is_object() {
                controls=controls.child(button(t,s.tr("预览蓝牙触发"),Button::Secondary,|s|{
                    s.sync_automation();
                    let session=s.datum("bluetooth-preview-session").as_str().map(str::to_owned).unwrap_or_else(||uuid::Uuid::new_v4().to_string());
                    s.store("bluetooth-preview-session",json!(session));
                    s.call("bluetooth-preview","preview_bluetooth_trigger",json!({"sessionId":session,"config":s.automation_draft["trigger"]["config"]}));
                }));
                if s.datum("bluetooth-preview").is_object() {
                    controls = controls.child(copy(
                        t,
                        format!(
                            "{} · {} s",
                            str_at(s.datum("bluetooth-preview"), "state"),
                            num(s.datum("bluetooth-preview"), "elapsedSeconds")
                        ),
                    ));
                }
            }
        }
        _ => {}
    }
    controls
}

fn app_identity(app: &Value) -> Value {
    json!({"id":app["identifier"].as_str().or_else(||app["path"].as_str()).unwrap_or(""),"name":app["name"],"path":app["path"]})
}

fn editor(s: &State, t: Theme) -> El {
    let draft = &s.automation_draft;
    let mut body = col()
        .gap(13.0)
        .child(field(s, t, "automation-name", s.tr("名称"), false))
        .child(section(
            t,
            s.tr("触发条件"),
            card(t).padding(9.0).child(trigger_controls(s, t)),
        ));
    let mut conditions = col().gap(8.0);
    for (index, condition) in list(&draft["conditions"]).iter().enumerate() {
        let kind = str_at(condition, "type");
        let editor = match kind {
            "timeRange" => row().gap(6.0).children(
                [
                    ("start", "开始时间"),
                    ("end", "结束时间"),
                    ("timezone", "时区"),
                ]
                .into_iter()
                .map(|(key, label)| {
                    keyed_field(s, t, condition_key(index, key), s.tr(label), false).grow(1.0)
                }),
            ),
            "presence" => row().gap(4.0).children(
                [
                    ("ownerPresent", "本人在场"),
                    ("absent", "无人"),
                    ("unknownPresent", "陌生人在场"),
                ]
                .into_iter()
                .map(|(key, label)| {
                    segment(t, s.tr(label), condition["state"] == key, move |s| {
                        s.automation_draft["conditions"][index]["state"] = json!(key)
                    })
                }),
            ),
            "deviceConnected" => {
                let mut choices = col().gap(4.0);
                for device in list(&s.desktop["pairedDevices"]) {
                    let key = id(device);
                    choices = choices.child(segment(
                        t,
                        str_at(device, "name"),
                        condition["deviceId"] == key,
                        move |s| s.automation_draft["conditions"][index]["deviceId"] = json!(key),
                    ));
                }
                choices.child(toggle_row(
                    t,
                    s.tr("设备已连接"),
                    "",
                    flag(condition, "connected"),
                    move |s| {
                        let condition = &mut s.automation_draft["conditions"][index];
                        condition["connected"] = json!(!flag(condition, "connected"));
                    },
                ))
            }
            "applicationRunning" => {
                let mut choices = col().gap(4.0);
                for app in list(s.datum("installed-apps")).iter().take(15) {
                    let identity = app_identity(app);
                    choices = choices.child(segment(
                        t,
                        str_at(app, "name"),
                        condition["app"]["id"] == identity["id"],
                        move |s| s.automation_draft["conditions"][index]["app"] = identity.clone(),
                    ));
                }
                choices.child(toggle_row(
                    t,
                    s.tr("应用正在运行"),
                    "",
                    flag(condition, "running"),
                    move |s| {
                        let condition = &mut s.automation_draft["conditions"][index];
                        condition["running"] = json!(!flag(condition, "running"));
                    },
                ))
            }
            _ => el(),
        };
        conditions = conditions.child(card(t).padding(8.0).gap(7.0).child(editor).child(button(
            t,
            s.tr("删除条件"),
            Button::Quiet,
            move |s| {
                s.sync_automation();
                if let Some(items) = s.automation_draft["conditions"].as_array_mut()
                    && index < items.len()
                {
                    items.remove(index);
                }
                s.prepare_step_fields();
            },
        )));
    }
    conditions=conditions.child(row().gap(4.0)
        .child(button(t,s.tr("时间范围"),Button::Secondary,|s|s.add_condition(json!({"type":"timeRange","weekdays":[1,2,3,4,5,6,7],"start":"09:00","end":"17:00","timezone":local_timezone()}))))
        .child(button(t,s.tr("应用正在运行"),Button::Secondary,|s|{
            s.call("installed-apps","list_installed_apps",json!({"refresh":false}));
            s.add_condition(json!({"type":"applicationRunning","app":{"id":"","name":"","path":""},"running":true}));
        }))
        .child(button(t,s.tr("设备已连接"),Button::Secondary,|s|s.add_condition(json!({"type":"deviceConnected","deviceId":"","connected":true}))))
        .child(button(t,s.tr("在场状态"),Button::Secondary,|s|s.add_condition(json!({"type":"presence","state":"ownerPresent"})))));
    body = body.child(section(t, s.tr("条件"), conditions));
    let mut steps = col().gap(8.0);
    for (index, step) in list(&draft["steps"]).iter().enumerate() {
        let mut options = col().gap(6.0);
        match str_at(step, "type") {
            "quickAction" => {
                for action in &s.actions {
                    let id = id(action);
                    options = options.child(segment(
                        t,
                        str_at(action, "name"),
                        step["actionId"] == id,
                        move |s| s.automation_draft["steps"][index]["actionId"] = json!(id),
                    ));
                }
            }
            "shell" => {
                options = options
                    .child(
                        row().gap(4.0).children(
                            ["system", "sh", "bash", "zsh", "powershell"]
                                .into_iter()
                                .map(|key| {
                                    segment(t, key, step["shell"] == key, move |s| {
                                        s.automation_draft["steps"][index]["shell"] = json!(key)
                                    })
                                }),
                        ),
                    )
                    .child(keyed_field(
                        s,
                        t,
                        step_key(index, "script"),
                        s.tr("脚本"),
                        true,
                    ))
                    .child(
                        row()
                            .gap(5.0)
                            .child(
                                keyed_field(
                                    s,
                                    t,
                                    step_key(index, "workingDirectory"),
                                    s.tr("工作目录"),
                                    false,
                                )
                                .grow(1.0),
                            )
                            .child(
                                keyed_field(
                                    s,
                                    t,
                                    step_key(index, "timeoutSeconds"),
                                    s.tr("超时秒数"),
                                    false,
                                )
                                .w(100.0),
                            )
                            .child(button(
                                t,
                                s.tr("选择目录"),
                                Button::Secondary,
                                move |s| {
                                    s.call(
                                        format!(
                                            "automation-path:{}",
                                            step_key(index, "workingDirectory")
                                        ),
                                        "pick_automation_path",
                                        json!({"directory":true}),
                                    )
                                },
                            )),
                    );
            }
            "delay" => {
                options = options.child(keyed_field(
                    s,
                    t,
                    step_key(index, "durationSeconds"),
                    s.tr("等待秒数"),
                    false,
                ))
            }
            "notification" => {
                options = options
                    .child(keyed_field(
                        s,
                        t,
                        step_key(index, "title"),
                        s.tr("通知标题"),
                        false,
                    ))
                    .child(keyed_field(
                        s,
                        t,
                        step_key(index, "body"),
                        s.tr("通知内容"),
                        true,
                    ))
                    .child(toggle_row(
                        t,
                        s.tr("发送到已连接设备"),
                        "",
                        flag(step, "sendToConnectedDevices"),
                        move |s| {
                            let step = &mut s.automation_draft["steps"][index];
                            step["sendToConnectedDevices"] =
                                json!(!flag(step, "sendToConnectedDevices"));
                        },
                    ))
            }
            _ => {}
        }
        steps = steps.child(
            card(t)
                .padding(9.0)
                .gap(6.0)
                .child(
                    row()
                        .center_y()
                        .gap(5.0)
                        .child(
                            strong(t, format!("{}. {}", index + 1, step_label(s, step))).grow(1.0),
                        )
                        .child(
                            icon_button(t, s.tr("上移"), "ArrowUp", move |s| {
                                s.alter_step(index, -1)
                            })
                            .disabled(index == 0),
                        )
                        .child(
                            icon_button(t, s.tr("下移"), "ArrowDown", move |s| {
                                s.alter_step(index, 1)
                            })
                            .disabled(index + 1 >= list(&draft["steps"]).len()),
                        )
                        .child(icon_button(t, s.tr("测试动作"), "Play", move |s| {
                            s.begin_trial(Some(index), true)
                        }))
                        .child(icon_button(t, s.tr("删除"), "Trash", move |s| {
                            s.alter_step(index, 0)
                        })),
                )
                .child(options),
        );
    }
    steps=steps.child(row().gap(4.0)
        .child(button(t,s.tr("快捷动作"),Button::Secondary,|s|s.add_step(json!({"type":"quickAction","actionId":""}))))
        .child(button(t,s.tr("Shell 脚本"),Button::Secondary,|s|s.add_step(json!({"type":"shell","shell":"system","script":"","workingDirectory":null,"timeoutSeconds":30}))))
        .child(button(t,s.tr("等待"),Button::Secondary,|s|s.add_step(json!({"type":"delay","durationSeconds":1}))))
        .child(button(t,s.tr("发送通知"),Button::Secondary,|s|s.add_step(json!({"type":"notification","title":"","body":"","sendToConnectedDevices":false})))));
    body.child(section(t, s.tr("动作"), steps)).child(
        row()
            .justify_end()
            .gap(7.0)
            .child(button(t, s.tr("测试"), Button::Secondary, |s| {
                s.begin_trial(None, true)
            }))
            .child(button(
                t,
                s.tr("下一步"),
                Button::Primary,
                State::check_automation,
            )),
    )
}

pub(super) fn dialog(s: &State, t: Theme) -> El {
    let (title, body) = match s.modal {
        "automation-trial" => return trial::dialog(s, t),
        "automation-workday" => {
            let mut app_buttons = col().gap(4.0);
            for app in list(s.datum("installed-apps"))
                .iter()
                .filter(|app| {
                    str_at(app, "name")
                        .to_lowercase()
                        .contains(&s.field_text("automation-workday-filter").to_lowercase())
                })
                .take(12)
            {
                let path = str_at(app, "path").to_owned();
                app_buttons = app_buttons.child(segment(
                    t,
                    str_at(app, "name"),
                    s.field_text("automation-workday-app") == path,
                    move |s| s.field("automation-workday-app", &path),
                ));
            }
            let mut action_buttons = col().gap(4.0);
            for action in &s.actions {
                let id = id(action);
                action_buttons = action_buttons.child(segment(
                    t,
                    str_at(action, "name"),
                    s.field_text("automation-workday-action") == id,
                    move |s| s.field("automation-workday-action", &id),
                ));
            }
            (
                s.tr("设置你的开工场景"),
                col()
                    .gap(11.0)
                    .child(field(
                        s,
                        t,
                        "automation-workday-filter",
                        s.tr("搜索应用"),
                        false,
                    ))
                    .child(app_buttons)
                    .child(
                        row()
                            .gap(7.0)
                            .child(
                                field(
                                    s,
                                    t,
                                    "automation-workday-project",
                                    s.tr("项目文件夹"),
                                    false,
                                )
                                .grow(1.0),
                            )
                            .child(button(t, s.tr("选择目录"), Button::Secondary, |s| {
                                s.call(
                                    "automation-path:automation-workday-project",
                                    "pick_automation_path",
                                    json!({"directory":true}),
                                )
                            })),
                    )
                    .child(section(t, s.tr("快捷动作"), action_buttons))
                    .child(row().justify_end().child(button(
                        t,
                        s.tr("继续"),
                        Button::Primary,
                        State::apply_workday,
                    ))),
            )
        }
        "automation-templates" => (
            s.tr("从一个小场景开始"),
            col()
                .gap(12.0)
                .child(copy(t, s.tr("模板只是起点，每一个步骤都可以修改。")))
                .child(template_tiles(s, t))
                .child(button_icon(
                    t,
                    s.tr("从空白创建"),
                    Button::Primary,
                    "Plus",
                    |s| s.new_automation("manual", ""),
                )),
        ),
        "automation-check" => {
            let issues = s.datum("automation-issues");
            let ready = issues.is_array() && list(issues).is_empty();
            let mut body = col()
                .gap(9.0)
                .child(strong(t, str_at(&s.automation_draft, "name")))
                .child(selection(
                    s,
                    t,
                    &s.automation_draft["runMode"],
                    &[("automatic", "自动运行"), ("askBeforeRun", "运行前询问")],
                    |s, key| s.automation_draft["runMode"] = json!(key),
                ));
            for issue in list(issues) {
                body = body.child(
                    card(t).child(item_row(
                        t,
                        str_at(issue, "message"),
                        str_at(issue, "remedy"),
                        if str_at(issue, "code").contains("screen")
                            || str_at(issue, "remedy")
                                .to_ascii_lowercase()
                                .contains("screen recording")
                        {
                            button(t, s.tr("前往系统设置"), Button::Secondary, |s| {
                                s.retrieve("open_automation_screen_permission")
                            })
                        } else {
                            el()
                        },
                    )),
                );
            }
            if ready {
                body = body.child(copy(t, s.tr("当前配置与所需能力检查通过")));
            }
            body = body.child(
                row()
                    .justify_end()
                    .gap(7.0)
                    .child(button(t, s.tr("编辑"), Button::Secondary, |s| {
                        s.modal = "automation-editor"
                    }))
                    .child(
                        button(t, s.tr("保存为停用"), Button::Secondary, |s| {
                            s.save_automation(false)
                        })
                        .disabled(!s.datum("automation-pending").is_null()),
                    )
                    .child(
                        button(t, s.tr("保存并启用"), Button::Primary, |s| {
                            s.save_automation(true)
                        })
                        .disabled(!ready || !s.datum("automation-pending").is_null()),
                    ),
            );
            (s.tr("启用检查"), body)
        }
        _ => (
            s.tr(if num(&s.automation_draft, "revision") == 0 {
                "新建自动化"
            } else {
                "编辑自动化"
            }),
            editor(s, t),
        ),
    };
    modal(t, title, body, |s| s.modal = "")
}
