use super::*;
use crate::commands::ContinuousPasteProgress;
use crate::settings::ThemePreference;

pub const CONTINUOUS_PASTE_HUD_LABEL: &str = "continuous-paste-hud";
pub(super) const HUD_WIDTH: f64 = 320.0;
pub(super) const HUD_HEIGHT: f64 = 92.0;
const HUD_EDGE_MARGIN: f64 = 24.0;

static HUD_VISIBILITY_REVISION: AtomicU64 = AtomicU64::new(0);

#[derive(serde::Serialize)]
#[serde(rename_all = "camelCase")]
pub(super) struct HudModel {
    pub title: String,
    pub position: String,
    pub preview: String,
    pub stop_label: String,
    pub current: usize,
    pub total: usize,
    pub complete: bool,
    pub theme: ThemePreference,
}

fn model(app: &DesktopHost, progress: &ContinuousPasteProgress) -> HudModel {
    let settings = app.state::<DesktopState>().settings.snapshot();
    let language = settings.language;
    let complete = !progress.active && progress.total > 0;
    let display_index = if progress.total == 0 {
        0
    } else if progress.active {
        (progress.current + 1).min(progress.total)
    } else {
        progress.current.min(progress.total)
    };
    let title = crate::localization::translate(
        language,
        if complete {
            "连续粘贴已完成"
        } else {
            "连续粘贴"
        },
        if complete {
            "Paste sequence complete"
        } else {
            "Paste sequence"
        },
    );
    let next = crate::localization::translate(
        language,
        "下一项 {current} / {total}",
        "Next {current} / {total}",
    )
    .replace("{current}", &display_index.to_string())
    .replace("{total}", &progress.total.to_string());
    let position = if complete {
        String::new()
    } else if progress.trigger_shortcut.is_empty() {
        next
    } else {
        format!("{} · {next}", progress.trigger_shortcut)
    };
    let preview = progress.next_preview.clone().unwrap_or_else(|| {
        crate::localization::translate(language, "全部项目均已粘贴", "All items pasted")
    });
    let stop_label =
        crate::localization::translate(language, "停止连续粘贴", "Stop paste sequence");

    HudModel {
        title,
        position,
        preview,
        stop_label,
        current: display_index,
        total: progress.total,
        complete,
        theme: settings.theme,
    }
}

pub fn show_continuous_paste_hud(
    app: &DesktopHost,
    progress: &ContinuousPasteProgress,
) -> Result<(), String> {
    HUD_VISIBILITY_REVISION.fetch_add(1, Ordering::SeqCst);
    let frame = position_hud(app);
    crate::native_ui::show(
        app,
        CONTINUOUS_PASTE_HUD_LABEL,
        serde_json::json!({
            "frame": frame, "focus":false, "model":model(app,progress)
        }),
    )
    .map_err(|e| e.to_string())
}

pub fn update_continuous_paste_hud(
    app: &DesktopHost,
    progress: &ContinuousPasteProgress,
) -> Result<(), String> {
    if let Some(window) = crate::native_ui::window(app, CONTINUOUS_PASTE_HUD_LABEL) {
        window
            .emit("continuous-paste-changed", model(app, progress))
            .map_err(|e| e.to_string())?;
    }
    Ok(())
}

pub fn hide_continuous_paste_hud(app: &DesktopHost) -> Result<(), String> {
    HUD_VISIBILITY_REVISION.fetch_add(1, Ordering::SeqCst);
    crate::native_ui::hide(app, CONTINUOUS_PASTE_HUD_LABEL).map_err(|e| e.to_string())
}

fn position_hud(app: &DesktopHost) -> Option<[f64; 4]> {
    let monitor = app
        .cursor_position()
        .ok()
        .and_then(|cursor| app.monitor_from_point(cursor.x, cursor.y).ok().flatten())
        .or_else(|| app.primary_monitor().ok().flatten())?;
    let area = monitor.work_area();
    let scale = monitor.scale_factor();
    let right = (f64::from(area.position.x) + f64::from(area.size.width)) / scale;
    let top = f64::from(area.position.y) / scale;
    Some([
        right - HUD_WIDTH - HUD_EDGE_MARGIN,
        top + HUD_EDGE_MARGIN,
        HUD_WIDTH,
        HUD_HEIGHT,
    ])
}

pub fn schedule_continuous_paste_hud_hide(app: DesktopHost) {
    let revision = HUD_VISIBILITY_REVISION.load(Ordering::SeqCst);
    crate::application_runtime::spawn(async move {
        tokio::time::sleep(std::time::Duration::from_millis(1_100)).await;
        if HUD_VISIBILITY_REVISION.load(Ordering::SeqCst) != revision
            || crate::commands::clipboard_continuous_paste_active()
        {
            return;
        }
        if let Err(error) = hide_continuous_paste_hud(&app) {
            tracing::warn!(%error, "Failed to hide completed continuous paste HUD");
        }
    });
}
