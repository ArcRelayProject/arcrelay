use std::path::PathBuf;
use std::time::{Duration, Instant};

use rune::{El, FileDialogOptions, PopupMenu, TextEdit, TextStyle, Tx, col, el, row, text_input};
use serde_json::{Value, json};

use super::{
    Button, State, Theme, button, button_tx, card, copy, flag, heading, label_text, line, list,
    str_at, strong,
};

const CAPTURE_LABELS: [&str; 8] = [
    "三指向右",
    "三指向左",
    "三指向上",
    "三指向下",
    "四指向右",
    "四指向左",
    "四指向上",
    "四指向下",
];
const ACTIONS: [(&str, &str); 6] = [
    ("swipeLeft", "← 向左滑动"),
    ("swipeRight", "向右滑动 →"),
    ("swipeUp", "↑ 向上滑动"),
    ("swipeDown", "↓ 向下滑动"),
    ("pinchIn", "捏合"),
    ("pinchOut", "张开"),
];

#[derive(Default)]
enum Export {
    #[default]
    None,
    Clipboard,
    File(PathBuf),
}

pub(super) struct GestureDebug {
    visible: bool,
    pending: bool,
    cancel_pending_on_reply: bool,
    export_sequence: Option<u64>,
    stopping: bool,
    poll_pending: bool,
    sequence: u64,
    latest_snapshot: u64,
    last_poll: Option<Instant>,
    snapshot: Value,
    action_index: usize,
    test_label: TextEdit,
    duration: TextEdit,
    delay: TextEdit,
    amount: TextEdit,
    notes: TextEdit,
    reverse: bool,
    cancel_at_end: bool,
    consent: bool,
    exporting: bool,
    export: Export,
    report: Option<Value>,
    report_expanded: bool,
    copied: bool,
    error: String,
}

impl Default for GestureDebug {
    fn default() -> Self {
        Self {
            visible: false,
            pending: false,
            cancel_pending_on_reply: false,
            export_sequence: None,
            stopping: false,
            poll_pending: false,
            sequence: 0,
            latest_snapshot: 0,
            last_poll: None,
            snapshot: Value::Null,
            action_index: 0,
            test_label: TextEdit::new(CAPTURE_LABELS[0]),
            duration: TextEdit::new("500"),
            delay: TextEdit::new("1500"),
            amount: TextEdit::new("0.5"),
            notes: TextEdit::default(),
            reverse: false,
            cancel_at_end: false,
            consent: false,
            exporting: false,
            export: Export::None,
            report: None,
            report_expanded: false,
            copied: false,
            error: String::new(),
        }
    }
}

impl GestureDebug {
    fn next_tag(&mut self, operation: &str) -> String {
        self.sequence = self.sequence.wrapping_add(1);
        format!("gesture:{operation}:{}", self.sequence)
    }

    fn active(&self) -> bool {
        flag(&self.snapshot, "capturing")
            || flag(&self.snapshot, "injecting")
            || self.batches().iter().any(|batch| !flag(batch, "finished"))
    }

    fn available(&self) -> bool {
        flag(&self.snapshot, "available")
    }
    fn batches(&self) -> &[Value] {
        list(&self.snapshot["batches"])
    }
    fn busy(&self) -> bool {
        self.pending || self.stopping || self.exporting
    }
    fn batch_limit(&self) -> u64 {
        self.snapshot["batchLimit"].as_u64().unwrap_or(32)
    }
    fn at_batch_limit(&self) -> bool {
        self.batches().len() as u64 >= self.batch_limit()
    }

    fn apply(&mut self, sequence: u64, value: Value) {
        if sequence >= self.latest_snapshot {
            self.latest_snapshot = sequence;
            self.snapshot = value;
        }
    }
}

impl State {
    fn debug_form_frozen(&self) -> bool {
        self.gesture_debug.busy() || self.gesture_debug.active()
    }

    fn debug_sharing(&self) -> bool {
        flag(&self.datum("input")["configuration"], "inputSharingEnabled")
    }

    fn debug_can_start(&self) -> bool {
        let g = &self.gesture_debug;
        g.visible
            && g.available()
            && flag(&g.snapshot, "accessibilityGranted")
            && !self.debug_sharing()
            && !g.busy()
            && !flag(&g.snapshot, "injecting")
    }

    fn debug_select(&mut self, index: usize) {
        if self.debug_form_frozen() {
            return;
        }
        if let Some(label) = CAPTURE_LABELS.get(index) {
            let label = self.tr(label);
            self.gesture_debug.action_index = index;
            self.gesture_debug.test_label.replace_text(label);
        }
    }

    fn debug_refresh(&mut self) {
        let g = &mut self.gesture_debug;
        if g.visible
            && !g.pending
            && !g.stopping
            && !g.poll_pending
            && g.last_poll
                .is_none_or(|time| time.elapsed() >= Duration::from_millis(300))
        {
            g.poll_pending = true;
            g.last_poll = Some(Instant::now());
            let tag = g.next_tag("snapshot");
            self.call(tag, "get_gesture_debug_snapshot", Value::Null);
        }
    }

    fn debug_start(&mut self, suppress: bool) {
        let g = &self.gesture_debug;
        let label = g.test_label.text.trim();
        if !self.debug_can_start()
            || g.active()
            || g.at_batch_limit()
            || label.is_empty()
            || (suppress && !g.consent)
        {
            return;
        }
        self.debug_run(
            "start_gesture_debug_capture",
            json!({"label":label.chars().take(160).collect::<String>(),"suppress":suppress}),
        );
    }

    fn debug_trigger(&mut self, action: &str) {
        let g = &self.gesture_debug;
        if !self.debug_can_start()
            || flag(&g.snapshot, "suppressing")
            || (g.at_batch_limit() && !flag(&g.snapshot, "capturing"))
        {
            return;
        }
        let duration = g.duration.text.trim().parse::<u64>().ok();
        let delay = g.delay.text.trim().parse::<u64>().ok();
        let amount = g.amount.text.trim().parse::<f64>().ok();
        match (duration, delay, amount) {
            (Some(duration), Some(delay), Some(amount)) if (150..=2000).contains(&duration) && delay<=3000 && (0.05..=1.0).contains(&amount) => self.debug_run("trigger_gesture_debug",json!({"request":{
                "action":action,"durationMs":duration,"delayMs":delay,"amount":amount,"reverse":g.reverse,"cancelAtEnd":g.cancel_at_end,
            }})),
            _ => self.gesture_debug.error = "gesture parameters exceed experiment limits: duration 150–2000 ms, delay 0–3000 ms, magnitude 0.05–1.0".into(),
        }
    }

    fn debug_run(&mut self, command: &str, args: Value) {
        let g = &mut self.gesture_debug;
        if g.busy() {
            return;
        }
        g.pending = true;
        g.copied = false;
        g.report = None;
        g.error.clear();
        let tag = g.next_tag("command");
        self.call(tag, command, args);
    }

    fn debug_stop(&mut self, force: bool) {
        let g = &mut self.gesture_debug;
        if !g.stopping || force {
            g.stopping = true;
            let tag = g.next_tag("stop");
            self.call(tag, "stop_gesture_debug", Value::Null);
        }
    }

    fn debug_export(&mut self, export: Export) {
        let g = &mut self.gesture_debug;
        if !g.visible || g.batches().is_empty() || g.active() || g.busy() {
            return;
        }
        g.export = export;
        g.exporting = true;
        g.copied = false;
        g.error.clear();
        let tag = g.next_tag("report");
        g.export_sequence = Some(g.sequence);
        self.call(tag, "get_gesture_debug_report", Value::Null);
    }

    fn debug_choose_export(&mut self, tx: &mut Tx) {
        let title = self.tr("下载 .txt");
        tx.save_file(
            FileDialogOptions {
                title,
                file_name: Some("arcrelay-gesture-debug.txt".into()),
                ..FileDialogOptions::default()
            },
            |s: &mut State, result, _| match result {
                Ok(Some(path)) => s.debug_export(Export::File(path)),
                Ok(None) => {}
                Err(error) => s.gesture_debug.error = error.to_string(),
            },
        );
    }

    pub(super) fn debug_event(&mut self, name: &str, _: Value) {
        match name {
            "shown" => {
                if !self.gesture_debug.visible {
                    self.gesture_debug.visible = true;
                    self.gesture_debug.last_poll = None;
                    self.debug_select(0);
                }
                self.debug_refresh();
            }
            "hidden" if self.gesture_debug.visible => {
                self.gesture_debug.visible = false;
                self.gesture_debug.consent = false;
                self.gesture_debug.report = None;
                self.gesture_debug.export = Export::None;
                self.gesture_debug.exporting = false;
                self.gesture_debug.export_sequence = None;
                self.gesture_debug.cancel_pending_on_reply = self.gesture_debug.pending;
                self.debug_stop(true);
            }
            "tick" => self.debug_refresh(),
            _ => {}
        }
    }

    pub(super) fn debug_reply(&mut self, tag: &str, result: Result<Value, String>) {
        let tag = tag.strip_prefix("gesture:").unwrap_or(tag);
        let Some((kind, sequence)) = tag.split_once(':') else {
            return;
        };
        let Ok(sequence) = sequence.parse::<u64>() else {
            return;
        };
        let copy_error = (kind == "copy" && result.is_err()).then(|| {
            self.tr("无法自动复制，报告已生成，请展开下方 TXT 报告手动复制，或下载文件。")
        });
        let g = &mut self.gesture_debug;
        if matches!(kind, "report" | "copy") && g.export_sequence != Some(sequence) {
            return;
        }
        match kind {
            "snapshot" => g.poll_pending = false,
            "command" => g.pending = false,
            "stop" => g.stopping = false,
            "report" | "copy" => {
                g.exporting = false;
                g.export_sequence = None;
            }
            _ => {}
        }
        if kind == "command" && std::mem::take(&mut g.cancel_pending_on_reply) {
            self.debug_stop(true);
            return;
        }
        if !g.visible {
            return;
        }
        let value = match result {
            Ok(value) => value,
            Err(error) => {
                g.error = copy_error.unwrap_or(error);
                return;
            }
        };
        match kind {
            "snapshot" | "command" | "stop" => g.apply(sequence, value),
            "copy" => g.copied = true,
            "report" => {
                let notes: String = g.notes.text.chars().take(4000).collect();
                let text = report(&value, &notes);
                g.report = Some(value);
                match std::mem::take(&mut g.export) {
                    Export::None => {}
                    Export::Clipboard => {
                        g.exporting = true;
                        let tag = g.next_tag("copy");
                        g.export_sequence = Some(g.sequence);
                        self.call(tag, "clipboard_copy_text", json!({"content":text}));
                    }
                    Export::File(path) => {
                        if let Err(error) = std::fs::write(path, text) {
                            g.error = error.to_string();
                        }
                    }
                }
            }
            _ => {}
        }
    }

    pub(super) fn debug_view(&self, t: Theme) -> El {
        let g = &self.gesture_debug;
        let snapshot = &g.snapshot;
        let mut root = col().w_full().gap(16.0).pb(28.0)
            .child(card(t).w_full().padding(15.0).gap(7.0)
                .fill(rune::hex("#c88b30").unwrap().alpha(0.13))
                .child(strong(t,self.tr("实验接口 · 仅本机 · 不接入跨设备传输")))
                .child(copy(t,self.tr("使用未公开的 macOS 系统手势事件，可能无效或方向相反。先关闭通用控制及其他手势工具，准备至少两个桌面。这里不检测原始触点，也不能可靠区分三指和四指。")))
                .child(copy(t,format!("{} ⌘⌥⇧ Esc。",self.tr("只读观测不会阻止本机动作；拦截最多 10 秒。离开本页会停止。紧急释放：")))));
        if snapshot.is_null() || !g.available() {
            root = root.child(notice(
                t,
                self.tr(if snapshot.is_null() {
                    "正在读取本机实验状态…"
                } else {
                    "此实验仅支持 macOS 应用，当前平台不可用；不限制 debug／release 构建。"
                }),
            ));
        }
        if self.debug_sharing() {
            root = root.child(notice(
                t,
                self.tr("请返回并关闭正式跨屏输入，再开始本机实验。无需取消配对或删除布局。"),
            ));
        }
        if g.available() && !flag(snapshot, "accessibilityGranted") {
            root = root.child(
                card(t)
                    .w_full()
                    .padding(14.0)
                    .gap(9.0)
                    .child(copy(t, self.tr("当前 ArcRelay 应用尚未获得辅助功能权限。")))
                    .child(button(
                        t,
                        self.tr("打开权限设置"),
                        Button::Secondary,
                        |s| {
                            let tag = s.gesture_debug.next_tag("permission");
                            s.call(tag, "open_input_permission_settings", Value::Null);
                        },
                    )),
            );
        }
        if !g.error.is_empty() {
            root = root.child(error(t, &g.error));
        }
        let capture = if flag(snapshot, "capturing") {
            format!(
                "{} · {}s",
                self.tr(if flag(snapshot, "suppressing") {
                    "拦截"
                } else {
                    "只读"
                }),
                n(snapshot, "remainingMs").div_ceil(1000)
            )
        } else {
            self.tr("已停止")
        };
        root = root.child(
            row()
                .w_full()
                .gap(12.0)
                .center_y()
                .flex_wrap()
                .child(copy(
                    t,
                    format!("macOS {}", fallback(str_at(snapshot, "osVersion"))),
                ))
                .child(copy(t, format!("{} {capture}", self.tr("采集"))))
                .child(copy(
                    t,
                    format!(
                        "{} {}",
                        self.tr("合成"),
                        self.tr(if flag(snapshot, "injecting") {
                            "等待／执行中"
                        } else {
                            "空闲"
                        })
                    ),
                ))
                .child(el().grow(1.0))
                .child(
                    button(
                        t,
                        self.tr(if g.stopping {
                            "正在停止…"
                        } else {
                            "立即停止全部实验"
                        }),
                        Button::Danger,
                        |s| s.debug_stop(false),
                    )
                    .disabled(g.stopping),
                ),
        );
        let panels = if t.narrow { col() } else { row() };
        root.child(
            panels
                .w_full()
                .gap(16.0)
                .child(capture_panel(self, t))
                .child(injection_panel(self, t)),
        )
        .child(event_panel(self, t))
        .child(report_panel(self, t))
    }
}

fn fallback(s: &str) -> &str {
    if s.is_empty() { "—" } else { s }
}
fn n(v: &Value, key: &str) -> u64 {
    v[key].as_u64().unwrap_or(0)
}

fn notice(t: Theme, message: impl Into<String>) -> El {
    card(t)
        .w_full()
        .padding(13.0)
        .fill(t.sunken)
        .child(copy(t, message))
}

fn error(t: Theme, message: impl Into<String>) -> El {
    card(t)
        .w_full()
        .padding(13.0)
        .fill(t.danger.alpha(0.10))
        .border(1.0, t.danger.alpha(0.20))
        .child(label_text(message, 13.0, 500.0, t.danger).w_full().wrap())
}

fn lab_card(t: Theme, title: impl Into<String>) -> El {
    card(t)
        .grow(1.0)
        .min_w(0.0)
        .padding(18.0)
        .gap(10.0)
        .child(heading(t, title, 16.0))
}

enum FieldMode {
    Single,
    Multiline,
    Frozen,
}

fn field(
    t: Theme,
    key: &'static str,
    label: String,
    placeholder: String,
    model: &TextEdit,
    mode: FieldMode,
    bind: for<'a> fn(&'a mut State) -> &'a mut TextEdit,
) -> El {
    let multiline = matches!(mode, FieldMode::Multiline);
    let input = text_input(model, TextStyle::new(13.0, 400.0))
        .key(key)
        .label(label.clone())
        .placeholder(placeholder, t.muted)
        .w_full()
        .min_w(0.0)
        .h(if multiline { 76.0 } else { 35.0 })
        .px(8.0)
        .color(t.text)
        .fill(t.raised)
        .radius(8.0)
        .border(1.0, t.strong_border)
        .focus_border(t.accent)
        .on_edit(bind)
        .disabled(matches!(mode, FieldMode::Frozen));
    let input = if multiline {
        input.py(6.0).wrap().return_inserts_newline(true)
    } else {
        input.single_line().align_y(rune::Align::Center)
    };
    col()
        .min_w(0.0)
        .grow(1.0)
        .gap(5.0)
        .child(copy(t, label))
        .child(input)
}

fn check(t: Theme, title: String, checked: bool, action: impl Fn(&mut State) + 'static) -> El {
    row()
        .gap(7.0)
        .center_y()
        .focusable(true)
        .role("checkbox")
        .checked(checked)
        .on_press(action)
        .child(
            el().size(15.0, 15.0)
                .shrink_by(0.0)
                .radius(4.0)
                .border(1.0, if checked { t.accent } else { t.strong_border })
                .fill(if checked { t.accent } else { t.raised })
                .center()
                .child(label_text(
                    if checked { "✓" } else { "" },
                    11.0,
                    700.0,
                    rune::Color::WHITE,
                )),
        )
        .child(copy(t, title))
}

fn capture_panel(s: &State, t: Theme) -> El {
    let g = &s.gesture_debug;
    let can_start = s.debug_can_start()
        && !g.active()
        && !g.at_batch_limit()
        && !g.test_label.text.trim().is_empty();
    let frozen = s.debug_form_frozen();
    let action_name = format!(
        "{} · {}  ⌄",
        g.action_index + 1,
        s.tr(CAPTURE_LABELS[g.action_index])
    );
    lab_card(t,s.tr("1 · 观测真实手势"))
        .child(copy(t,s.tr("在触控板上做三指／四指手势，观察是否收到 type 29 / 30。未收到事件也请记录；它不等于触控板没有检测到手指。")))
        .child(col().gap(5.0).child(copy(t,s.tr("八动作快捷标签（人工指定）")))
            .child(button_tx(t,action_name,Button::Secondary,|s,tx| {
                let entries = CAPTURE_LABELS.iter().enumerate().map(|(i,title)|(i.to_string(),format!("{} · {}",i+1,s.tr(title))));
                tx.popup_menu(PopupMenu::picker(entries,&s.gesture_debug.action_index.to_string()),"gesture-label-picker",|s: &mut State,choice,_| {
                    if let Some(index)=choice.and_then(|value|value.parse().ok()){ s.debug_select(index); }
                });
            }).key("gesture-label-picker").disabled(frozen)))
        .child(field(t,"gesture-label",s.tr("本次动作标签（开始时固定保存）"),s.tr("例如：四指上滑，Mission Control"),&g.test_label,if frozen {FieldMode::Frozen} else {FieldMode::Single},|s|&mut s.gesture_debug.test_label))
        .child(row().w_full().gap(8.0).flex_wrap()
            .child(button(t,s.tr("只读观测 · 120 秒"),Button::Primary,|s|s.debug_start(false)).disabled(!can_start))
            .child(button(t,s.tr("拦截系统手势 · 10 秒"),Button::Secondary,|s|s.debug_start(true)).disabled(!can_start || !g.consent))
            .child(button(t,s.tr("下一动作 →"),Button::Secondary,|s|s.debug_select(s.gesture_debug.action_index+1)).disabled(frozen || g.action_index+1>=CAPTURE_LABELS.len())))
        .child(check(t,s.tr("我理解拦截会暂时阻止本机系统滑动／捏合"),g.consent,|s|s.gesture_debug.consent = !s.gesture_debug.consent))
        .child(copy(t,s.tr("每次开始都会新增一个编号试次并保留旧记录。建议每次只做标签对应的一个动作，停止后点「下一动作」再开始；八次完成后一起导出。不自动识别手指数或动作个数。")))
        .child(label_text(s.tr("可以切到其他应用测试全局采集。窗口失焦不会停止；关闭窗口或离开本页会停止。标签仅标记该试次的意图。"),11.0,400.0,t.muted).w_full().wrap())
}

fn injection_panel(s: &State, t: Theme) -> El {
    let g = &s.gesture_debug;
    let frozen = !s.debug_can_start()
        || flag(&g.snapshot, "suppressing")
        || (g.at_batch_limit() && !flag(&g.snapshot, "capturing"));
    let actions = col()
        .w_full()
        .gap(8.0)
        .children(ACTIONS.as_chunks::<3>().0.iter().map(|items| {
            row()
                .w_full()
                .gap(8.0)
                .children(items.iter().map(|&(action, title)| {
                    button(t, s.tr(title), Button::Secondary, move |s| {
                        s.debug_trigger(action)
                    })
                    .grow(1.0)
                    .min_w(0.0)
                    .disabled(frozen)
                }))
        }));
    lab_card(t,s.tr("2 · 手动合成系统手势"))
        .child(copy(t,s.tr("点击后在本机投递 DockSwipe 序列。左右用于测试桌面切换，上下用于 Mission Control／App Exposé，捏合用于系统级动作，不是应用内缩放。")))
        .child(row().w_full().gap(8.0)
            .child(field(t,"gesture-duration",s.tr("时长（ms）"),"150–2000".into(),&g.duration,FieldMode::Single,|s|&mut s.gesture_debug.duration))
            .child(field(t,"gesture-delay",s.tr("延迟（ms）"),"0–3000".into(),&g.delay,FieldMode::Single,|s|&mut s.gesture_debug.delay))
            .child(field(t,"gesture-amount",s.tr("幅度"),"0.05–1.0".into(),&g.amount,FieldMode::Single,|s|&mut s.gesture_debug.amount)))
        .child(row().w_full().gap(10.0).center_y().flex_wrap()
            .child(check(t,s.tr("反转方向"),g.reverse,|s|s.gesture_debug.reverse = !s.gesture_debug.reverse))
            .child(check(t,s.tr("结束时取消（测试回退）"),g.cancel_at_end,|s|s.gesture_debug.cancel_at_end = !s.gesture_debug.cancel_at_end)))
        .child(actions)
        .child(label_text(s.tr("只实现 macOS ≤ 26 的 legacy 格式；方向和具体动作受系统设置影响。合成与拦截不能同时运行，可与只读观测并行。"),11.0,400.0,t.muted).w_full().wrap())
}

fn cells(t: Theme, columns: &[String], header: bool) -> El {
    let mut view = row()
        .w_full()
        .items_stretch()
        .gap(6.0)
        .px(8.0)
        .py(6.0)
        .fill(if header { t.sunken } else { t.raised });
    for (index, text) in columns.iter().enumerate() {
        view = view.child(
            label_text(
                text,
                12.0,
                if header { 650.0 } else { 400.0 },
                if header { t.secondary } else { t.text },
            )
            .grow(if index == 0 || index == 2 { 2.0 } else { 1.0 })
            .min_w(0.0)
            .wrap(),
        );
    }
    view
}

fn batch_mode(value: &Value) -> &str {
    match str_at(value, "mode") {
        "intercept" => "拦截",
        "observe" => "只读",
        _ => "合成",
    }
}

fn event_panel(s: &State, t: Theme) -> El {
    let g = &s.gesture_debug;
    let snapshot = &g.snapshot;
    let mut body=lab_card(t,s.tr("试次与事件记录"))
        .child(row().w_full().center_y().gap(10.0)
            .child(copy(t,format!("{} {} / {} {} {} {} {} {} {} {} {} {}",
                s.tr("已记录"),g.batches().len(),g.batch_limit(),s.tr("次 · 共"),n(snapshot,"totalSamples"),s.tr("条 · 标记汇总"),n(snapshot,"markerSamples"),
                s.tr("条 · 争锁丢失"),n(snapshot,"droppedSamples"),s.tr("条 · 容量拒收"),n(snapshot,"capacityDroppedSamples"),s.tr("条 · 覆盖 0 条"))).grow(1.0).min_w(0.0))
            .child(button(t,s.tr("清空全部试次"),Button::Secondary,|s|s.debug_run("clear_gesture_debug",Value::Null)).disabled(!g.available() || g.busy() || g.active())))
        .child(copy(t,format!("{} {} {}",s.tr("每个试次保留最多"),snapshot["sampleLimit"].as_u64().unwrap_or(8192),
            s.tr("条非标记事件，达到上限会停止，不覆盖已有记录。导出包含所有试次；下方实时事件仅展示最近试次的最后 60 条。"))));
    if g.at_batch_limit() {
        body = body.child(notice(t, s.tr("试次已满，请先导出，再清空记录以继续。")));
    }
    if n(snapshot, "droppedSamples") > 0 || n(snapshot, "capacityDroppedSamples") > 0 {
        body = body.child(error(
            t,
            s.tr("存在丢失事件，不能保证序列完整。报告将保留丢失计数，请勿将其视为完整采集。"),
        ));
    }
    let mut batches = col()
        .w_full()
        .border(1.0, t.border)
        .radius(7.0)
        .child(cells(
            t,
            &[
                "试次 / 手动标签",
                "模式",
                "事件 / 标记",
                "争锁丢失 / 容量拒收",
                "状态",
            ]
            .map(|key| s.tr(key)),
            true,
        ));
    if g.batches().is_empty() {
        batches = batches.child(notice(
            t,
            s.tr("尚无试次。每次开始采集会自动编号，即使没有事件也会保留该试次。"),
        ));
    }
    for batch in g.batches() {
        let status = if flag(batch, "finished") {
            "已结束"
        } else {
            "进行中"
        };
        batches = batches.child(line(t)).child(cells(
            t,
            &[
                format!("#{} · {}", n(batch, "id"), str_at(batch, "label")),
                s.tr(batch_mode(batch)),
                format!(
                    "{} / {}",
                    n(batch, "retainedSamples"),
                    n(batch, "markerSamples")
                ),
                format!(
                    "{} / {}",
                    n(batch, "droppedSamples"),
                    n(batch, "capacityDroppedSamples")
                ),
                format!(
                    "{}\n{}",
                    s.tr(status),
                    fallback(str_at(batch, "stopReason"))
                ),
            ],
            false,
        ));
    }
    let mut events = col()
        .w_full()
        .border(1.0, t.border)
        .radius(7.0)
        .child(cells(
            t,
            &[
                "试次 / # / ms",
                "来源",
                "手势 / 类型",
                "阶段",
                "进度",
                "速度 X / Y",
                "结果",
            ]
            .map(|key| s.tr(key)),
            true,
        ));
    let samples = list(&snapshot["samples"]);
    if samples.is_empty() {
        events = events.child(notice(
            t,
            s.tr("暂无事件。开始观测后，在触控板上做系统手势。"),
        ));
    }
    for sample in samples.iter().rev().take(60) {
        let dock = is_dock_swipe(sample);
        let source = str_at(sample, "source");
        let phase = sample["phase"].as_i64().unwrap_or_default();
        let direction = if dock {
            format!(" / axis {}", n(sample, "motion"))
        } else {
            s.tr(" / 原始字段见报告")
        };
        let kind = format!(
            "{}\n{} / {}{direction}",
            s.tr(gesture_name(sample)),
            n(sample, "eventType"),
            sample["subtype"]
        );
        let stage = if dock {
            phase_label(s, phase)
        } else {
            s.tr("未解码")
        };
        let outcome = s.tr(if flag(sample, "suppressed") {
            "已拦截"
        } else if source == "posted" {
            "待人工确认"
        } else {
            "未拦截"
        });
        events = events.child(line(t)).child(cells(
            t,
            &[
                format!(
                    "{} / {}\n{} ms",
                    n(sample, "batchId"),
                    n(sample, "id"),
                    n(sample, "elapsedMs")
                ),
                source.to_owned(),
                kind,
                format!("{stage}\nf132: {phase}"),
                if dock {
                    format!("{:.4}", sample["progress"].as_f64().unwrap_or_default())
                } else {
                    "—".into()
                },
                if dock {
                    format!(
                        "{:.3} / {:.3}",
                        sample["velocityX"].as_f64().unwrap_or_default(),
                        sample["velocityY"].as_f64().unwrap_or_default()
                    )
                } else {
                    "—".into()
                },
                outcome,
            ],
            false,
        ));
    }
    let message = str_at(snapshot, "message");
    body.child(batches)
        .child(copy(
            t,
            if message.is_empty() {
                s.tr("尚未开始采集。")
            } else {
                message.to_owned()
            },
        ))
        .child(copy(
            t,
            format!(
                "tap {} posted {}",
                s.tr("= 已观测（可能包含合成）；"),
                s.tr("= 仅已投递。后者不证明动作执行成功。")
            ),
        ))
        .child(events)
}

fn report_panel(s: &State, t: Theme) -> El {
    let g = &s.gesture_debug;
    let disabled = g.busy() || g.active() || g.batches().is_empty();
    let mut panel=lab_card(t,s.tr("测试结论与报告"))
        .child(field(t,"gesture-notes",s.tr("实际观察"),s.tr("实际手指数／系统设置；是否采到；是否拦截；是否切换；方向是否正确；动画是否跟随；取消后是否恢复。"),&g.notes,FieldMode::Multiline,|s|&mut s.gesture_debug.notes))
        .child(row().gap(10.0).flex_wrap().center_y()
            .child(button(t,s.tr(if g.exporting {"正在导出…"} else if g.copied {"已复制（可再次复制）"} else {"复制 TXT 报告"}),Button::Secondary,|s|s.debug_export(Export::Clipboard)).disabled(disabled))
            .child(button_tx(t,s.tr("下载 .txt"),Button::Secondary,State::debug_choose_export).disabled(disabled)))
        .child(copy(t,s.tr("先停止实验再导出；包含全部编号试次和事件，表格使用紧凑 CSV，不再重复 JSON 字段名。仅在点击时复制／下载，不自动保存或上传。")))
        .child(button(t,s.tr("查看已生成的 TXT 报告／手动复制"),Button::Quiet,|s|s.gesture_debug.report_expanded = !s.gesture_debug.report_expanded).expanded(g.report_expanded));
    if g.report_expanded {
        let report = g
            .report
            .as_ref()
            .map(|value| report(value, &g.notes.text))
            .unwrap_or_else(|| s.tr("停止实验后，点击复制或下载生成完整报告。"));
        panel = panel.child(
            col()
                .w_full()
                .h(195.0)
                .scroll(rune::ScrollSpec::default())
                .fill(t.sunken)
                .radius(8.0)
                .child(
                    label_text(report, 11.0, 400.0, t.secondary)
                        .font(TextStyle::new(11.0, 400.0).mono())
                        .w_full()
                        .padding(9.0)
                        .wrap()
                        .selectable(true),
                ),
        );
    }
    panel
}

fn is_dock_swipe(sample: &Value) -> bool {
    n(sample, "eventType") == 30 && n(sample, "subtype") == 23
}
fn gesture_name(sample: &Value) -> &'static str {
    if is_dock_swipe(sample) {
        return match n(sample, "motion") {
            1 => "系统水平滑动",
            2 => "系统垂直滑动",
            3 => "系统捏合／张开",
            _ => "DockSwipe（未知轴）",
        };
    }
    if n(sample, "eventType") == 29 {
        match n(sample, "subtype") {
            0 => return "手势伴随标记",
            5 => return "旋转",
            8 => return "缩放",
            22 => return "智能缩放",
            _ => {}
        }
    }
    "其他原生手势"
}
fn phase_label(s: &State, phase: i64) -> String {
    s.tr(match phase {
        0 => "—",
        1 => "开始",
        2 => "变化",
        4 => "结束",
        8 => "取消",
        128 => "可能开始",
        _ => return format!("{} ({phase})", s.tr("未知")),
    })
}

fn csv(value: &Value) -> String {
    let value = match value {
        Value::Bool(value) => {
            if *value {
                "1".into()
            } else {
                "0".into()
            }
        }
        Value::Number(value) if value.is_f64() => value
            .as_f64()
            .filter(|v| v.is_finite())
            .map(|v| {
                if v.fract() == 0.0 {
                    v.to_string()
                } else {
                    format!("{v:.8e}").parse::<f64>().unwrap_or(v).to_string()
                }
            })
            .unwrap_or_default(),
        Value::Number(value) => value.to_string(),
        Value::String(value) => value.clone(),
        _ => String::new(),
    };
    if value.contains([',', '"', '\r', '\n']) {
        format!("\"{}\"", value.replace('"', "\"\""))
    } else {
        value
    }
}

fn append_row(text: &mut String, values: impl IntoIterator<Item = Value>) {
    text.push('\n');
    let mut values = values.into_iter();
    if let Some(first) = values.next() {
        text.push_str(&csv(&first));
    }
    for cell in values {
        text.push(',');
        text.push_str(&csv(&cell));
    }
}

fn report(value: &Value, notes: &str) -> String {
    let mut text = String::from("arcrelay-gesture-debug-v2 (TXT; tables=CSV)");
    append_row(&mut text, [json!("os"), value["osVersion"].clone()]);
    append_row(&mut text, [json!("observations"), json!(notes)]);
    text.push_str(concat!("\n说明: label/手指数为人工填写；一个 batch 是一次点击开始，并非自动识别的手势。",
        "\nt=tap(可能含合成); p=posted(不代表动作成功); ms=距该试次开始; blocked=已拦截。",
        "\ni/d列为原生字段编号；仅 type=30,subtype=23 可将 i123/i132/d124/d129/d130 解释为轴/阶段/进度/速度。",
        "\n标记29/0只统计；busyLost=回调争锁丢失; capacityLost=容量拒收; overwritten=0(不覆盖); 任一丢失>0不保证序列完整。",
        "\n整数原样，浮点最多9位有效数字；triggers只列实际请求，不使用页面当前选项推断已执行。",
        "\n\n[batches]\nbatch,label,mode,ms,finished,total,retained,markers,blockedMarkers,busyLost,capacityLost,overwritten,stop"));
    let batches = list(&value["batches"]);
    for item in batches {
        let b = &item["batch"];
        append_row(
            &mut text,
            [
                "id",
                "label",
                "mode",
                "elapsedMs",
                "finished",
                "totalSamples",
                "retainedSamples",
                "markerSamples",
                "suppressedMarkers",
                "droppedSamples",
                "capacityDroppedSamples",
                "overwritten",
                "stopReason",
            ]
            .map(|key| {
                if key == "overwritten" {
                    json!(0)
                } else {
                    b[key].clone()
                }
            }),
        );
    }
    if batches
        .iter()
        .any(|b| !list(&b["batch"]["triggers"]).is_empty())
    {
        text.push_str(
            "\n\n[triggers]\nbatch,ms,action,durationMs,delayMs,amount,reverse,cancelAtEnd",
        );
        for b in batches {
            for t in list(&b["batch"]["triggers"]) {
                append_row(
                    &mut text,
                    [b["batch"]["id"].clone(), t["elapsedMs"].clone()]
                        .into_iter()
                        .chain(
                            [
                                "action",
                                "durationMs",
                                "delayMs",
                                "amount",
                                "reverse",
                                "cancelAtEnd",
                            ]
                            .map(|key| t["request"][key].clone()),
                        ),
                );
            }
        }
    }
    text.push_str("\n\n[events]\nbatch,id,ms,src,type,subtype,i123,i132,d124,d129,d130,d113,d114,i115,blocked");
    for item in batches {
        for sample in list(&item["samples"]) {
            let source = match str_at(sample, "source") {
                "tap" => "t",
                "posted" => "p",
                other => other,
            };
            append_row(
                &mut text,
                [
                    "batchId",
                    "id",
                    "elapsedMs",
                    "source",
                    "eventType",
                    "subtype",
                    "motion",
                    "phase",
                    "progress",
                    "velocityX",
                    "velocityY",
                    "magnification",
                    "rotation",
                    "swipeMask",
                    "suppressed",
                ]
                .map(|key| {
                    if key == "source" {
                        json!(source)
                    } else {
                        sample[key].clone()
                    }
                }),
            );
        }
    }
    text
}

#[cfg(test)]
mod tests {
    use super::*;

    #[cfg(feature = "headless")]
    #[test]
    fn capture_populated_editor_and_gesture_panels() {
        use crate::auxiliary;
        use rune::{AnyWindowSpec, AppSpec, WindowSpec};
        let Some(out) = std::env::var_os("ARCRELAY_RUNE_AUX_SCREENSHOTS") else {
            return;
        };
        let out = std::path::PathBuf::from(out);
        std::fs::create_dir_all(&out).unwrap();
        for (scene, label, size) in [
            (
                "clipboard-editor-text",
                "clipboard-editor-100",
                (1100.0, 760.0),
            ),
            (
                "clipboard-editor-image",
                "clipboard-editor-101",
                (1100.0, 760.0),
            ),
            (
                "continuous-paste-hud",
                "continuous-paste-hud",
                (320.0, 92.0),
            ),
            ("gestures", "main", (1180.0, 940.0)),
        ] {
            let path = out.join(format!("{scene}.png"));
            let args = vec![
                "--at".into(),
                "1.0".into(),
                "--snap".to_owned(),
                path.display().to_string(),
                "--tree".into(),
                out.join(format!("{scene}.json")).display().to_string(),
            ];
            let window = move |_: &[rune::Display]| {
                let win: AnyWindowSpec = if scene == "gestures" {
                    let mut state = State {
                        input_tab: "gestures",
                        ..State::default()
                    };
                    state.shown(json!({"page":"input"}));
                    state.reply(
                        "settings".into(),
                        Ok(json!({"theme":"light","language":"zhCn"})),
                    );
                    state.reply("gesture:snapshot:1".into(),Ok(json!({"available":true,"accessibilityGranted":true,"osVersion":"26.1","capturing":false,"totalSamples":1,"batchLimit":32,"batches":[
                        {"id":1,"label":"三指向右","mode":"observe","finished":true,"retainedSamples":1,"markerSamples":0,"stopReason":"stopped"}],"samples":[
                        {"batchId":1,"id":1,"source":"tap","eventType":30,"subtype":23,"elapsedMs":1200,"motion":1,"phase":4,"progress":0.5,"velocityX":0.125}],"message":"采集已停止"})));
                    WindowSpec::from_app(
                        label,
                        AppSpec::new(label, size, State::default, super::super::view)
                            .with_state(state),
                    )
                    .into()
                } else {
                    let mut state = auxiliary::State::default();
                    state.label = label.into();
                    if scene == "continuous-paste-hud" {
                        state.shown(json!({"model":{"title":"连续粘贴","position":"⌥ V · 下一项 2 / 4","preview":"ArcRelay · 本地优先的设备协同","stopLabel":"停止连续粘贴","current":2,"total":4,"complete":false,"theme":"light"}}));
                    } else {
                        state.shown(Value::Null);
                        state.reply(
                            "settings".into(),
                            Ok(json!({"theme":"light","language":"zhCn"})),
                        );
                        let snapshot = if scene == "clipboard-editor-image" {
                            use base64::Engine;
                            let sample = include_bytes!(
                                "../../../frontend/src/assets/illustrations/gaze-calibration-monitor.png"
                            );
                            let image = base64::engine::general_purpose::STANDARD.encode(sample);
                            json!({"sourceId":101,"kind":"image","image":image,"plainCopy":false})
                        } else {
                            json!({"sourceId":100,"kind":"text","text":"# ArcRelay · 剪贴板工作台\n\n自动换行测试 · 用同一套鼠标和键盘在多台设备间工作。这里重复一段中英文文本来验证超出一行时的逻辑行号 alignment of wrapped logical line and subsequent lines. 这是一个长句，使用相同的宽度和编辑控件测试，原有换行保持不变。\n\n- 把文件发送到附近设备\n- 在设备之间同步剪贴板\n\n`ArcRelay` 会保留原始记录。\n","plainCopy":false})
                        };
                        state.reply("editor-snapshot".into(), Ok(snapshot));
                    }
                    WindowSpec::from_app(
                        label,
                        AppSpec::new(label, size, auxiliary::State::default, auxiliary::view)
                            .with_state(state),
                    )
                    .into()
                };
                vec![win]
            };
            rune::try_run_windows_with_args(rune::RunOptions::default(), args, window).unwrap();
            assert!(path.is_file(), "{scene} did not render");
        }
    }

    #[test]
    fn report_quotes_notes_and_keeps_raw_values_and_recorded_triggers() {
        let result = report(
            &json!({"osVersion":"26.1","batches":[{"batch":{"id":2,"label":"四指, 上","triggers":[{"elapsedMs":7,"request":{"action":"swipeUp","durationMs":500,"delayMs":1500,"amount":0.5,"reverse":false,"cancelAtEnd":true}}]},"samples":[{"batchId":2,"id":1,"source":"posted","eventType":30,"progress":1.814123456789e-8,"suppressed":true}]}]}),
            "A,\"B\"\nC",
        );
        assert!(result.contains("observations,\"A,\"\"B\"\"\nC\""));
        assert!(result.contains("2,7,swipeUp,500,1500,0.5,0,1"));
        assert!(result.contains("2,1,,p,30"));
        assert!(result.contains("0.0000000181412346"));
    }
}
