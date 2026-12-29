use super::*;
use rune::PopupMenu;

const SENSITIVE: &str = "get_clipboard_sensitive_settings";
const RETENTION: &str = "get_clipboard_retention_days";
const EDITOR: &str = "clipboard-sensitive";
const KEYWORD: &str = "clipboard-sensitive-keyword";
const RULES: [(&str, &str, &str); 3] = [
    ("credentialAssignments", "密码与密钥", "LockKey"),
    ("bearerTokens", "Bearer 令牌", "Stack"),
    ("privateKeys", "私钥", "Key"),
];

fn title(s: &State, t: Theme, name: &str, subtitle: &str) -> El {
    col()
        .gap(8.0)
        .child(heading(t, s.tr(name), 19.0))
        .child(label_text(s.tr(subtitle), 13.0, 400.0, t.muted))
}

fn group(t: Theme, title: String, entries: impl IntoIterator<Item = El>) -> El {
    let mut rows = entries.into_iter().peekable();
    let mut list = col()
        .w_full()
        .radius(8.0)
        .border(1.0, t.border)
        .fill(t.raised)
        .clip_rounded(0.0);
    while let Some(entry) = rows.next() {
        list = list.child(entry);
        if rows.peek().is_some() {
            list = list.child(line(t));
        }
    }
    col()
        .w_full()
        .gap(9.0)
        .child(label_text(title, 14.0, 650.0, t.text))
        .child(list)
}

fn setting_row(t: Theme, title: String, description: String, symbol: &str, control: El) -> El {
    row()
        .w_full()
        .min_h(69.0)
        .center_y()
        .px(16.0)
        .gap(14.0)
        .child(icon(symbol, 21.0, t.secondary, false))
        .child(
            col()
                .grow(1.0)
                .min_w(0.0)
                .gap(4.0)
                .child(label_text(title, 14.0, 650.0, t.text).wrap())
                .child(label_text(description, 12.0, 400.0, t.muted).wrap()),
        )
        .child(control)
}

fn action_row(
    t: Theme,
    descriptions: (String, String),
    symbol: &str,
    caption: String,
    enabled: bool,
    action: impl Fn(&mut State) + 'static,
) -> El {
    let color = if symbol == "Trash" {
        t.danger
    } else {
        t.accent_text
    };
    let label = descriptions.0.clone();
    setting_row(
        t,
        descriptions.0,
        descriptions.1,
        symbol,
        label_text(caption, 12.0, 650.0, color),
    )
    .role("button")
    .label(label)
    .disabled(!enabled)
    .opacity(if enabled { 1.0 } else { 0.5 })
    .hover(t.hover)
    .on_press(move |s: &mut State| {
        if enabled {
            action(s);
        }
    })
}

fn picker(
    t: Theme,
    key: &'static str,
    label: String,
    current: String,
    options: Vec<(String, String)>,
    enabled: bool,
    choose: impl Fn(&mut State, &str) + Clone + 'static,
) -> El {
    let caption = options
        .iter()
        .find(|(value, _)| *value == current)
        .map_or_else(String::new, |(_, label)| label.clone());
    row()
        .key(key)
        .w(190.0)
        .h(38.0)
        .px(12.0)
        .center_y()
        .justify_between()
        .radius(8.0)
        .border(1.0, t.strong_border)
        .fill(t.raised)
        .focus_border(t.accent)
        .jelly()
        .role("combobox")
        .label(label)
        .disabled(!enabled)
        .opacity(if enabled { 1.0 } else { 0.5 })
        .child(label_text(caption, 12.0, 400.0, t.text).max_lines(1))
        .child(icon("CaretDown", 14.0, t.muted, false))
        .on_press(move |_: &mut State, tx: &mut Tx| {
            if !enabled {
                return;
            }
            let choose = choose.clone();
            let selected = current.clone();
            tx.popup_menu(
                PopupMenu::picker(options.clone(), &current),
                key,
                move |s: &mut State, picked, _| {
                    if let Some(value) = picked.filter(|value| *value != selected) {
                        choose(s, value);
                    }
                },
            );
        })
}

fn retention(s: &State, t: Theme) -> El {
    let current = s.datum(RETENTION).as_u64();
    let days = current.unwrap_or(30);
    let mut values = vec![7, 30, 90, 0];
    if !values.contains(&days) {
        values.push(days);
    }
    let title = s.tr("未使用保留时间");
    let options = values
        .into_iter()
        .map(|days| {
            let label = if days == 0 {
                s.tr("永久")
            } else {
                s.tr("{part0} 天未使用")
                    .replace("{part0}", &days.to_string())
            };
            (days.to_string(), label)
        })
        .collect();
    let busy = s.datum("capture:retention-busy").as_bool() == Some(true);
    let error = s.datum("capture:retention-error").as_str();
    let control = if current.is_none() && error.is_some() {
        button(t, s.tr("重试"), Button::Secondary, |s| {
            s.store("capture:retention-busy", json!(true));
            s.call("capture:retention-load", RETENTION, Value::Null);
        })
        .disabled(busy)
    } else {
        picker(
            t,
            "clipboard-retention",
            title.clone(),
            days.to_string(),
            options,
            current.is_some() && !busy,
            |s, chosen| {
                if let Ok(days) = chosen.parse::<u32>()
                    && s.datum("capture:retention-busy").as_bool() != Some(true)
                {
                    s.store("capture:retention-busy", json!(true));
                    s.store("capture:retention-error", Value::Null);
                    s.store("capture:retention-saved", Value::Null);
                    s.call(
                        "capture:retention",
                        "set_clipboard_retention_days",
                        json!({"days":days}),
                    );
                }
            },
        )
    };
    let row = setting_row(
        t,
        title,
        s.tr("从最后一次复制或使用起计算；收藏和带标签的内容不会自动清理。记录条数和总容量不限。"),
        "ClockCounterClockwise",
        control,
    );
    if let Some(error) = error {
        col()
            .child(row)
            .child(label_text(error, 12.0, 400.0, t.danger).px(16.0).pb(8.0))
    } else if s.datum("capture:retention-saved").as_bool() == Some(true) {
        col().child(row).child(
            label_text(s.tr("设置已保存"), 12.0, 400.0, t.success)
                .px(16.0)
                .pb(8.0),
        )
    } else {
        row
    }
}

fn sensitive_summary(s: &State, t: Theme) -> El {
    let settings = s.datum(SENSITIVE);
    let busy = s.datum("capture:sensitive-busy").as_bool() == Some(true);
    let description = if !settings.is_object() {
        s.tr("正在加载…")
    } else if !flag(settings, "enabled") {
        s.tr("过滤已关闭")
    } else {
        s.tr("{count} 类内置规则 · {keywords} 个关键词")
            .replace(
                "{count}",
                &RULES
                    .iter()
                    .filter(|(name, _, _)| flag(settings, name))
                    .count()
                    .to_string(),
            )
            .replace("{keywords}", &keywords(s).len().to_string())
    };
    let loading_error = s
        .datum("capture:sensitive-error")
        .as_str()
        .filter(|_| !settings.is_object());
    let control = if loading_error.is_some() {
        button(t, s.tr("重试"), Button::Secondary, |s| {
            s.store("capture:sensitive-busy", json!(true));
            s.call("capture:sensitive", SENSITIVE, Value::Null);
        })
        .disabled(busy)
    } else {
        row()
            .h(36.0)
            .px(13.0)
            .gap(9.0)
            .center_y()
            .radius(8.0)
            .border(1.0, t.strong_border)
            .hover(t.hover)
            .role("button")
            .label(s.tr("编辑规则"))
            .child(label_text(s.tr("编辑规则"), 12.0, 550.0, t.secondary))
            .child(icon("CaretRight", 15.0, t.muted, false))
            .on_press(|s: &mut State| {
                let first = if keywords(s).is_empty() {
                    Value::Null
                } else {
                    json!(0)
                };
                s.modal = EDITOR;
                s.dialog_value = Value::Null;
                s.store("capture:sensitive-error", Value::Null);
                select_keyword(s, first);
            })
            .disabled(busy || !settings.is_object())
    };
    let row = setting_row(t, s.tr("敏感内容过滤"), description, "ShieldCheck", control);
    if let Some(error) = loading_error {
        col()
            .child(row)
            .child(label_text(error, 12.0, 400.0, t.danger).px(16.0).pb(8.0))
    } else {
        row
    }
}

fn dependent_toggle(
    s: &State,
    t: Theme,
    setting: &'static str,
    title: &str,
    description: &str,
    symbol: &str,
    enabled: bool,
) -> El {
    let label = s.tr(title);
    let checked = flag(s.datum("settings"), setting)
        && (setting != "clipboardAutoFocusSearch" || !cfg!(windows));
    let control = switch(t, label.clone(), checked, move |s| {
        if enabled {
            s.patch(json!({setting:!checked}));
        }
    })
    .disabled(!enabled);
    setting_row(t, label, s.tr(description), symbol, control)
}

impl State {
    pub(in crate::main_window) fn change_clipboard_sync(&mut self, enabled: bool) {
        if !self.clipboard_active() {
            return;
        }
        if enabled && self.host.product == Product::Clipboard {
            self.ask(
                self.bilingual("开启局域网同步？", "Enable local network sync?"),
                self.bilingual(
                    "已授权设备可同步已有的文本、图片和集合，包括已保存的敏感内容和动态验证码密钥。文件路径仅保留在本机。",
                    "Authorized devices can sync existing text, images and collections, including saved sensitive content and one-time password keys. File paths stay local.",
                ),
                |s| s.patch(json!({"clipboardSyncEnabled":true})),
            );
        } else {
            self.patch(json!({"clipboardSyncEnabled":enabled}));
        }
    }
}

pub(super) fn clipboard(s: &State, t: Theme) -> El {
    let settings = s.datum("settings");
    let history = flag(settings, "clipboardEnabled");
    let sync = flag(settings, "clipboardSyncEnabled");
    let merging = s.datum("capture:merge-busy").as_bool() == Some(true);
    let mut access = vec![boolean(
        s,
        t,
        "clipboardEnabled",
        "保存剪贴板历史",
        "保存复制过的文本、图片和文件，方便稍后再次使用。",
    )];
    if s.host.product == Product::Suite {
        access.extend([
            dependent_toggle(s,t,"clipboardLockWhenOwnerUnconfirmed","非本人在场时锁定剪贴板",
                "眼动检测运行时，暂停历史记录和跨设备同步，并禁止查看、复制或粘贴，直到重新确认本机用户。","LockKey",history),
            dependent_toggle(s,t,"clipboardReceiveFiles","接收文件后自动加入剪贴板",
                "附近设备传来的文件接收完成后，保存到剪贴板历史，并可直接粘贴到支持文件的应用。","ClipboardText",history),
        ]);
    }
    access.extend([
        text_setting(
            s,
            t,
            "打开剪贴板的快捷键",
            "点击输入框后，直接按下新的组合键。",
            "clipboard-shortcut",
            "clipboardShortcut",
        )
        .disabled(!history)
        .opacity(if history { 1.0 } else { 0.5 })
        .min_h(69.0),
        retention(s, t),
    ]);
    let mut body = col()
        .gap(27.0)
        .pt(2.0)
        .child(title(s, t, "剪贴板", "保存、使用与跨设备同步"));
    if s.restart_pending() {
        body = body.child(focused::restart_prompt(s, t));
    }
    body.child(group(t, s.tr("保存与访问"), access))
        .child(group(t, s.tr("敏感内容"), [sensitive_summary(s,t)]))
        .child(group(t, s.tr("跨设备同步"), [
            setting_row(t,s.tr("在设备间同步剪贴板"),
                if s.host.product == Product::Clipboard {
                    s.bilingual("同步已有历史和集合。更改局域网服务后需要重启。","Sync history and collections. Restart to change the network service.").into()
                } else { s.tr("在已配对的电脑之间同步复制的文本和图片。") },
                "LinkSimpleHorizontal",
                switch(t,s.tr("在设备间同步剪贴板"),sync,move |s| s.change_clipboard_sync(!sync)).key("clipboard-sync-switch")) ,
            dependent_toggle(s,t,"clipboardSyncUpdateSystemClipboard","自动复制收到的内容","其他设备复制后，可直接在这台电脑粘贴。","ClipboardText",sync),
            dependent_toggle(s,t,"clipboardSyncEditsAndDeletes","同步修改与删除","让已同步记录在各台设备保持一致。","PencilSimple",sync),
            dependent_toggle(s,t,"clipboardSyncFavorites","同步收藏","在其他设备保留相同的收藏状态。","Star",sync),
        ]))
        .child(group(t, s.tr("使用方式"), [
            dependent_toggle(s,t,"clipboardAutoFocusSearch","唤起后聚焦搜索框",
                if cfg!(windows) { "Windows 保留当前输入焦点；点击搜索框或按 Ctrl+F 进入编辑。" }
                else { "打开剪贴板窗口后可直接输入搜索；关闭后优先使用方向键选择。" },"MagnifyingGlass",history && !cfg!(windows)),
            setting_row(t, s.tr("历史记录顺序"), s.tr("选择最近复制或最早创建的内容优先。"), "ClockCounterClockwise",
                picker(t,"clipboard-sort",s.tr("剪贴板历史记录排序"),str_at(settings,"clipboardSortBy").into(),
                    vec![("updatedAt".into(),s.tr("最近使用优先")),("createdAt".into(),s.tr("创建时间优先"))],history,
                    |s, value| s.patch(json!({"clipboardSortBy":value})))),
        ]))
        .child(group(t, s.tr("记录维护"), [
            action_row(t, (s.tr("同步并校对"), s.tr("双向校对文本、图片和标签，核验共享记录数量与版本。本机文件历史单独保留。")),
                "ClockCounterClockwise", s.tr(if merging { "正在同步并校对…" } else { "同步" }),sync && !merging && !s.restart_pending(),|s| {
                    s.store("capture:merge-busy",json!(true));
                    s.call("capture:merge","clipboard_merge_devices",Value::Null);
                }),
            action_row(t,(s.tr("清空记录"), s.tr("删除全部本地剪贴板记录，包括收藏和标签归类。")),
                "Trash",s.tr("清空"),true,|s| {
                    s.ask(s.tr("清空剪贴板记录？"), s.tr("这会删除全部本地剪贴板记录，包括收藏和已归类内容，且无法撤销。"),
                        |s| s.call("capture:clear","clipboard_clear_history",Value::Null));
                }),
        ]))
}

pub(super) fn screenshot(s: &State, t: Theme) -> El {
    let settings = s.datum("settings");
    let enabled = flag(settings, "enhancedScreenshotEnabled");
    let description = format!(
        "{} {{date}} {} {{time}} {}",
        s.tr("支持"),
        s.tr("与"),
        s.tr("占位符。")
    );
    col()
        .gap(27.0)
        .pt(2.0)
        .child(title(s, t, "截图", "快捷键、捕获与输出"))
        .child(group(
            t,
            s.tr("快捷键与启动"),
            [
                boolean(
                    s,
                    t,
                    "enhancedScreenshotEnabled",
                    "增强截图",
                    "由 ArcRelay 常驻监听快捷键，截图界面仅在需要时启动。",
                ),
                text_setting(
                    s,
                    t,
                    "区域截图快捷键",
                    "点击输入框后，直接按下新的组合键。",
                    "screenshot-shortcut",
                    "screenshotShortcut",
                )
                .disabled(!enabled)
                .opacity(if enabled { 1.0 } else { 0.5 })
                .min_h(69.0),
                action_row(
                    t,
                    (
                        s.tr("测试截图"),
                        s.tr("立即打开一次区域截图，确认权限与快捷键组件可用。"),
                    ),
                    "Camera",
                    s.tr("开始"),
                    enabled,
                    |s| s.retrieve("start_screenshot_capture"),
                )
                .key("screenshot-test"),
            ],
        ))
        .child(group(
            t,
            s.tr("捕获"),
            [dependent_toggle(
                s,
                t,
                "screenshotIncludeCursor",
                "包含鼠标指针",
                "截图结果中保留当前指针。",
                "HandTap",
                enabled,
            )],
        ))
        .child(group(
            t,
            s.tr("输出"),
            [
                setting_row(
                    t,
                    s.tr("文件格式"),
                    s.tr("PNG 更适合界面截图。"),
                    "FileText",
                    picker(
                        t,
                        "screenshot-format",
                        s.tr("文件格式"),
                        str_at(settings, "screenshotFormat").into(),
                        [("png", "PNG"), ("jpeg", "JPEG"), ("webp", "WebP")]
                            .into_iter()
                            .map(|(value, label)| (value.into(), label.into()))
                            .collect(),
                        enabled,
                        |s, value| s.patch(json!({"screenshotFormat":value})),
                    ),
                ),
                setting_row(
                    t,
                    s.tr("文件名模板"),
                    description,
                    "PencilSimple",
                    field(s, t, "screenshot-template", s.tr("截图文件名模板"), false)
                        .w(230.0)
                        .disabled(!enabled)
                        .read_only(!enabled)
                        .on_focus_change(|s: &mut State, focused, _| {
                            if !focused {
                                save_template(s);
                            }
                        })
                        .on_submit(|s: &mut State, _| save_template(s)),
                )
                .opacity(if enabled { 1.0 } else { 0.5 }),
            ],
        ))
}

fn save_template(s: &mut State) {
    let value = s.field_text("screenshot-template").trim().to_owned();
    if !flag(s.datum("settings"), "enhancedScreenshotEnabled")
        || s.datum("capture:template-pending").is_string()
        || value == str_at(s.datum("settings"), "screenshotFileNameTemplate")
    {
        return;
    }
    s.store("capture:template-pending", json!(value));
    s.call(
        "capture:template",
        "update_app_settings",
        json!({"patch":{"screenshotFileNameTemplate":value}}),
    );
}

fn keywords(s: &State) -> Vec<&str> {
    list(&s.datum(SENSITIVE)["customKeywords"])
        .iter()
        .filter_map(Value::as_str)
        .collect()
}

fn selected_keyword(s: &State) -> Option<usize> {
    s.dialog_value["selected"]
        .as_u64()
        .and_then(|id| usize::try_from(id).ok())
}

fn keyword_original(s: &State) -> &str {
    selected_keyword(s)
        .and_then(|index| keywords(s).get(index).copied())
        .unwrap_or("")
}

fn keyword_issue(value: &str, words: &[&str], selected: Option<usize>) -> Option<&'static str> {
    let value = value.trim();
    if value.is_empty() {
        Some("请输入关键词。")
    } else if value.len() > 256 {
        Some("关键词最多 256 字节。")
    } else if value.chars().any(char::is_control) {
        Some("关键词不能包含换行或控制字符。")
    } else if words
        .iter()
        .enumerate()
        .any(|(index, word)| Some(index) != selected && word.eq_ignore_ascii_case(value))
    {
        Some("已存在相同的关键词。")
    } else if selected.is_none() && words.len() >= 100 {
        Some("最多可添加 100 个关键词。")
    } else {
        None
    }
}

fn select_keyword(s: &mut State, target: Value) {
    if target == "close" {
        s.modal = "";
        s.dialog_value = Value::Null;
        s.fields.remove(KEYWORD);
        return;
    }
    s.dialog_value["selected"] = target;
    s.dialog_value["pending"] = Value::Null;
    s.store("capture:sensitive-error", Value::Null);
    s.store("capture:sensitive-saved", Value::Null);
    s.field(KEYWORD, keyword_original(s).to_owned());
}

fn request_keyword(s: &mut State, target: Value) {
    if s.modal != EDITOR || flag(&s.dialog_value, "busy") || target == s.dialog_value["selected"] {
        return;
    }
    if s.field_text(KEYWORD).trim() != keyword_original(s) {
        s.dialog_value["pending"] = target;
    } else {
        select_keyword(s, target);
    }
}

pub(crate) fn escape(s: &mut State) -> bool {
    if s.modal != EDITOR {
        return false;
    }
    request_keyword(s, json!("close"));
    true
}

fn save_sensitive(s: &mut State, patch: Value, select_on_success: Option<Value>) {
    let mut settings = s.datum(SENSITIVE).clone();
    if s.modal != EDITOR || !settings.is_object() || flag(&s.dialog_value, "busy") {
        return;
    }
    if let (Some(current), Some(patch)) = (settings.as_object_mut(), patch.as_object()) {
        current.extend(patch.clone());
    }
    s.dialog_value["busy"] = json!(true);
    s.dialog_value["selectOnSuccess"] =
        json!(select_on_success.map(|target| json!({"target":target})));
    s.store("capture:sensitive-error", Value::Null);
    s.store("capture:sensitive-saved", Value::Null);
    s.call(
        "capture:sensitive",
        "set_clipboard_sensitive_settings",
        json!({"settings":settings}),
    );
}

fn save_keyword(s: &mut State) {
    let value = s.field_text(KEYWORD).trim();
    let selected = selected_keyword(s);
    let mut words = keywords(s);
    if value == keyword_original(s) || keyword_issue(value, &words, selected).is_some() {
        return;
    }
    let index = if let Some(index) = selected {
        let Some(word) = words.get_mut(index) else {
            return;
        };
        *word = value;
        index
    } else {
        words.push(value);
        words.len() - 1
    };
    save_sensitive(s, json!({"customKeywords":words}), Some(json!(index)));
}

fn delete_keyword(s: &mut State) {
    let Some(index) = selected_keyword(s) else {
        return;
    };
    let mut words = keywords(s);
    if index >= words.len() {
        return;
    }
    words.remove(index);
    let target = words.len().checked_sub(1).map(|last| index.min(last));
    save_sensitive(s, json!({"customKeywords":words}), Some(json!(target)));
}

pub(crate) fn reply(s: &mut State, tag: &str, result: Result<Value, String>) {
    match tag {
        "capture:retention" | "capture:retention-load" => {
            s.store("capture:retention-busy", Value::Null);
            match result {
                Ok(value) => {
                    s.store(RETENTION, value);
                    s.store("capture:retention-error", Value::Null);
                    s.store("capture:retention-saved", json!(tag == "capture:retention"));
                }
                Err(error) => s.store("capture:retention-error", json!(error)),
            }
        }
        "capture:template" => {
            let submitted = s
                .datum("capture:template-pending")
                .as_str()
                .unwrap_or_default();
            let edited = s.field_text("screenshot-template").trim() != submitted;
            s.store("capture:template-pending", Value::Null);
            match result {
                Ok(value) => {
                    s.apply_settings(value);
                    if !edited {
                        s.field(
                            "screenshot-template",
                            str_at(s.datum("settings"), "screenshotFileNameTemplate").to_owned(),
                        );
                    }
                }
                Err(error) => s.feedback(error, true),
            }
        }
        "capture:sensitive" => {
            let target = s.dialog_value["selectOnSuccess"].get("target").cloned();
            s.store("capture:sensitive-busy", Value::Null);
            if s.modal == EDITOR {
                s.dialog_value["busy"] = json!(false);
                s.dialog_value["selectOnSuccess"] = Value::Null;
            }
            match result {
                Ok(value) => {
                    s.store(SENSITIVE, value);
                    if s.modal == EDITOR {
                        if let Some(target) = target {
                            select_keyword(s, target);
                        }
                        s.store("capture:sensitive-saved", json!(true));
                    }
                    s.store("capture:sensitive-error", Value::Null);
                }
                Err(error) => s.store("capture:sensitive-error", json!(error)),
            }
        }
        "capture:merge" => {
            s.store("capture:merge-busy", Value::Null);
            match result {
                Err(error) => s.feedback(error, true),
                Ok(value) => {
                    let complete = flag(&value, "complete");
                    let labels = num(&value, "labelsReceived") + num(&value, "labelsSent");
                    let counts = s.tr("接收更新 {received} 次 · 发送更新 {sent} 次 · 标签更新 {labels} 次 · 可同步记录 {total} 项")
                        .replace("{received}",&num(&value,"received").to_string())
                        .replace("{sent}",&num(&value,"sent").to_string())
                        .replace("{labels}",&labels.to_string())
                        .replace("{total}",&num(&value,"totalRecords").to_string());
                    let mut message = format!(
                        "{} · {counts}",
                        s.tr(if complete {
                            "设备历史已同步并校对"
                        } else {
                            "同步尚未完成"
                        })
                    );
                    if !complete {
                        let fallback = s.tr("后台将继续重试");
                        let reason = list(&value["failures"])
                            .first()
                            .and_then(Value::as_str)
                            .unwrap_or(&fallback);
                        message.push_str(&format!(" · {reason}"));
                    }
                    s.feedback(message, !complete);
                }
            }
        }
        "capture:clear" => match result {
            Ok(_) => s.feedback(s.tr("剪贴板记录已清空"), false),
            Err(error) => s.feedback(error, true),
        },
        _ => {}
    }
}

fn keyword_sidebar(s: &State, t: Theme, enabled: bool, busy: bool) -> El {
    let settings = s.datum(SENSITIVE);
    let mut builtins = col().gap(2.0);
    for (name, title, symbol) in RULES {
        let checked = flag(settings, name);
        builtins = builtins.child(
            row()
                .h(48.0)
                .center_y()
                .gap(10.0)
                .child(icon(symbol, 19.0, t.secondary, false))
                .child(label_text(s.tr(title), 14.0, 550.0, t.text).grow(1.0))
                .child(
                    switch(t, s.tr(title), checked, move |s| {
                        save_sensitive(s, json!({name:!checked}), None)
                    })
                    .disabled(!enabled || busy)
                    .opacity(if enabled && !busy { 1.0 } else { 0.45 }),
                ),
        );
    }
    let words = keywords(s);
    let mut list = col().w_full().gap(4.0);
    if words.is_empty() {
        list = list.child(label_text(s.tr("还没有自定义关键词"), 13.0, 400.0, t.muted).px(12.0));
    }
    for (index, word) in words.iter().enumerate() {
        let selected = selected_keyword(s) == Some(index);
        list = list.child(
            row()
                .w_full()
                .h(40.0)
                .center_y()
                .px(14.0)
                .radius(7.0)
                .fill(if selected { t.accent_soft } else { t.raised })
                .hover(t.hover)
                .role("button")
                .label(*word)
                .disabled(busy)
                .child(
                    label_text(*word, 14.0, if selected { 550.0 } else { 400.0 }, t.text)
                        .max_lines(1),
                )
                .on_press(move |s: &mut State, tx: &mut Tx| {
                    request_keyword(s, json!(index));
                    if selected_keyword(s) == Some(index) {
                        tx.focus(KEYWORD, false);
                    }
                }),
        );
    }
    if s.dialog_value["selected"] == "new" {
        list = list.child(
            label_text(s.tr("新关键词"), 14.0, 550.0, t.text)
                .w_full()
                .px(14.0)
                .py(10.0)
                .radius(7.0)
                .fill(t.accent_soft),
        );
    }
    scroller(
        col()
            .w_full()
            .px(16.0)
            .py(23.0)
            .gap(12.0)
            .child(heading(t, s.tr("内置规则"), 17.0).px(12.0))
            .child(builtins.px(12.0))
            .child(line(t))
            .child(
                row()
                    .px(12.0)
                    .center_y()
                    .justify_between()
                    .child(heading(t, s.tr("自定义关键词"), 17.0))
                    .child(
                        icon_button(t, s.tr("添加关键词"), "PlusCircle", |s| {
                            request_keyword(s, json!("new"))
                        })
                        .disabled(busy || words.len() >= 100),
                    ),
            )
            .child(list),
    )
}

fn keyword_editor(s: &State, t: Theme, busy: bool) -> El {
    let original = keyword_original(s);
    let draft = s.field_text(KEYWORD).trim();
    let dirty = draft != original;
    let issue = keyword_issue(draft, &keywords(s), selected_keyword(s));
    let mut pane = col().w_full().min_w(0.0).gap(12.0).px(30.0).py(24.0);
    if s.dialog_value["selected"].is_null() {
        pane = pane.child(
            col()
                .grow(1.0)
                .items_center()
                .justify_center()
                .gap(12.0)
                .child(icon("ShieldCheck", 36.0, t.muted, false))
                .child(heading(t, s.tr("只保留你需要的内容"), 19.0))
                .child(copy(
                    t,
                    s.tr("内置规则仅识别独立凭据，普通文章中提及 password 不会被过滤。"),
                ))
                .child(
                    button(t, s.tr("添加关键词"), Button::Secondary, |s| {
                        request_keyword(s, json!("new"))
                    })
                    .disabled(busy),
                ),
        );
    } else {
        let title = if s.dialog_value["selected"] == "new" {
            s.tr("添加关键词")
        } else {
            original.into()
        };
        pane = pane
            .child(copy(t, s.tr("自定义关键词")))
            .child(heading(t, title, 22.0).max_lines(1))
            .child(copy(t, s.tr("复制的文本包含此关键词时匹配")))
            .child(strong(t, s.tr("关键词内容")))
            .child(
                field(s, t, KEYWORD, s.tr("输入要过滤的关键词"), false)
                    .w_full()
                    .disabled(busy)
                    .read_only(busy)
                    .on_submit(|s: &mut State, _| save_keyword(s)),
            )
            .child(copy(t, s.tr("按字面内容匹配，不区分英文字母大小写")));
        if let Some(issue) = issue.filter(|_| dirty) {
            pane = pane.child(label_text(s.tr(issue), 12.0, 500.0, t.danger));
        }
        let mut actions = row().w_full().center_y().gap(10.0);
        if selected_keyword(s).is_some() {
            actions = actions.child(
                button_icon(
                    t,
                    s.tr("删除关键词"),
                    Button::Danger,
                    "Trash",
                    delete_keyword,
                )
                .disabled(busy),
            );
        }
        pane = pane.child(
            actions.child(el().grow(1.0)).child(
                button(t, s.tr("保存更改"), Button::Primary, save_keyword)
                    .disabled(busy || !dirty || issue.is_some()),
            ),
        );
    }
    if let Some(error) = s.datum("capture:sensitive-error").as_str() {
        pane = pane.child(label_text(error, 13.0, 400.0, t.danger).wrap());
    } else if s.datum("capture:sensitive-saved").as_bool() == Some(true) {
        pane = pane.child(label_text(s.tr("设置已保存"), 13.0, 500.0, t.success));
    }
    if !s.dialog_value["pending"].is_null() {
        pane = pane.child(
            col()
                .padding(12.0)
                .gap(8.0)
                .radius(8.0)
                .fill(t.accent_soft)
                .child(copy(t, s.tr("有未保存的关键词修改。")))
                .child(
                    row()
                        .gap(7.0)
                        .child(button_tx(
                            t,
                            s.tr("继续编辑"),
                            Button::Secondary,
                            |s: &mut State, tx| {
                                s.dialog_value["pending"] = Value::Null;
                                tx.focus(KEYWORD, false);
                            },
                        ))
                        .child(button(t, s.tr("放弃更改"), Button::Danger, |s| {
                            select_keyword(s, s.dialog_value["pending"].clone());
                        })),
                ),
        );
    }
    scroller(pane)
}

pub(crate) fn dialog(s: &State, t: Theme) -> El {
    let settings = s.datum(SENSITIVE);
    let enabled = flag(settings, "enabled");
    let busy = flag(&s.dialog_value, "busy");
    let keep = flag(settings, "saveSensitive");
    let title = s.tr("编辑敏感内容规则");
    let panel_width = (t.width - 48.0).clamp(390.0, 944.0);
    let sidebar_width = (panel_width * 0.36).clamp(166.0, 324.0);
    let panel = col()
        .key("sensitive-rules-dialog")
        .sheet_in()
        .w(panel_width)
        .max_w((t.width - 24.0).max(0.0))
        .max_h((t.height - 48.0).max(0.0))
        .radius(12.0)
        .border(1.0, t.strong_border)
        .fill(t.raised)
        .clip_rounded(0.0)
        .role("dialog")
        .label(title.clone())
        .modal_trap()
        .child(
            row()
                .w_full()
                .px(28.0)
                .py(22.0)
                .gap(12.0)
                .center_y()
                .child(
                    col()
                        .grow(1.0)
                        .min_w(0.0)
                        .gap(5.0)
                        .child(heading(t, title, 23.0))
                        .child(copy(t, s.tr("决定哪些内容不进入剪贴板历史"))),
                )
                .child(strong(t, s.tr("启用过滤")))
                .child(
                    switch(t, s.tr("启用过滤"), enabled, move |s| {
                        save_sensitive(s, json!({"enabled":!enabled}), None)
                    })
                    .disabled(busy),
                )
                .child(
                    icon_button(t, s.tr("关闭规则编辑器"), "X", |s| {
                        escape(s);
                    })
                    .disabled(busy),
                ),
        )
        .child(line(t))
        .child(
            row()
                .w_full()
                .h(520.0)
                .min_h(0.0)
                .child(
                    keyword_sidebar(s, t, enabled, busy)
                        .w(sidebar_width)
                        .h_full(),
                )
                .child(el().w(1.0).h_full().fill(t.border))
                .child(keyword_editor(s, t, busy).grow(1.0).min_w(0.0).h_full()),
        )
        .child(line(t))
        .child(
            row()
                .w_full()
                .px(20.0)
                .py(13.0)
                .gap(10.0)
                .center_y()
                .child(
                    copy(t, s.tr("仅影响本机之后复制和编辑的内容"))
                        .grow(1.0)
                        .wrap(),
                )
                .child(copy(t, s.tr("匹配后的处理")))
                .child(picker(
                    t,
                    "sensitive-policy",
                    s.tr("匹配后的处理"),
                    if keep { "save" } else { "skip" }.into(),
                    vec![
                        ("skip".into(), s.tr("不保存到历史")),
                        ("save".into(), s.tr("保存并隐藏预览")),
                    ],
                    enabled && !busy,
                    |s, value| save_sensitive(s, json!({"saveSensitive":value == "save"}), None),
                ))
                .child(
                    button(t, s.tr("完成"), Button::Primary, |s| {
                        escape(s);
                    })
                    .disabled(busy),
                ),
        );
    let panel = if keep {
        panel.child(
            copy(t, s.tr("开启剪贴板同步时，保存的敏感内容仍会参与同步。"))
                .px(20.0)
                .pb(12.0),
        )
    } else {
        panel
    };
    col()
        .absolute(0.0, 0.0)
        .transition(rune::Transition::none())
        .w_full()
        .h_full()
        .fill(rune::hex("#1c1e25").unwrap().alpha(0.34))
        .items_center()
        .justify_center()
        .on_background_press(|s: &mut State| {
            escape(s);
        })
        .child(panel)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn keyword_settings(words: &[&str]) -> Value {
        json!({
            "enabled": true, "credentialAssignments": true, "bearerTokens": true,
            "privateKeys": false, "saveSensitive": false, "customKeywords": words,
        })
    }

    #[test]
    fn keyword_rules_match_host_limits_and_exclude_the_current_keyword() {
        assert_eq!(
            keyword_issue("Password", &["password"], None),
            Some("已存在相同的关键词。")
        );
        assert_eq!(keyword_issue("Password", &["password"], Some(0)), None);
        assert_eq!(keyword_issue("É", &["é"], None), None);
        assert_eq!(
            keyword_issue(&"签".repeat(86), &[], None),
            Some("关键词最多 256 字节。")
        );
        assert_eq!(
            keyword_issue("first\nsecond", &[], None),
            Some("关键词不能包含换行或控制字符。")
        );
        assert_eq!(
            keyword_issue("another", &["word"; 100], None),
            Some("最多可添加 100 个关键词。")
        );
    }

    #[test]
    fn close_and_failed_save_preserve_a_dirty_keyword_draft() {
        let mut s = State {
            modal: EDITOR,
            ..State::default()
        };
        s.store(SENSITIVE, keyword_settings(&["existing"]));
        select_keyword(&mut s, json!("new"));
        s.field(KEYWORD, "  confidential  ");
        assert!(escape(&mut s));
        assert_eq!(s.modal, EDITOR);
        assert_eq!(s.dialog_value["pending"], "close");
        save_keyword(&mut s);
        assert!(flag(&s.dialog_value, "busy"));
        reply(&mut s, "capture:sensitive", Err("Unavailable".into()));
        assert_eq!(s.field_text(KEYWORD), "  confidential  ");
        assert_eq!(keywords(&s), ["existing"]);
        save_keyword(&mut s);
        reply(
            &mut s,
            "capture:sensitive",
            Ok(keyword_settings(&["existing", "confidential"])),
        );
        assert_eq!(selected_keyword(&s), Some(1));
        assert_eq!(s.field_text(KEYWORD), "confidential");
        assert!(escape(&mut s));
        assert_eq!(s.modal, "");
    }

    #[test]
    fn failed_retention_request_keeps_the_saved_policy() {
        let mut s = State::default();
        reply(&mut s, "capture:retention-load", Ok(json!(365)));
        reply(&mut s, "capture:retention", Err("Unavailable".into()));
        assert_eq!(s.datum(RETENTION), &json!(365));
        assert_eq!(s.datum("capture:retention-error"), "Unavailable");
        reply(&mut s, "capture:retention", Ok(json!(0)));
        assert_eq!(s.datum(RETENTION), &json!(0));
        assert!(s.datum("capture:retention-error").is_null());
    }

    #[cfg(feature = "headless")]
    #[test]
    fn screenshot_test_dispatches_only_when_enabled() {
        let (tx, rx) = std::sync::mpsc::channel();
        let mut state = State {
            host: Host {
                requests: Some(tx),
                ..Host::default()
            },
            ..State::default()
        };
        state.capture_settings_tab("screenshot");
        let mut runtime = rune::Runtime::new(
            state,
            crate::main_window::view,
            (1180.0, 760.0),
            rune::Env::new(false, 1.0),
        );
        runtime.frame(0.0);
        let (x, y) = runtime
            .find("screenshot-test")
            .expect("test screenshot button");
        runtime.pointer_down(x, y);
        runtime.pointer_up(x, y);
        runtime.frame(0.005);
        assert!(!rx.try_iter().any(|request| matches!(request,crate::protocol::Request::Call { command,.. } if command == "start_screenshot_capture")));
        runtime
            .update(|state, _| state.store("settings", json!({"enhancedScreenshotEnabled":true})));
        runtime.frame(0.01);
        let (x, y) = runtime
            .find("screenshot-test")
            .expect("enabled screenshot button");
        runtime.pointer_down(x, y);
        runtime.pointer_up(x, y);
        runtime.frame(0.02);
        assert!(rx.try_iter().any(|request| matches!(request,crate::protocol::Request::Call { command,.. } if command == "start_screenshot_capture")));
    }
}
