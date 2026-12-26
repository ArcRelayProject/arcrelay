//! One idle, single-use sidecar. A pipe is both its trigger and its parent lifetime.
use std::io::Write;
use std::path::PathBuf;
use std::process::{Child, Stdio};
use std::sync::{Arc, MutexGuard};
use std::time::SystemTime;

use super::{resolve_executable, IntegrationInfo, ScreenshotService};

#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) struct Binary {
    pub path: PathBuf,
    modified: SystemTime,
    bytes: u64,
    #[cfg(unix)]
    inode: u64,
}

impl Binary {
    pub(super) fn resolve() -> Result<Self, String> {
        Self::at(resolve_executable())
    }
    fn at(path: PathBuf) -> Result<Self, String> {
        let file = path
            .metadata()
            .ok()
            .filter(|m| m.is_file())
            .ok_or_else(|| {
                format!(
                    "Sniptra integration component not found: {}",
                    path.display()
                )
            })?;
        Ok(Self {
            modified: file.modified().map_err(|e| e.to_string())?,
            bytes: file.len(),
            #[cfg(unix)]
            inode: std::os::unix::fs::MetadataExt::ino(&file),
            path,
        })
    }
}

#[derive(Debug, Default)]
pub(super) struct Standby {
    pub metadata: Option<(Binary, Arc<IntegrationInfo>)>,
    pub worker: Option<Prepared>,
    preparing: bool,
}

impl Standby {
    pub fn cached(&self, binary: &Binary) -> Option<Arc<IntegrationInfo>> {
        self.metadata
            .as_ref()
            .filter(|(key, _)| key == binary)
            .map(|(_, info)| info.clone())
    }
}

#[derive(Debug)]
pub(super) struct Prepared {
    binary: Binary,
    child: Option<Child>,
}

impl Prepared {
    fn dispatch(mut self, binary: &Binary) -> Option<Child> {
        if *binary != self.binary {
            return None;
        }
        let child = self.child.as_mut()?;
        if child.try_wait().ok()?.is_some() {
            return None;
        }
        let mut input = child.stdin.take()?;
        let mut request = serde_json::to_vec(&super::REGION_ARGS).ok()?;
        request.push(b'\n');
        input.write_all(&request).ok()?;
        self.child.take()
    }
}

impl Drop for Prepared {
    fn drop(&mut self) {
        if let Some(mut child) = self.child.take() {
            // Never wait on the shortcut/UI thread. EOF cancels an unused worker.
            drop(child.stdin.take());
            std::thread::spawn(move || {
                let _ = child.wait();
            });
        }
    }
}

impl ScreenshotService {
    pub(super) fn standby(&self) -> MutexGuard<'_, Standby> {
        self.warm
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
    }

    pub(crate) fn prewarm(self: &Arc<Self>) {
        if self.is_enabled() {
            let service = self.clone();
            std::thread::spawn(move || service.prepare_capture());
        }
    }

    pub(super) fn prepare_capture(&self) {
        {
            let mut state = self.standby();
            if !self.is_enabled() || state.preparing || state.worker.is_some() {
                return;
            }
            state.preparing = true;
        }
        // No lock across process creation or the optional compatibility probe.
        let prepared = Binary::resolve()
            .ok()
            .and_then(|binary| self.prepare_binary(binary));
        let mut state = self.standby();
        state.preparing = false;
        if self.is_enabled() {
            state.worker = prepared;
        }
    }

    fn prepare_binary(&self, binary: Binary) -> Option<Prepared> {
        let info = self.inspect(&binary).ok()?;
        if info.capture_worker_command.as_deref() != Some("capture-worker") || !self.is_enabled() {
            return None;
        }
        let child = self
            .command_for(&binary.path, vec!["capture-worker".into()])
            .stdin(Stdio::piped())
            .spawn()
            .ok()?;
        Some(Prepared {
            binary,
            child: Some(child),
        })
    }

    pub(super) fn dispatch_prepared(&self) -> Option<Child> {
        let prepared = self.standby().worker.take()?;
        prepared.dispatch(&Binary::resolve().ok()?)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn disabled_service_stays_cold_without_a_runtime() {
        let root = tempfile::tempdir().unwrap();
        let service = Arc::new(ScreenshotService::new(root.path(), false));
        service.prewarm();
        assert!(service.standby().worker.is_none());
        assert!(!service.profile_directory.exists());
    }

    #[cfg(unix)]
    fn sidecar(path: &std::path::Path, worker: bool) -> Binary {
        use std::os::unix::fs::PermissionsExt;
        let optional = if worker {
            r#","capture_worker_command":"capture-worker""#
        } else {
            ""
        };
        let script = format!(
            r#"#!/bin/sh
case "$1" in
  integration-info)
    echo '{{"application":"sniptra","version":"1.2.3","protocol_version":1,"one_shot_command":"one-shot","profile_directory_environment":"SNIPTRA_PROFILE_DIR"{optional}}}'
    ;;
  capture-worker)
    IFS= read -r request || exit 0
    printf '%s' "$request" > "$SNIPTRA_PROFILE_DIR/request"
    ;;
  *) exit 1 ;;
esac
"#
        );
        std::fs::write(path, script).unwrap();
        std::fs::set_permissions(path, std::fs::Permissions::from_mode(0o700)).unwrap();
        Binary::at(path.to_owned()).unwrap()
    }

    #[cfg(unix)]
    #[test]
    fn negotiated_worker_waits_for_region_dispatch_and_uses_its_profile() {
        let root = tempfile::tempdir().unwrap();
        let service = ScreenshotService::new(root.path(), true);
        std::fs::create_dir_all(&service.profile_directory).unwrap();
        let request = service.profile_directory.join("request");
        let binary = sidecar(&root.path().join("mock-sniptra"), true);
        let worker = service.prepare_binary(binary.clone()).unwrap();
        assert!(!request.exists());
        let mut child = worker.dispatch(&binary).unwrap();
        assert!(child.wait().unwrap().success());
        let actual: Vec<String> = serde_json::from_slice(&std::fs::read(request).unwrap()).unwrap();
        assert_eq!(actual, super::super::REGION_ARGS);
    }

    #[cfg(unix)]
    #[test]
    fn disabling_capture_releases_the_waiting_process_without_sending_a_request() {
        let root = tempfile::tempdir().unwrap();
        let service = Arc::new(ScreenshotService::new(root.path(), true));
        let binary = sidecar(&root.path().join("mock-sniptra"), true);
        let prepared = service.prepare_binary(binary).unwrap();
        service.standby().worker = Some(prepared);
        service.set_enabled(false);
        assert!(service.standby().worker.is_none());
        assert!(!service.profile_directory.join("request").exists());
    }

    #[cfg(unix)]
    #[test]
    fn replacement_and_legacy_binaries_do_not_receive_stale_requests() {
        let root = tempfile::tempdir().unwrap();
        let path = root.path().join("mock-sniptra");
        let service = ScreenshotService::new(root.path(), true);
        let binary = sidecar(&path, true);
        let worker = service.prepare_binary(binary).unwrap();
        std::fs::remove_file(&path).unwrap();
        let legacy = sidecar(&path, false);
        assert!(service.standby().cached(&legacy).is_none());
        assert!(worker.dispatch(&legacy).is_none());
        assert!(service.prepare_binary(legacy).is_none());
    }
}
