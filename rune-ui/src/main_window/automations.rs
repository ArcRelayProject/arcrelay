use super::*;
use crate::motion::MotionExt;

pub(super) mod criteria;
mod dashboard;
mod description;
mod editor;
pub(super) mod history;
mod steps;
mod trial;
use description::*;

#[derive(Default)]
pub(super) struct Refresh {
    generation: u64,
    batch: Batch,
    loading_activities: bool,
    // A history command must release its own pending state, even if the
    // next activity request is shared with background notifications.
    queued_activities: Option<bool>,
}

#[derive(Default)]
enum Batch {
    #[default]
    Idle,
    Waiting,
    Rules(Value),
    Capabilities(Value),
    Checking,
}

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
                if tag == "automation-change:saved"
                    && matches!(self.modal, "automation-check" | "automation-editor")
                    && self.automation_draft["id"] == candidate["id"]
                {
                    self.saved_editor(&candidate, &response);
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
                    if toggle {
                        self.edit_automation(candidate);
                    }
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

    pub(super) fn refresh_automations(&mut self) {
        self.refresh_rules();
        self.refresh_activities(false);
    }

    fn refresh_rules(&mut self) {
        let refresh = &mut self.automation_refresh;
        refresh.generation = refresh.generation.wrapping_add(1);
        let generation = refresh.generation;
        refresh.batch = Batch::Waiting;
        for (key, command) in [
            ("rules", "list_automations"),
            ("capabilities", "automation_capabilities"),
        ] {
            self.call(
                format!("automation-list:{generation}:{key}"),
                command,
                Value::Null,
            );
        }
    }

    // Keep the previous coherent list visible until both reads from this
    // generation are ready. Issues are indexed by position in that exact list.
    pub(super) fn automation_list_reply(
        &mut self,
        key: &str,
        result: Result<Value, String>,
    ) -> bool {
        let Some((generation, part)) = key.split_once(':') else {
            return false;
        };
        let refresh = &mut self.automation_refresh;
        if generation.parse().ok() != Some(refresh.generation) {
            return false;
        }
        let expected = match &refresh.batch {
            Batch::Idle => false,
            Batch::Waiting => matches!(part, "rules" | "capabilities"),
            Batch::Rules(_) => part == "capabilities",
            Batch::Capabilities(_) => part == "rules",
            Batch::Checking => part == "issues",
        };
        if !expected {
            return false;
        }
        let batch = std::mem::take(&mut refresh.batch);
        let value = match result {
            Ok(value) if value.is_array() => value,
            Ok(_) => return false,
            Err(error) => {
                self.feedback(error, true);
                return true;
            }
        };
        let (definitions, capabilities) = match batch {
            Batch::Waiting => {
                refresh.batch = if part == "rules" {
                    Batch::Rules(value)
                } else {
                    Batch::Capabilities(value)
                };
                return false;
            }
            Batch::Rules(rules) => (rules, value),
            Batch::Capabilities(caps) => (value, caps),
            Batch::Checking => {
                self.store("automation-list-issues", value);
                return true;
            }
            Batch::Idle => return false,
        };
        if !list(&definitions).is_empty() {
            refresh.batch = Batch::Checking;
            self.call(
                format!("automation-list:{generation}:issues"),
                "check_automations",
                json!({"definitions":definitions,"capabilities":capabilities}),
            );
        }
        self.data.remove("automation-list-issues");
        self.store("automations", definitions);
        self.store("automation_capabilities", capabilities);
        true
    }

    pub(super) fn refresh_activities(&mut self, history: bool) {
        let refresh = &mut self.automation_refresh;
        if refresh.loading_activities {
            *refresh.queued_activities.get_or_insert(false) |= history;
            return;
        }
        refresh.loading_activities = true;
        self.call(
            if history {
                "automation-history:refresh"
            } else {
                "activities"
            },
            "list_automation_activities",
            json!({"automationId":null,"limit":100}),
        );
    }

    pub(super) fn activities_reply(&mut self, tag: &str, result: Result<Value, String>) {
        self.automation_refresh.loading_activities = false;
        if tag == "automation-history:refresh" {
            history::reply(self, tag, result);
        } else {
            match result {
                Ok(entries) => self.store("activities", entries),
                Err(error) => self.feedback(error, true),
            }
        }
        if let Some(history) = self.automation_refresh.queued_activities.take() {
            self.refresh_activities(history);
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
        self.init_editor(
            false,
            if name.is_empty() || matches!(kind, "bluetooth" | "application") {
                1
            } else {
                3
            },
        );
    }

    fn edit_automation(&mut self, definition: Value) {
        self.data.remove("meeting-discovery");
        self.field("automation-name", str_at(&definition, "name"));
        self.automation_draft = definition;
        self.prepare_trigger_fields();
        self.prepare_step_fields();
        self.modal = "automation-editor";
        self.init_editor(true, 3);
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
        if str_at(&trigger, "type") == "application" {
            self.call(
                "installed-apps",
                "list_installed_apps",
                json!({"refresh":false}),
            );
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
        self.automation_draft = self.editor_snapshot();
    }

    fn editor_snapshot(&self) -> Value {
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
        draft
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
        let mut candidate = self.automation_draft.clone();
        candidate["enabled"] = json!(true);
        self.data.remove("automation-issues");
        self.modal = "automation-check";
        let tag = format!("automation-preflight:{}", uuid::Uuid::new_v4());
        self.store("automation-preflight", json!(tag));
        self.call(tag, "check_automation", json!({"definition":candidate}));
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
    match s.modal {
        "automation-editor" => return editor::edit(s, t),
        "automation-check" => return editor::check(s, t).key("automation-check").fold_in(),
        "automation-templates" => {
            return editor::templates(s, t)
                .key("automation-templates")
                .fold_in();
        }
        "automation-trial" if flag(s.datum("automation-trial"), "fromEditor") => {
            return editor::edit(s, t);
        }
        "action-editor" if s.datum("automation-action-editor").is_object() => {
            return editor::edit(s, t);
        }
        _ => {}
    }
    let source = list(s.datum("automations"));
    if s.dialog_value["automationsPage"] == "activity" && s.modal.is_empty() {
        return history::activities(s, t)
            .key("automation-history")
            .fold_in();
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
    let root = col()
        .key("automation-dashboard")
        .transition(rune::Transition::none())
        .min_w(0.0)
        .min_h(0.0)
        .px(padding)
        .child(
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
            |s| s.new_automation("application", ""),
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
                        .hover_border(hue.alpha(0.40))
                        .hover_radius(15.0)
                        .press_scale(0.986)
                        .press_motion(
                            rune::Curve::tween(0.07, rune::Easing::EASE_OUT),
                            rune::Spring::new(0.24, 0.20),
                        )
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

fn app_identity(app: &Value) -> Value {
    json!({"id":app["identifier"].as_str().or_else(||app["path"].as_str()).unwrap_or(""),"name":app["name"],"path":app["path"]})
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
        _ => return el(),
    };
    modal(t, title, body, |s| s.modal = "")
}

#[cfg(test)]
mod refresh_tests {
    use super::*;
    use crate::protocol::Request;
    use std::sync::mpsc::{self, Receiver};

    fn setup() -> (State, Receiver<Request>) {
        let (tx, rx) = mpsc::channel();
        let mut s = State {
            open: true,
            page: Page::Automations,
            ..Default::default()
        };
        s.host.requests = Some(tx);
        (s, rx)
    }

    fn next(rx: &Receiver<Request>, expected: &str) -> (String, Value) {
        let Request::Call {
            tag, command, args, ..
        } = rx.try_recv().unwrap()
        else {
            panic!("missing {expected}")
        };
        assert_eq!(command, expected);
        (tag, args)
    }

    fn start(s: &mut State, rx: &Receiver<Request>) -> (String, String) {
        s.refresh_rules();
        (
            next(rx, "list_automations").0,
            next(rx, "automation_capabilities").0,
        )
    }

    #[test]
    fn one_check_per_complete_generation_in_either_order_and_no_stale_issues() {
        let (mut s, rx) = setup();
        let (rules, caps) = start(&mut s, &rx);
        assert!(!s.reply_changed(rules, Ok(json!([{"id":"old"}]))));
        assert!(rx.try_recv().is_err());
        s.reply(caps, Ok(json!(["old"])));
        let (old, _) = next(&rx, "check_automations");
        let (rules, caps) = start(&mut s, &rx);
        assert!(!s.reply_changed(caps, Ok(json!(["new"]))));
        assert_eq!(s.datum("automation_capabilities"), &json!(["old"]));
        assert!(rx.try_recv().is_err());
        s.reply(rules.clone(), Ok(json!([{"id":"new"}])));
        let (latest, args) = next(&rx, "check_automations");
        assert_eq!(
            args,
            json!({"definitions":[{"id":"new"}],"capabilities":["new"]})
        );
        assert!(!s.reply_changed(rules, Ok(json!([]))));
        s.reply(latest, Ok(json!([["current"]])));
        assert!(!s.reply_changed(old, Ok(json!([["obsolete"]]))));
        assert_eq!(*s.datum("automation-list-issues"), json!([["current"]]));
        assert!(rx.try_recv().is_err());
    }

    #[test]
    fn failed_superseded_and_empty_lists_never_validate_mixed_inputs() {
        let (mut s, rx) = setup();
        let (old, _) = start(&mut s, &rx);
        let (rules, caps) = start(&mut s, &rx);
        s.reply(caps, Ok(json!(["current"])));
        s.reply(old, Ok(json!([{"id":"obsolete"}])));
        s.reply(rules, Err("offline".into()));
        assert!(s.datum("automations").is_null());
        s.store("automation-list-issues", json!([["previous"]]));
        let (rules, caps) = start(&mut s, &rx);
        s.reply(rules, Ok(json!([])));
        s.reply(caps, Ok(json!([])));
        s.reply("sound-automations".into(), Ok(json!([{"id":"settings"}])));
        assert!(s.datum("automation-list-issues").is_null());
        assert_eq!(*s.datum("automations"), json!([]));
        assert!(rx.try_recv().is_err());
    }

    #[test]
    fn activity_burst_requests_one_follow_up_even_after_error() {
        let (mut s, rx) = setup();
        for _ in 0..50 {
            assert!(!s.event("automation-activity", Value::Null));
        }
        let (first, args) = next(&rx, "list_automation_activities");
        assert_eq!(args, json!({"automationId":null,"limit":100}));
        assert!(rx.try_recv().is_err());
        s.reply(first, Err("offline".into()));
        let (last, _) = next(&rx, "list_automation_activities");
        s.reply(last, Ok(json!([{"id":"final"}])));
        assert_eq!(s.datum("activities")[0]["id"], "final");
        assert!(rx.try_recv().is_err());
    }
}
