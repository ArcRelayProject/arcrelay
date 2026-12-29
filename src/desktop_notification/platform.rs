//! Visual notifications stay silent. SoundService owns audio and mute policy.
type Action = (String, Box<dyn FnOnce() + Send>);

#[cfg(target_os = "macos")]
pub(super) fn deliver(title: String, body: String, action: Option<Action>) -> Result<(), String> {
    use mac_notification_sys::{MainButton, Notification, NotificationResponse};
    let identifier = if cfg!(debug_assertions) {
        "com.apple.Terminal"
    } else {
        crate::product::bundle_id()
    };
    let _ = mac_notification_sys::set_application(identifier);
    if let Some((label, click)) = action {
        std::thread::Builder::new()
            .name("arcrelay-notification-action".into())
            .spawn(move || {
                match Notification::new()
                    .title(&title)
                    .message(&body)
                    .main_button(MainButton::SingleAction(&label))
                    .wait_for_click(true)
                    .send()
                {
                    Ok(NotificationResponse::Click | NotificationResponse::ActionButton(_)) => {
                        click()
                    }
                    Err(error) => tracing::warn!(%error,"could not show notification"),
                    _ => {}
                }
            })
            .map_err(|e| e.to_string())?;
    } else {
        Notification::new()
            .title(&title)
            .message(&body)
            .send()
            .map_err(|e| e.to_string())?;
    }
    Ok(())
}

#[cfg(target_os = "windows")]
pub(super) fn deliver(title: String, body: String, action: Option<Action>) -> Result<(), String> {
    use windows::{
        core::{IInspectable, HSTRING},
        Data::Xml::Dom::XmlDocument,
        Foundation::TypedEventHandler,
        UI::Notifications::{ToastNotification, ToastNotificationManager},
    };
    let send = move || -> windows::core::Result<()> {
        let doc = XmlDocument::new()?;
        let escape = |s: &str| {
            s.replace('&', "&amp;")
                .replace('<', "&lt;")
                .replace('>', "&gt;")
                .replace('"', "&quot;")
        };
        let buttons = action
            .as_ref()
            .map(|(label, _)| {
                format!(
                    r#"<actions><action content="{}" arguments="open"/></actions>"#,
                    escape(label)
                )
            })
            .unwrap_or_default();
        doc.LoadXml(&HSTRING::from(format!(r#"<toast><visual><binding template="ToastGeneric"><text>{}</text><text>{}</text></binding></visual>{buttons}<audio silent="true"/></toast>"#,escape(&title),escape(&body))))?;
        let toast = ToastNotification::CreateToastNotification(&doc)?;
        if let Some((_, click)) = action {
            let mut click = Some(click);
            toast.Activated(&TypedEventHandler::<ToastNotification, IInspectable>::new(
                move |_, _| {
                    if let Some(click) = click.take() {
                        click();
                    }
                    Ok(())
                },
            ))?;
        }
        let notifier = if option_env!("ARCRELAY_WINDOWS_MSIX_PACKAGE") == Some("1") {
            ToastNotificationManager::CreateToastNotifier()?
        } else {
            ToastNotificationManager::CreateToastNotifierWithId(&HSTRING::from(
                crate::product::bundle_id(),
            ))?
        };
        notifier.Show(&toast)
    };
    send().map_err(|e| e.to_string())
}

#[cfg(target_os = "linux")]
pub(super) fn deliver(title: String, body: String, action: Option<Action>) -> Result<(), String> {
    use futures_util::StreamExt;
    use zbus::{zvariant::Value, Connection, Proxy};
    let (tx, rx) = std::sync::mpsc::sync_channel(1);
    crate::application_runtime::spawn(async move {
        let send = async {
            let bus = Connection::session().await?;
            let proxy = Proxy::new(
                &bus,
                "org.freedesktop.Notifications",
                "/org/freedesktop/Notifications",
                "org.freedesktop.Notifications",
            )
            .await?;
            let actions = action
                .as_ref()
                .map(|(label, _)| vec!["open", label.as_str()])
                .unwrap_or_default();
            let hints = std::collections::HashMap::from([("suppress-sound", Value::Bool(true))]);
            let mut signals = proxy.receive_all_signals().await?;
            let id: u32 = proxy
                .call(
                    "Notify",
                    &(
                        crate::product::name(),
                        0u32,
                        "",
                        &title,
                        &body,
                        actions,
                        hints,
                        -1i32,
                    ),
                )
                .await?;
            let _ = tx.send(Ok(()));
            if let Some((_, click)) = action {
                let _ = tokio::time::timeout(std::time::Duration::from_secs(300), async move {
                    while let Some(msg) = signals.next().await {
                        match msg.header().member().map(|n| n.as_str()) {
                            Some("ActionInvoked")
                                if msg
                                    .body()
                                    .deserialize::<(u32, String)>()
                                    .is_ok_and(|(v, _)| v == id) =>
                            {
                                click();
                                break;
                            }
                            Some("NotificationClosed")
                                if msg
                                    .body()
                                    .deserialize::<(u32, u32)>()
                                    .is_ok_and(|(v, _)| v == id) =>
                            {
                                break
                            }
                            _ => {}
                        }
                    }
                })
                .await;
            }
            Ok::<_, zbus::Error>(())
        };
        if let Err(error) = send.await {
            let _ = tx.send(Err(error.to_string()));
        }
    });
    rx.recv_timeout(std::time::Duration::from_secs(4))
        .map_err(|e| e.to_string())?
}
