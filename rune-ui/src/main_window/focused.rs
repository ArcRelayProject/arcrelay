//! Focused applications share the suite's views and native IPC. Their sidebar
//! addresses those views directly, without entering hidden suite pages.
use super::*;

impl State {
    pub(crate) fn bind_host(&mut self, host: Host) {
        self.host = host;
        match self.host.product {
            Product::Clipboard => {
                self.page = Page::Settings;
                self.settings_tab = "clipboard";
            }
            Product::Input => {
                self.page = Page::Input;
                self.input_tab = "workspace";
            }
            Product::Suite => {}
        }
    }

    pub(super) fn can_open(&self, page: Page) -> bool {
        match self.host.product {
            Product::Suite => true,
            Product::Input => matches!(page, Page::Input | Page::Settings),
            Product::Clipboard => page == Page::Settings,
        }
    }

    pub(super) fn show_preferences(&mut self, tab: &'static str) {
        self.settings_tab = tab;
        self.data.remove("shortcut-capture");
        self.data.remove("preference-choice");
        self.navigate(Page::Settings);
    }

    pub(super) fn product_destination(&mut self, destination: Option<&str>) -> bool {
        match destination {
            Some("devices") => self.show_preferences("connection"),
            Some("settings" | "settings:about") => self.show_preferences("general"),
            Some("settings:clipboard") if self.host.product == Product::Clipboard => {
                self.show_preferences("clipboard")
            }
            Some("input") if self.host.product == Product::Input => self.navigate(Page::Input),
            _ => return false,
        }
        true
    }

    // Wait for the host's lease snapshot before requesting anything from a
    // module. A losing instance can activate the owner or request a switch.
    pub(super) fn input_active(&self) -> bool {
        self.host.product != Product::Clipboard
            && self.datum("settings").is_object()
            && self.datum("settings")["inputActive"]
                .as_bool()
                .unwrap_or(self.host.product == Product::Suite)
    }

    pub(super) fn clipboard_active(&self) -> bool {
        self.host.product != Product::Input
            && self.datum("settings").is_object()
            && self.datum("settings")["clipboardActive"]
                .as_bool()
                .unwrap_or(self.host.product == Product::Suite)
    }

    pub(super) fn restart_pending(&self) -> bool {
        let preferences = self.datum("settings");
        self.host.product == Product::Clipboard
            && self.clipboard_active()
            && preferences["clipboardNetworkEnabled"].is_boolean()
            && preferences["clipboardNetworkEnabled"] != preferences["clipboardSyncEnabled"]
    }

    pub(super) fn bilingual(&self, zh: &'static str, en: &'static str) -> &'static str {
        if self.tr("设置") == "设置" {
            zh
        } else {
            en
        }
    }

    fn select_input_section(&mut self, tab: &'static str) {
        if self.page == Page::Input {
            self.choose_input_section(tab);
        } else {
            self.input_tab = tab;
            self.navigate(Page::Input);
        }
    }

    fn confirm_management(&mut self, feature: &'static str) {
        self.ask(
            self.bilingual("改由当前应用管理？", "Manage in this app?"),
            self.bilingual(
                "将使用本应用独立的历史、设置及配对。请先退出另一应用，切换后当前应用将重启。",
                "This app uses separate history, settings and paired devices. Quit the other app first. This app will restart after switching.",
            ),
            move |s| s.call("claim-feature", "claim_product_feature", json!({"feature":feature})),
        );
    }

    fn confirm_history_import(&mut self) {
        self.ask(
            self.bilingual("导入历史并切换？", "Import history and switch?"),
            self.bilingual(
                "将原应用的历史、收藏和集合（可能含密钥）复制到当前应用。仅适用于还没有历史库的应用。请先退出原应用。原始数据会保留，网络同步需另行确认。切换后当前应用将重启。",
                "Copy history, favorites and collections, which may contain secret keys, into this app. This requires a new history database. Quit the other app first. Its data will be preserved. Network sync requires separate consent. This app will restart after switching.",
            ),
            |s| s.call("claim-feature", "claim_product_feature", json!({"feature":"clipboard","importHistory":true})),
        );
    }
}

pub(super) fn owner(s: &State, t: Theme, module: Product) -> El {
    if !s.datum("settings").is_object() {
        return el();
    }
    let (feature, symbol, name, message, action, command) = if module == Product::Input {
        (
            "input",
            "Keyboard",
            s.tr("跨屏输入"),
            s.bilingual(
                "这台电脑的键鼠共享已设置由另一个应用管理。",
                "Another app is configured to manage input sharing on this computer.",
            ),
            s.tr("进入跨屏输入"),
            "activate_input_owner",
        )
    } else {
        (
            "clipboard",
            "ClipboardText",
            s.tr("剪贴板"),
            s.bilingual(
                "这台电脑的剪贴板历史和快捷键已设置由另一个应用管理。",
                "Another app is configured to manage clipboard history and shortcuts on this computer.",
            ),
            s.bilingual("打开剪贴板", "Open Clipboard").to_owned(),
            "show_clipboard_window",
        )
    };
    let mut controls = row()
        .gap(10.)
        .child(button(t, action, Button::Primary, move |s| {
            s.retrieve(command)
        }))
        .child(
            button(
                t,
                s.bilingual("改由当前应用管理", "Manage in this app"),
                Button::Secondary,
                move |s| s.confirm_management(feature),
            )
            .key("claim-feature"),
        );
    if module == Product::Clipboard {
        controls = controls.child(
            button(
                t,
                s.bilingual("导入历史并切换", "Import history and switch"),
                Button::Secondary,
                State::confirm_history_import,
            )
            .key("claim-with-history"),
        );
    }
    col()
        .key("other-owner")
        .w_full()
        .py(30.)
        .items_center()
        .child(empty(t, symbol, name, message))
        .child(controls)
}

pub(super) fn restart_prompt(s: &State, t: Theme) -> El {
    let description = if flag(s.datum("settings"), "clipboardSyncEnabled") {
        s.bilingual(
            "重新启动后即可发现并配对设备。",
            "Restart to discover and pair devices.",
        )
    } else {
        s.bilingual(
            "重新启动以停止局域网服务。",
            "Restart to stop local network services.",
        )
    };
    card(t)
        .key("network-restart")
        .fill(t.accent_soft)
        .child(item_row(
            t,
            s.tr("重新启动"),
            description,
            button(t, s.tr("重新启动"), Button::Primary, |s| {
                s.retrieve("restart_product")
            }),
        ))
}

fn entry(
    t: Theme,
    key: &str,
    symbol: &str,
    label: String,
    selected: bool,
    pending: bool,
    action: impl Fn(&mut State) + 'static,
) -> El {
    let color = if selected { t.accent_text } else { t.secondary };
    let mut item = row()
        .key(format!("product-{key}"))
        .w_full()
        .h(42.)
        .gap(10.)
        .px(10.)
        .center_y()
        .radius(10.)
        .fill(if selected { t.accent_soft } else { t.sidebar })
        .hover(if selected { t.accent_soft } else { t.hover })
        .focus_ring(1.5, 2., t.accent)
        .role("button")
        .label(label.clone())
        .tab_index(0)
        .on_press(action)
        .child(icon(symbol, 19., color, selected))
        .child(
            label_text(label, 14., if selected { 650. } else { 460. }, color)
                .grow(1.)
                .min_w(0.)
                .max_lines(1),
        );
    if pending {
        item = item.child(dot(t.accent));
    }
    item
}

pub(super) fn sidebar(s: &State, t: Theme) -> El {
    let clipboard = s.host.product == Product::Clipboard;
    let mut nav = col().gap(4.);
    if clipboard {
        nav = nav
            .child(
                button_icon(
                    t,
                    s.bilingual("打开剪贴板", "Open Clipboard"),
                    Button::Primary,
                    "ClipboardText",
                    |s| s.retrieve("show_clipboard_window"),
                )
                .key("open-clipboard")
                .disabled(s.clipboard_active() && s.datum("settings")["clipboardEnabled"] == false),
            )
            .child(el().h(8.))
            .child(entry(
                t,
                "clipboard",
                "SlidersHorizontal",
                s.tr("剪贴板"),
                s.settings_tab == "clipboard",
                false,
                |s| s.show_preferences("clipboard"),
            ));
    } else {
        for (tab, label, symbol) in [
            ("workspace", "显示器布局", "Monitor"),
            ("overview", "概览", "SquaresFour"),
            ("keyboard", "键盘行为", "Keyboard"),
            ("settings", "跨屏输入设置", "SlidersHorizontal"),
            ("gestures", "多指手势实验", "Mouse"),
            ("diagnostics", "诊断与调试", "Info"),
        ] {
            if !s.input_active() && tab != "workspace" {
                continue;
            }
            nav = nav.child(entry(
                t,
                tab,
                symbol,
                s.tr(label),
                s.page == Page::Input && s.input_tab == tab,
                false,
                move |s| s.select_input_section(tab),
            ));
        }
        nav = nav.child(el().py(5.).child(line(t)));
    }
    for (key, title, symbol, pending) in [
        (
            "connection",
            "设备与连接",
            "DesktopTower",
            s.desktop["pendingPairing"].is_object(),
        ),
        (
            "general",
            "通用",
            "Gear",
            s.datum("update")["update"].is_object(),
        ),
    ] {
        nav = nav.child(entry(
            t,
            key,
            symbol,
            s.tr(title),
            s.page == Page::Settings && s.settings_tab == key,
            pending,
            move |s| s.show_preferences(key),
        ));
    }
    let online = flag(&s.desktop, "serverRunning");
    let status = if s.datum("settings").is_null() {
        String::new()
    } else if !s.clipboard_active() && !s.input_active() {
        s.bilingual("由另一应用管理", "Managed by another app")
            .to_owned()
    } else if clipboard && !flag(s.datum("settings"), "clipboardNetworkEnabled") {
        s.bilingual("仅本机", "Local only").to_owned()
    } else if online {
        s.tr("{count} 台设备已连接").replace(
            "{count}",
            &list(&s.desktop["connectedDevices"]).len().to_string(),
        )
    } else {
        s.tr("服务已停止")
    };

    col()
        .w(t.sidebar_width)
        .h_full()
        .min_h(0.)
        .fill(t.sidebar)
        .px(14.)
        .pt(16.)
        .pb(16.)
        .gap(16.)
        .child(
            row()
                .px(8.)
                .center_y()
                .gap(10.)
                .child(crate::motion::brand(logo(30.)))
                .child(
                    col()
                        .gap(2.)
                        .child(label_text("ArcRelay", 12., 540., t.muted))
                        .child(label_text(
                            if clipboard { "Clipboard" } else { "Input" },
                            18.,
                            680.,
                            t.text,
                        )),
                ),
        )
        .child(scroller(nav).grow(1.))
        .child(line(t))
        .child(if s.restart_pending() {
            button(
                t,
                s.bilingual("重新启动以应用更改", "Restart to apply"),
                Button::Secondary,
                |s| s.retrieve("restart_product"),
            )
            .key("apply-network-change")
        } else {
            row()
                .center_y()
                .gap(8.)
                .px(8.)
                .child(dot(if online { t.success } else { t.muted }))
                .child(
                    label_text(status, 12., 480., t.secondary)
                        .grow(1.)
                        .min_w(0.)
                        .max_lines(1),
                )
        })
        .child(
            el().w(1.)
                .h_full()
                .fill(t.border)
                .absolute(t.sidebar_width - 1., 0.),
        )
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::protocol::Request;
    use std::sync::mpsc::{self, Receiver};

    fn launch(product: Product, active: bool) -> (State, Receiver<Request>) {
        let (tx, rx) = mpsc::channel();
        let mut s = State::default();
        s.bind_host(Host {
            product,
            version: "1.0.1".into(),
            label: "main".into(),
            requests: Some(tx),
            ..Default::default()
        });
        s.shown(Value::Null);
        s.reply(
            "settings".into(),
            Ok(json!({
                "language":"zhCn", "theme":"light",
                "clipboardActive": active && product != Product::Input,
                "inputActive": active && product != Product::Clipboard,
                "clipboardEnabled":true,
                "clipboardNetworkEnabled":false,
                "clipboardSyncEnabled":false
            })),
        );
        (s, rx)
    }

    fn calls(rx: &Receiver<Request>) -> Vec<String> {
        rx.try_iter()
            .filter_map(|request| match request {
                Request::Call { command, .. } => Some(command),
                _ => None,
            })
            .collect()
    }

    #[test]
    fn standalone_startup_does_not_enter_other_modules() {
        for product in [Product::Input, Product::Clipboard] {
            let (mut s, rx) = launch(product, true);
            let mut expected = vec![
                "get_bootstrap_state",
                "get_app_settings",
                "take_pending_tray_navigation",
            ];
            if product == Product::Clipboard {
                expected.extend([
                    "get_clipboard_sensitive_settings",
                    "get_clipboard_retention_days",
                ]);
                assert_eq!(s.settings_tab, "clipboard");
                assert!(!s.destination(&json!("input")));
                assert!(product.allows_window("clipboard-editor-9"));
            } else {
                expected.push("get_input_runtime_snapshot");
                assert_eq!(s.page, Page::Input);
                assert!(!s.destination(&json!("settings:clipboard")));
                assert!(!product.allows_window("clipboard"));
            }
            assert!(!product.allows_window("tray-transfer"));
            assert!(!product.allows_window("gaze-calibration-1"));
            assert!(!s.destination(&json!("transfer")));
            assert!(!s.destination(&json!("files:abc")));
            assert!(!s.event("open-system-share-request", Value::Null));
            assert_eq!(calls(&rx), expected);
        }
    }

    #[test]
    fn different_owners_must_explicitly_confirm_before_switching_profiles() {
        for (product, feature, page) in [
            (Product::Clipboard, "clipboard", "settings:clipboard"),
            (Product::Input, "input", "input"),
            (Product::Suite, "clipboard", "settings:clipboard"),
            (Product::Suite, "input", "input"),
        ] {
            let (mut s, rx) = launch(product, false);
            s.destination(&json!(page));
            let commands = calls(&rx);
            assert!(!commands.iter().any(|command| matches!(
                command.as_str(),
                "get_input_runtime_snapshot"
                    | "get_clipboard_sensitive_settings"
                    | "get_clipboard_retention_days"
            )));
            let mut rt = rune::Runtime::new(
                s,
                crate::main_window::view,
                (920., 620.),
                rune::Env::new(false, 1.),
            );
            rt.frame(0.);
            assert_eq!(
                rt.find("claim-with-history").is_some(),
                feature == "clipboard"
            );
            rt.click("claim-feature");
            assert!(rx.try_recv().is_err());
            let confirmation = rt.state.confirm.take().expect("explicit consent");
            (confirmation.action)(&mut rt.state);
            assert!(
                matches!(rx.try_recv(), Ok(Request::Call { command, args, .. })
                if command=="claim_product_feature" && args == json!({"feature":feature}))
            );
        }
    }

    #[test]
    fn importing_history_is_explicit_and_does_not_enable_network_sync() {
        for product in [Product::Clipboard, Product::Suite] {
            let (mut s, rx) = launch(product, false);
            s.destination(&json!("settings:clipboard"));
            calls(&rx);
            let mut rt = rune::Runtime::new(
                s,
                crate::main_window::view,
                (920., 620.),
                rune::Env::new(false, 1.),
            );
            rt.frame(0.);
            rt.click("claim-with-history");
            rt.frame(1. / 60.);
            assert!(rx.try_recv().is_err());
            let confirmation = rt.state.confirm.take().expect("separate import consent");
            for warning in ["密钥", "还没有历史库", "退出原应用", "原始数据", "另行确认"]
            {
                assert!(confirmation.description.contains(warning));
            }
            (confirmation.action)(&mut rt.state);
            assert!(
                matches!(rx.try_recv(), Ok(Request::Call { command, args, .. })
                if command=="claim_product_feature" && args == json!({"feature":"clipboard","importHistory":true}))
            );
            assert!(rx.try_recv().is_err());
        }
    }

    #[test]
    fn clipboard_sync_requires_consent_and_describes_real_network_state() {
        let (mut s, rx) = launch(Product::Clipboard, true);
        calls(&rx);
        s.change_clipboard_sync(true);
        assert!(rx.try_recv().is_err());
        let consent = s.confirm.take().unwrap();
        (consent.action)(&mut s);
        assert!(matches!(rx.try_recv(), Ok(Request::Call {command,args,..})
            if command == "update_app_settings" && args == json!({"patch":{"clipboardSyncEnabled":true}})));
        assert!(!s.restart_pending());
        let mut settings = s.datum("settings").clone();
        for (requested, running) in [(true, false), (true, true), (false, true), (false, false)] {
            settings["clipboardSyncEnabled"] = json!(requested);
            settings["clipboardNetworkEnabled"] = json!(running);
            s.apply_settings(settings.clone());
            assert_eq!(s.restart_pending(), requested != running);
        }
        settings["clipboardSyncEnabled"] = json!(true);
        s.apply_settings(settings);
        let mut rt = rune::Runtime::new(
            s,
            crate::main_window::view,
            (920., 620.),
            rune::Env::new(false, 1.),
        );
        rt.frame(0.);
        rt.click("apply-network-change");
        assert_eq!(calls(&rx), ["restart_product"]);
    }

    #[test]
    fn focused_windows_render_product_controls_and_navigate_to_updates() {
        for product in [Product::Input, Product::Clipboard] {
            let (s, rx) = launch(product, true);
            let mut rt = rune::Runtime::new(
                s,
                crate::main_window::view,
                (1180., 1120.),
                rune::Env::new(false, 1.),
            );
            rt.frame(0.);
            calls(&rx);
            assert!(rt.find("nav-Lightning").is_none());
            assert!(rt.find("product-gaze").is_none());
            if product == Product::Clipboard {
                rt.click("open-clipboard");
                assert_eq!(calls(&rx), ["show_clipboard_window"]);
                assert!(rt.find("product-keyboard").is_none());
            } else {
                assert!(rt.find("open-clipboard").is_none());
                rt.click("product-keyboard");
                assert_eq!(rt.state.input_tab, "keyboard");
            }
            rt.click("product-general");
            assert_eq!(rt.state.settings_tab, "general");
            assert!(
                calls(&rx)
                    .iter()
                    .any(|command| command == "get_app_update_status")
            );
            rt.settle_all();
            rt.frame(1. / 60.);
            assert!(rt.find("preference-theme").is_some());
            assert!(rt.find("preference-updateChannel").is_none());
            assert!(rt.find("settings-tab-agent").is_none());
            rt.click("check-app-update");
            assert_eq!(calls(&rx), ["check_for_app_update"]);
            rt.state.reply(
                "manual-update".into(),
                Ok(json!({
                    "source":"github", "currentVersion":"1.0.1", "channel":"stable",
                    "update":{"version":"1.1.0", "notes":"Fixes"}
                })),
            );
            rt.frame(1. / 60.);
            rt.click("install-app-update");
            assert!(rx.try_recv().is_err());
            let confirmation = rt.state.confirm.take().expect("update confirmation");
            assert!(confirmation.title.contains(product.name()));
            (confirmation.action)(&mut rt.state);
            assert_eq!(calls(&rx), ["install_app_update"]);
            rt.state
                .reply("install_app_update".into(), Err("failed".into()));
            assert!(rt.state.datum("update-progress").is_null());
        }
    }
}
