use crate::host::DesktopHost;
fn launcher(_app: &DesktopHost) -> Result<auto_launch::AutoLaunch, String> {
    let path = std::env::current_exe().map_err(|e| e.to_string())?;
    #[cfg(target_os = "macos")]
    let path = path
        .ancestors()
        .find(|p| p.extension().is_some_and(|ext| ext == "app"))
        .unwrap_or(&path);
    #[cfg(target_os = "linux")]
    let path = std::env::var_os("APPIMAGE")
        .map(std::path::PathBuf::from)
        .unwrap_or(path);
    let mut builder = auto_launch::AutoLaunchBuilder::new();
    builder
        .set_app_name(crate::product::name())
        .set_app_path(path.to_str().ok_or("Unsupported application path")?);
    #[cfg(target_os = "macos")]
    builder.set_use_launch_agent(false);
    builder.build().map_err(|e| e.to_string())
}

pub fn enable(app: &DesktopHost) -> Result<(), String> {
    platform::enable(app)
}

pub fn disable(app: &DesktopHost) -> Result<(), String> {
    platform::disable(app)
}

pub fn sync_on_startup(app: &DesktopHost) -> Result<bool, String> {
    platform::sync_on_startup(app)
}

#[cfg(not(target_os = "macos"))]
mod platform {
    use super::*;

    pub fn enable(app: &DesktopHost) -> Result<(), String> {
        launcher(app)?.enable().map_err(|error| error.to_string())
    }

    pub fn disable(app: &DesktopHost) -> Result<(), String> {
        launcher(app)?.disable().map_err(|error| error.to_string())
    }

    pub fn sync_on_startup(app: &DesktopHost) -> Result<bool, String> {
        launcher(app)?
            .is_enabled()
            .map_err(|error| error.to_string())
    }
}

#[cfg(target_os = "macos")]
mod platform {
    use std::fs;
    use std::path::{Path, PathBuf};

    use objc2_foundation::{NSError, NSString, NSURL};
    use objc2_service_management::{
        kSMErrorAlreadyRegistered, kSMErrorJobNotFound, SMAppService, SMAppServiceStatus,
    };

    use super::*;

    const LEGACY_LAUNCH_AGENT_NAME: &str = "ArcRelay.plist";

    pub fn enable(app: &DesktopHost) -> Result<(), String> {
        if supports_service_management() {
            register_main_app()
        } else {
            launcher(app)?.enable().map_err(|error| error.to_string())
        }?;
        remove_legacy_launch_agent()
    }

    pub fn disable(app: &DesktopHost) -> Result<(), String> {
        let registration_result = if supports_service_management() {
            unregister_main_app()
        } else {
            launcher(app)?.disable().map_err(|error| error.to_string())
        };

        let cleanup_result = remove_legacy_launch_agent();
        registration_result.and(cleanup_result)
    }

    pub fn sync_on_startup(app: &DesktopHost) -> Result<bool, String> {
        if legacy_launch_agent_is_enabled()? {
            enable(app)?;
        }
        is_enabled(app)
    }

    fn is_enabled(app: &DesktopHost) -> Result<bool, String> {
        if supports_service_management() {
            Ok(main_app_status() == SMAppServiceStatus::Enabled)
        } else {
            launcher(app)?
                .is_enabled()
                .map_err(|error| error.to_string())
        }
    }

    fn supports_service_management() -> bool {
        objc2::available!(macos = 13.0)
    }

    fn main_app_status() -> SMAppServiceStatus {
        // SAFETY: SMAppService is only reached after the macOS 13 availability check.
        unsafe { SMAppService::mainAppService().status() }
    }

    fn register_main_app() -> Result<(), String> {
        if main_app_status() == SMAppServiceStatus::Enabled {
            return Ok(());
        }

        // SAFETY: SMAppService is only reached after the macOS 13 availability check.
        let result = unsafe { SMAppService::mainAppService().registerAndReturnError() };
        match result {
            Ok(()) => Ok(()),
            Err(error) if error.code() == kSMErrorAlreadyRegistered as isize => Ok(()),
            Err(error) => Err(service_error("register ArcRelay login item", &error)),
        }
    }

    fn unregister_main_app() -> Result<(), String> {
        if matches!(
            main_app_status(),
            SMAppServiceStatus::NotRegistered | SMAppServiceStatus::NotFound
        ) {
            return Ok(());
        }

        // SAFETY: SMAppService is only reached after the macOS 13 availability check.
        let result = unsafe { SMAppService::mainAppService().unregisterAndReturnError() };
        match result {
            Ok(()) => Ok(()),
            Err(error) if error.code() == kSMErrorJobNotFound as isize => Ok(()),
            Err(error) => Err(service_error("remove ArcRelay login item", &error)),
        }
    }

    fn service_error(action: &str, error: &NSError) -> String {
        format!("failed to {action}: {}", error.localizedDescription())
    }

    fn legacy_launch_agent_path_for(suite: bool) -> Option<PathBuf> {
        // Only the original desktop app owns the legacy login item. A
        // standalone install must never migrate, enable or remove it.
        if !suite {
            return None;
        }
        dirs::home_dir().map(|home| {
            home.join("Library")
                .join("LaunchAgents")
                .join(LEGACY_LAUNCH_AGENT_NAME)
        })
    }

    fn legacy_launch_agent_is_enabled() -> Result<bool, String> {
        let Some(path) = legacy_launch_agent_path_for(crate::product::is_suite()) else {
            return Ok(false);
        };
        if !is_arcrelay_legacy_launch_agent(&path)? {
            return Ok(false);
        }

        if !supports_service_management() {
            return Ok(true);
        }

        let path_string = path.to_string_lossy();
        let path = NSString::from_str(&path_string);
        let url = NSURL::fileURLWithPath(&path);
        // SAFETY: SMAppService is only reached after the macOS 13 availability check.
        let status = unsafe { SMAppService::statusForLegacyURL(&url) };
        Ok(status == SMAppServiceStatus::Enabled)
    }

    fn remove_legacy_launch_agent() -> Result<(), String> {
        let Some(path) = legacy_launch_agent_path_for(crate::product::is_suite()) else {
            return Ok(());
        };
        if !is_arcrelay_legacy_launch_agent(&path)? {
            return Ok(());
        }
        fs::remove_file(&path)
            .map_err(|error| format!("failed to remove legacy ArcRelay LaunchAgent: {error}"))
    }

    fn is_arcrelay_legacy_launch_agent(path: &Path) -> Result<bool, String> {
        if !path.exists() {
            return Ok(false);
        }
        let contents = fs::read_to_string(path)
            .map_err(|error| format!("failed to read legacy ArcRelay LaunchAgent: {error}"))?;
        Ok(contents.contains("<key>Label</key>")
            && contents.contains("<string>ArcRelay</string>")
            && contents.contains("arcrelay-desktop"))
    }

    #[cfg(test)]
    mod tests {
        use super::*;

        #[test]
        fn standalone_products_never_manage_the_suite_login_item() {
            assert!(legacy_launch_agent_path_for(false).is_none());
        }

        #[test]
        fn recognizes_the_legacy_arcrelay_launch_agent() {
            let directory = tempfile::tempdir().expect("temporary directory");
            let path = directory.path().join(LEGACY_LAUNCH_AGENT_NAME);
            fs::write(
                &path,
                r#"<plist><dict><key>Label</key><string>ArcRelay</string><key>ProgramArguments</key><array><string>/Applications/ArcRelay.app/Contents/MacOS/arcrelay-desktop</string></array></dict></plist>"#,
            )
            .expect("write launch agent");

            assert!(is_arcrelay_legacy_launch_agent(&path).unwrap());
        }

        #[test]
        fn ignores_an_unrelated_launch_agent_with_the_same_filename() {
            let directory = tempfile::tempdir().expect("temporary directory");
            let path = directory.path().join(LEGACY_LAUNCH_AGENT_NAME);
            fs::write(
                &path,
                r#"<plist><dict><key>Label</key><string>OtherApp</string></dict></plist>"#,
            )
            .expect("write launch agent");

            assert!(!is_arcrelay_legacy_launch_agent(&path).unwrap());
        }
    }
}
