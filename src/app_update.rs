use std::sync::{
    atomic::{AtomicU64, Ordering},
    Arc, Mutex,
};
use std::time::Duration;

use crate::host::{DesktopHost, State};
use semver::Version;
use serde::Serialize;
mod native;
pub use native::verify_release_assets;
use native::Update;

use crate::settings::UpdateChannel;

mod source;
use source::AppUpdateSource;

const UPDATE_PROGRESS_EVENT: &str = "app-update-progress";
const UPDATE_NOTIFICATION_VERSION_FILE: &str = "last-update-notification-version";
const STABLE_UPDATE_ENDPOINT: &str =
    "https://github.com/ArcRelayProject/arcrelay/releases/latest/download/latest.json";
const TEST_UPDATE_ENDPOINT: &str =
    "https://github.com/ArcRelayProject/arcrelay/releases/download/updater-test/latest.json";
const TEST_PATCH_FLOOR: u64 = 10_000;

struct PendingUpdate {
    channel: UpdateChannel,
    update: Update,
}

#[derive(Default)]
pub struct AppUpdateState {
    checking: tokio::sync::Mutex<()>,
    pending: Mutex<Option<PendingUpdate>>,
    last_notified_version: Mutex<Option<String>>,
}

#[derive(Debug, Clone, Serialize, ts_rs::TS)]
#[serde(rename_all = "camelCase")]
pub struct AppUpdateMetadata {
    version: String,
    notes: Option<String>,
    published_at: Option<String>,
}

impl From<&Update> for AppUpdateMetadata {
    fn from(update: &Update) -> Self {
        Self {
            version: update.version.clone(),
            notes: update.body.clone(),
            published_at: update.date.clone(),
        }
    }
}

#[derive(Debug, Clone, Serialize, ts_rs::TS)]
#[serde(rename_all = "camelCase")]
pub struct AppUpdateCheckResult {
    current_version: String,
    channel: UpdateChannel,
    source: AppUpdateSource,
    update: Option<AppUpdateMetadata>,
}

#[arcrelay_desktop_ipc::command]
pub fn get_app_update_status(
    app: DesktopHost,
    desktop_state: State<'_, crate::backend::DesktopState>,
) -> Result<AppUpdateCheckResult, String> {
    app_update_status(&app, desktop_state.inner())
}

fn app_update_status(
    app: &DesktopHost,
    desktop_state: &crate::backend::DesktopState,
) -> Result<AppUpdateCheckResult, String> {
    let channel = desktop_state.settings.snapshot().update_channel.effective();
    let source = AppUpdateSource::current()?;
    let update_state = app.state::<AppUpdateState>();
    let update = update_state
        .pending
        .lock()
        .unwrap_or_else(|error| error.into_inner())
        .as_ref()
        .filter(|pending| pending.channel == channel && source == AppUpdateSource::Github)
        .map(|pending| AppUpdateMetadata::from(&pending.update));
    Ok(AppUpdateCheckResult {
        current_version: crate::product::version().to_owned(),
        channel,
        source,
        update,
    })
}

#[arcrelay_desktop_ipc::command]
pub fn open_microsoft_store() -> Result<(), String> {
    if !crate::product::is_suite() {
        return Err("this product is distributed through GitHub Releases".to_string());
    }
    #[cfg(target_os = "windows")]
    {
        use windows::core::w;
        use windows::Win32::UI::{Shell::ShellExecuteW, WindowsAndMessaging::SW_SHOWNORMAL};
        // Only a fixed Store product URI can be launched through this command.
        let result = unsafe {
            ShellExecuteW(
                None,
                w!("open"),
                w!("ms-windows-store://pdp/?ProductId=9MVV92X74MH5"),
                None,
                None,
                SW_SHOWNORMAL,
            )
        };
        if result.0 as isize <= 32 {
            return Err(format!(
                "failed to open Microsoft Store: {}",
                result.0 as isize
            ));
        }
        Ok(())
    }
    #[cfg(not(target_os = "windows"))]
    {
        Err("Microsoft Store is only available on Windows".to_string())
    }
}

impl AppUpdateState {
    fn require_github(&self, source: AppUpdateSource) -> Result<(), String> {
        if let Err(error) = source.require_github() {
            // Also discard any previously cached standalone installer.
            *self
                .pending
                .lock()
                .unwrap_or_else(|error| error.into_inner()) = None;
            return Err(error);
        }
        Ok(())
    }
}

impl UpdateChannel {
    fn effective(self) -> Self {
        if crate::product::is_suite() {
            self
        } else {
            Self::Stable
        }
    }

    fn endpoint(self) -> String {
        // The integration build may override the suite's stable channel. Independent
        // products always follow their own public repository, even in that build.
        if !crate::product::is_suite() {
            return format!(
                "https://github.com/{}/releases/latest/download/latest.json",
                crate::product::repo()
            );
        }
        match self {
            Self::Stable => {
                option_env!("ARCRELAY_UPDATER_ENDPOINT").unwrap_or(STABLE_UPDATE_ENDPOINT)
            }
            Self::Test => TEST_UPDATE_ENDPOINT,
        }
        .to_owned()
    }
}

fn should_install_update(channel: UpdateChannel, current: &Version, candidate: &Version) -> bool {
    let switching_from_test_to_stable = channel == UpdateChannel::Stable
        && current.major == candidate.major
        && current.minor == candidate.minor
        && current.patch >= TEST_PATCH_FLOOR
        && candidate.patch < TEST_PATCH_FLOOR;
    switching_from_test_to_stable || candidate > current
}

#[derive(Debug, Clone, Serialize, ts_rs::TS)]
#[serde(rename_all = "camelCase")]
pub struct AppUpdateProgress {
    phase: AppUpdateProgressPhase,
    downloaded_bytes: u64,
    total_bytes: Option<u64>,
}

#[derive(Debug, Clone, Serialize, ts_rs::TS)]
#[serde(rename_all = "lowercase")]
pub enum AppUpdateProgressPhase {
    Downloading,
    Downloaded,
    Installed,
    Failed,
}

#[arcrelay_desktop_ipc::command]
pub async fn check_for_app_update(
    app: DesktopHost,
    update_state: State<'_, AppUpdateState>,
    desktop_state: State<'_, crate::backend::DesktopState>,
) -> Result<AppUpdateCheckResult, String> {
    let _checking = update_state.checking.lock().await;
    let status = app_update_status(&app, desktop_state.inner())?;
    if update_state.require_github(status.source).is_err() {
        let _ = app.emit("app-update-checked", &status);
        return Ok(status);
    }
    let AppUpdateCheckResult {
        current_version,
        channel,
        source,
        ..
    } = status;
    let update = native::check(channel, &current_version).await?;
    let metadata = update.as_ref().map(AppUpdateMetadata::from);
    *update_state
        .pending
        .lock()
        .unwrap_or_else(|error| error.into_inner()) =
        update.map(|update| PendingUpdate { channel, update });
    if let Some(metadata) = metadata.as_ref() {
        let in_memory_version = update_state
            .last_notified_version
            .lock()
            .unwrap_or_else(|error| error.into_inner())
            .clone();
        let already_notified = in_memory_version
            .or_else(read_last_notified_version)
            .as_deref()
            == Some(metadata.version.as_str());
        if !already_notified {
            let language = desktop_state.settings.snapshot().language;
            let name = crate::product::name();
            let notification = crate::desktop_notification::DesktopNotification::new(
                crate::desktop_notification::DesktopNotificationCategory::UpdateAvailable,
                crate::desktop_notification::localized(
                    language,
                    &format!("{name} {} 可以更新", metadata.version),
                    &format!("{name} {} is available", metadata.version),
                ),
                crate::desktop_notification::localized(
                    language,
                    "打开设置查看更新说明并安装。",
                    "Open Settings to review and install the update.",
                ),
            );
            match crate::desktop_notification::show(&app, &desktop_state.settings, notification) {
                Ok(crate::desktop_notification::DesktopNotificationDelivery::Shown) => {
                    *update_state
                        .last_notified_version
                        .lock()
                        .unwrap_or_else(|error| error.into_inner()) =
                        Some(metadata.version.clone());
                    if let Err(error) = write_last_notified_version(&metadata.version) {
                        tracing::warn!(%error, "failed to persist update notification version");
                    }
                }
                Ok(_) => {}
                Err(error) => tracing::warn!(%error, "failed to show update notification"),
            }
        }
    }
    let result = AppUpdateCheckResult {
        current_version,
        channel,
        source,
        update: metadata,
    };
    let _ = app.emit("app-update-checked", &result);
    Ok(result)
}

fn update_notification_version_path() -> std::path::PathBuf {
    dirs::config_dir()
        .unwrap_or_else(|| std::path::PathBuf::from("."))
        .join(crate::product::config_name())
        .join(UPDATE_NOTIFICATION_VERSION_FILE)
}

fn read_last_notified_version() -> Option<String> {
    std::fs::read_to_string(update_notification_version_path())
        .ok()
        .map(|version| version.trim().to_string())
        .filter(|version| !version.is_empty() && version.len() <= 128)
}

fn write_last_notified_version(version: &str) -> Result<(), String> {
    crate::infrastructure::durable_file::replace(
        &update_notification_version_path(),
        version.as_bytes(),
    )
    .map_err(|error| error.to_string())
}

#[arcrelay_desktop_ipc::command]
pub async fn install_app_update(
    app: DesktopHost,
    state: State<'_, AppUpdateState>,
    desktop_state: State<'_, crate::backend::DesktopState>,
) -> Result<(), String> {
    let _installing = state.checking.lock().await;
    // Enforce this before consuming a pending update, downloading, or exiting.
    state.require_github(AppUpdateSource::current()?)?;
    let pending = state
        .pending
        .lock()
        .unwrap_or_else(|error| error.into_inner())
        .take()
        .ok_or_else(|| "no update is pending installation; check for updates first".to_string())?;
    let selected_channel = desktop_state.settings.snapshot().update_channel.effective();
    if pending.channel != selected_channel {
        return Err("the update channel changed; check for updates again".to_string());
    }
    let update = pending.update;
    let retry_update = update.clone();
    let downloaded = Arc::new(AtomicU64::new(0));
    let progress_app = app.clone();
    let progress_downloaded = downloaded.clone();
    let finished_app = app.clone();
    let finished_downloaded = downloaded.clone();

    let result = update
        .download_and_install(
            move |chunk_length, total_bytes| {
                let downloaded_bytes = progress_downloaded
                    .fetch_add(chunk_length as u64, Ordering::Relaxed)
                    + chunk_length as u64;
                let _ = progress_app.emit(
                    UPDATE_PROGRESS_EVENT,
                    AppUpdateProgress {
                        phase: AppUpdateProgressPhase::Downloading,
                        downloaded_bytes,
                        total_bytes,
                    },
                );
            },
            move || {
                let _ = finished_app.emit(
                    UPDATE_PROGRESS_EVENT,
                    AppUpdateProgress {
                        phase: AppUpdateProgressPhase::Downloaded,
                        downloaded_bytes: finished_downloaded.load(Ordering::Relaxed),
                        total_bytes: None,
                    },
                );
            },
        )
        .await;

    if let Err(error) = result {
        let mut pending = state
            .pending
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        *pending = Some(PendingUpdate {
            channel: selected_channel,
            update: retry_update,
        });
        let _ = app.emit(
            UPDATE_PROGRESS_EVENT,
            AppUpdateProgress {
                phase: AppUpdateProgressPhase::Failed,
                downloaded_bytes: downloaded.load(Ordering::Relaxed),
                total_bytes: None,
            },
        );
        return Err(format!("failed to install update: {error}"));
    }

    let _ = app.emit(
        UPDATE_PROGRESS_EVENT,
        AppUpdateProgress {
            phase: AppUpdateProgressPhase::Installed,
            downloaded_bytes: downloaded.load(Ordering::Relaxed),
            total_bytes: None,
        },
    );
    #[cfg(target_os = "windows")]
    app.exit(0);
    #[cfg(not(target_os = "windows"))]
    app.restart();
    Ok(())
}

/// One scheduler per Rust host, independent of Rune window visibility.
pub fn start_scheduler(app: DesktopHost) {
    match AppUpdateSource::current() {
        Ok(AppUpdateSource::Github) => {}
        Ok(AppUpdateSource::MicrosoftStore) => return,
        Err(error) => {
            tracing::warn!(%error, "could not determine update source; updater disabled");
            return;
        }
    }
    crate::application_runtime::spawn(async move {
        tokio::time::sleep(Duration::from_secs(10)).await;
        loop {
            let state = app.state::<crate::backend::DesktopState>();
            if state.settings.snapshot().auto_update_enabled {
                if let Err(error) =
                    check_for_app_update(app.clone(), app.state::<AppUpdateState>(), state).await
                {
                    tracing::debug!(%error, "automatic update check failed");
                }
            }
            tokio::time::sleep(Duration::from_secs(6 * 60 * 60)).await;
        }
    });
}

#[cfg(test)]
include!(concat!(env!("OUT_DIR"), "/src_app_update_ipc.rs"));

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn default_state_has_no_pending_update() {
        let state = AppUpdateState::default();
        assert!(state
            .pending
            .lock()
            .unwrap_or_else(|error| error.into_inner())
            .is_none());
    }

    #[test]
    fn store_installation_is_rejected_before_pending_update_lookup() {
        let state = AppUpdateState::default();
        let error = state
            .require_github(AppUpdateSource::MicrosoftStore)
            .unwrap_err();
        assert!(error.contains("Microsoft Store"));
        assert!(state.require_github(AppUpdateSource::Github).is_ok());
    }

    #[test]
    fn release_channels_use_independent_https_manifests() {
        assert_eq!(
            UpdateChannel::Stable.endpoint(),
            option_env!("ARCRELAY_UPDATER_ENDPOINT").unwrap_or(STABLE_UPDATE_ENDPOINT)
        );
        assert_eq!(UpdateChannel::Test.endpoint(), TEST_UPDATE_ENDPOINT);
        assert_ne!(
            UpdateChannel::Stable.endpoint(),
            UpdateChannel::Test.endpoint()
        );
        for endpoint in [STABLE_UPDATE_ENDPOINT, TEST_UPDATE_ENDPOINT] {
            let url: reqwest::Url = endpoint.parse().unwrap();
            assert_eq!(url.scheme(), "https");
            assert_eq!(url.host_str(), Some("github.com"));
        }
    }

    #[test]
    fn release_channels_advance_and_allow_switching_back_to_same_line_stable() {
        let stable = Version::parse("0.1.1").unwrap();
        let test_41 = Version::parse("0.1.10041").unwrap();
        let test_42 = Version::parse("0.1.10042").unwrap();
        let old_line_test = Version::parse("0.0.10099").unwrap();
        assert!(should_install_update(
            UpdateChannel::Test,
            &stable,
            &test_42
        ));
        assert!(should_install_update(
            UpdateChannel::Test,
            &test_41,
            &test_42
        ));
        assert!(!should_install_update(
            UpdateChannel::Test,
            &test_42,
            &test_41
        ));
        assert!(!should_install_update(
            UpdateChannel::Test,
            &stable,
            &old_line_test
        ));
        assert!(should_install_update(
            UpdateChannel::Stable,
            &test_42,
            &stable
        ));
        assert!(!should_install_update(
            UpdateChannel::Stable,
            &Version::parse("0.1.2").unwrap(),
            &stable
        ));
    }
}
