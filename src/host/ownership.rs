//! One native clipboard listener and one input controller per user, regardless
//! of installation order. The feature directory contains only a product code,
//! an advisory lock and fixed activation requests, never business data.
use super::{instance, DesktopHost};
use crate::{
    product::{self, Product},
    settings::SettingsManager,
    startup::PendingActivations,
};
use std::{
    fs::File,
    io::{self, Read, Write},
    path::{Path, PathBuf},
};

const SHOW: &str = "show-v1";
const SUITE: &str = "suite";
const CLIPBOARD: &str = "clipboard";
const INPUT: &str = "input";

fn selected(path: &Path, code: &str) -> io::Result<Option<bool>> {
    match File::open(path) {
        Ok(file) => {
            let mut owner = Vec::new();
            file.take(16).read_to_end(&mut owner)?;
            // Unknown or damaged preferences require a manual choice.
            Ok(Some(owner == code.as_bytes()))
        }
        Err(e) if e.kind() == io::ErrorKind::NotFound => Ok(None),
        Err(e) => Err(e),
    }
}

struct Profile {
    config: PathBuf,
    data: PathBuf,
}

impl Profile {
    fn current() -> io::Result<Self> {
        let config = dirs::config_dir()
            .ok_or_else(|| io::Error::other("missing configuration directory"))?;
        let data =
            dirs::data_local_dir().ok_or_else(|| io::Error::other("missing data directory"))?;
        Ok(Self { config, data })
    }

    fn root(&self) -> PathBuf {
        self.config.join("com.arcrelay.features")
    }

    fn address(&self, code: &str, feature: &str) -> io::Result<PathBuf> {
        if !matches!(feature, CLIPBOARD | INPUT) || (code != SUITE && code != feature) {
            return Err(io::Error::new(
                io::ErrorKind::InvalidInput,
                "unsupported product feature",
            ));
        }
        Ok(self.root().join(feature))
    }

    fn legacy_running(&self) -> io::Result<bool> {
        let activations = self.config.join(super::IDENTIFIER).join("activations");
        Ok(instance::is_running(&activations)?
            && !instance::is_running(&self.root().join("suite-v1"))?)
    }

    fn suite_has_data(&self, feature: &str) -> bool {
        // Inspect only existence, not the other installation's data or keys.
        match feature {
            CLIPBOARD => self.config.join("ArcRelay/clipboard.sqlite3").is_file(),
            INPUT => self
                .data
                .join("ArcRelay/arc-input/data/workspace.json")
                .is_file(),
            _ => false,
        }
    }

    /// Check and update the preference under the same lock used for the
    /// listener. A restart after a switch cannot race a different autostart.
    fn reserve(&self, code: &str, feature: &str) -> io::Result<Option<File>> {
        let dir = self.address(code, feature)?;
        instance::prepare_directory(&self.root())?;
        if code != SUITE && self.legacy_running()? {
            return Ok(None);
        }
        let preference = dir.join("owner");
        // On simultaneous login, a non-owner probing the directory should
        // never cause the selected product to miss its own startup lock.
        let ours = selected(&preference, code)?;
        if ours == Some(false) || (ours.is_none() && code != SUITE && self.suite_has_data(feature))
        {
            return Ok(None);
        }
        let Some(lock) = instance::try_lock(&dir)? else {
            return Ok(None);
        };
        // A switch may have completed while we acquired the lock.
        if let Some(ours) = selected(&preference, code)? {
            return Ok(ours.then_some(lock));
        }
        write_preference(&dir, &preference, code)?;
        Ok(Some(lock))
    }

    fn switch(
        &self,
        target: Product,
        feature: &str,
        import_history: bool,
        migrate: impl FnOnce(&Path, &Path) -> Result<(), String>,
    ) -> io::Result<()> {
        let dir = self.address(target.code(), feature)?;
        if import_history && feature != CLIPBOARD {
            return Err(io::Error::new(
                io::ErrorKind::InvalidInput,
                "only clipboard history can be imported",
            ));
        }
        instance::prepare_directory(&self.root())?;
        let busy = || io::Error::other("Quit the other app before switching.");
        let _feature_lock = instance::try_lock(&dir)?.ok_or_else(busy)?;
        // Old suites do not know about feature locks. Keep the source app
        // stopped through the final preference write, including during an
        // import of a large database. Never accept a path from the renderer.
        let _source_lock;
        if import_history {
            let source = if target == Product::Suite {
                Product::Clipboard
            } else {
                Product::Suite
            };
            _source_lock = instance::try_lock(&self.config.join(source.id()).join("activations"))?
                .ok_or_else(busy)?;
            migrate(
                &self.config.join(source.title()),
                &self.config.join(target.title()),
            )
            .map_err(io::Error::other)?;
        } else if target != Product::Suite && self.legacy_running()? {
            return Err(busy());
        }
        write_preference(&dir, &dir.join("owner"), target.code())
    }
}

fn write_preference(dir: &Path, path: &Path, code: &str) -> io::Result<()> {
    let mut tmp = tempfile::NamedTempFile::new_in(dir)?;
    tmp.write_all(code.as_bytes())?;
    tmp.as_file().sync_all()?;
    tmp.persist(path)?;
    Ok(())
}

fn is_show_request(args: &[String]) -> bool {
    matches!(args, [verb] if verb == SHOW)
}

pub(crate) fn acquire(app: &DesktopHost) -> io::Result<(Vec<instance::Instance>, bool, bool)> {
    let profile = Profile::current()?;
    let code = product::code();
    let mut locks = Vec::new();
    if code == SUITE {
        // Older suites only hold the application lock. Retain a second lock
        // so a standalone can tell that this host honors feature ownership.
        instance::prepare_directory(&profile.root())?;
        let marker = instance::try_lock(&profile.root().join("suite-v1"))?
            .ok_or_else(|| io::Error::other("another suite is already running"))?;
        locks.push(instance::Instance::lock_only(marker));
    }
    let mut acquire_one = |feature: &'static str| -> io::Result<bool> {
        if code != SUITE && code != feature {
            return Ok(false);
        }
        let Some(lock) = profile.reserve(code, feature)? else {
            return Ok(false);
        };
        let app = app.clone();
        locks.push(instance::watch(
            profile.address(code, feature)?,
            lock,
            move |args| {
                if !is_show_request(&args) {
                    return;
                }
                // Derive the target from the locked directory. No peer-provided
                // command, feature name or path is forwarded to the host.
                if app
                    .state::<PendingActivations>()
                    .push(vec!["--show-feature".into(), feature.into()])
                    .is_some()
                {
                    product::open(&app, feature);
                }
            },
        )?);
        Ok(true)
    };
    let clipboard = acquire_one(CLIPBOARD)?;
    let input = acquire_one(INPUT)?;
    Ok((locks, clipboard, input))
}

pub(crate) fn activate(feature: &str) -> Result<(), String> {
    let profile = Profile::current().map_err(|e| e.to_string())?;
    let dir = profile
        .address(product::code(), feature)
        .map_err(|e| e.to_string())?;
    if !instance::is_running(&dir).map_err(|e| e.to_string())? {
        return Err("Open the other app or choose Manage in this app.".into());
    }
    instance::publish(&dir, &[SHOW.to_owned()]).map_err(|e| e.to_string())
}

// A local copy does not grant consent to publish that history to paired
// devices. Apply the same policy to the recovery file, including a first
// import into the suite, where the default would otherwise enable sync.
fn local_import_settings(
    settings: &SettingsManager,
    target: &Path,
    source_history_enabled: bool,
) -> Result<(), String> {
    let mut next = settings.snapshot();
    next.clipboard_sync_enabled = false;
    next.clipboard_enabled &= source_history_enabled;
    let saved = settings.save(next)?;
    let bytes = serde_json::to_vec_pretty(&saved).map_err(|e| e.to_string())?;
    crate::infrastructure::durable_file::replace_private(&target.join("settings.json.bak"), &bytes)
        .map_err(|e| e.to_string())
}

pub(crate) fn claim(
    feature: &str,
    import_history: bool,
    settings: &SettingsManager,
) -> Result<(), String> {
    let profile = Profile::current().map_err(|e| e.to_string())?;
    profile
        .switch(
            product::current(),
            feature,
            import_history,
            |source, target| {
                super::clipboard_migration::import_history(source, target, |history_enabled| {
                    local_import_settings(settings, target, history_enabled)
                })
            },
        )
        .map_err(|e| e.to_string())
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;

    fn isolated() -> (tempfile::TempDir, Profile) {
        assert!(tokio::runtime::Handle::try_current().is_err());
        let dir = tempfile::tempdir().unwrap();
        let profile = Profile {
            config: dir.path().join("config"),
            data: dir.path().join("data"),
        };
        (dir, profile)
    }

    fn switch(profile: &Profile, target: Product, feature: &str) -> io::Result<()> {
        profile.switch(target, feature, false, |_, _| panic!("unexpected import"))
    }

    #[test]
    fn import_requires_both_locks_and_switches_only_after_success() {
        let (_dir, p) = isolated();
        let feature = p.address(SUITE, CLIPBOARD).unwrap();
        let owner = feature.join("owner");
        let app = p.config.join(Product::Suite.id()).join("activations");
        fn migrate(_: &Path, _: &Path) -> Result<(), String> {
            panic!("unexpected import")
        }
        let lock = p.reserve(SUITE, CLIPBOARD).unwrap().unwrap();
        assert!(p
            .switch(Product::Clipboard, CLIPBOARD, true, migrate)
            .is_err());
        drop(lock);
        let lock = instance::try_lock(&app).unwrap().unwrap();
        assert!(p
            .switch(Product::Clipboard, CLIPBOARD, true, migrate)
            .is_err());
        drop(lock);
        assert!(p.switch(Product::Input, INPUT, true, migrate).is_err());
        assert!(p
            .switch(Product::Clipboard, CLIPBOARD, true, |src, dst| {
                assert_eq!(src, p.config.join("ArcRelay"));
                assert_eq!(dst, p.config.join("ArcRelay Clipboard"));
                assert!(instance::is_running(&feature).unwrap());
                assert!(instance::is_running(&app).unwrap());
                Err("could not copy".into())
            })
            .is_err());
        assert_eq!(fs::read_to_string(&owner).unwrap(), SUITE);
        p.switch(Product::Clipboard, CLIPBOARD, true, |_, _| {
            assert_eq!(fs::read_to_string(&owner).unwrap(), SUITE);
            Ok(())
        })
        .unwrap();
        assert_eq!(fs::read_to_string(&owner).unwrap(), CLIPBOARD);
        p.switch(Product::Suite, CLIPBOARD, true, |src, dst| {
            assert_eq!(src, p.config.join("ArcRelay Clipboard"));
            assert_eq!(dst, p.config.join("ArcRelay"));
            Ok(())
        })
        .unwrap();
        assert_eq!(fs::read_to_string(&owner).unwrap(), SUITE);
    }

    #[test]
    fn imported_history_stays_local_even_after_settings_recovery() {
        for (source_enabled, target_enabled) in [(false, true), (true, false), (true, true)] {
            let (_dir, p) = isolated();
            let target = p.config.join("ArcRelay");
            let settings = SettingsManager::new(&target).unwrap();
            let mut previous = settings.snapshot();
            previous.clipboard_sync_enabled = true;
            previous.clipboard_enabled = target_enabled;
            previous.device_name = "Desk".to_owned();
            settings.save(previous).unwrap();
            local_import_settings(&settings, &target, source_enabled).unwrap();
            let saved = settings.snapshot();
            assert!(!saved.clipboard_sync_enabled);
            assert_eq!(saved.clipboard_enabled, source_enabled && target_enabled);
            assert_eq!(saved.device_name, "Desk");
            assert_eq!(SettingsManager::new(&target).unwrap().snapshot(), saved);
            fs::write(target.join("settings.json"), b"broken").unwrap();
            assert_eq!(SettingsManager::new(&target).unwrap().snapshot(), saved);
        }
    }

    #[test]
    fn owners_are_exclusive_and_switches_survive_restart() {
        let (_dir, p) = isolated();
        let clipboard = p.reserve(CLIPBOARD, CLIPBOARD).unwrap().unwrap();
        let _input = p.reserve(SUITE, INPUT).unwrap().unwrap();
        assert!(p.reserve(SUITE, CLIPBOARD).unwrap().is_none());
        assert!(switch(&p, Product::Suite, CLIPBOARD).is_err());
        assert!(switch(&p, Product::Input, INPUT).is_err());
        drop(clipboard);
        assert!(p.reserve(SUITE, CLIPBOARD).unwrap().is_none());
        switch(&p, Product::Suite, CLIPBOARD).unwrap();
        assert!(p.reserve(CLIPBOARD, CLIPBOARD).unwrap().is_none());
        assert!(p.reserve(SUITE, CLIPBOARD).unwrap().is_some());
    }

    #[test]
    fn legacy_suite_is_not_replaced_by_a_standalone() {
        let (_dir, p) = isolated();
        let dir = p.config.join(super::super::IDENTIFIER).join("activations");
        let legacy = instance::try_lock(&dir).unwrap().unwrap();
        assert!(switch(&p, Product::Input, INPUT).is_err());
        assert_eq!(fs::read_dir(&dir).unwrap().count(), 1);
        let marker = instance::try_lock(&p.root().join("suite-v1"))
            .unwrap()
            .unwrap();
        assert!(p.reserve(INPUT, INPUT).unwrap().is_some());
        drop(marker);
        drop(legacy);
        fs::create_dir_all(p.config.join("ArcRelay")).unwrap();
        fs::write(p.config.join("ArcRelay/clipboard.sqlite3"), b"original").unwrap();
        assert!(p.reserve(CLIPBOARD, CLIPBOARD).unwrap().is_none());
        switch(&p, Product::Clipboard, CLIPBOARD).unwrap();
        assert_eq!(
            fs::read(p.config.join("ArcRelay/clipboard.sqlite3")).unwrap(),
            b"original"
        );
    }

    #[test]
    fn unknown_preference_requires_explicit_recovery() {
        let (_dir, p) = isolated();
        let dir = p.address(INPUT, INPUT).unwrap();
        fs::create_dir_all(&dir).unwrap();
        fs::write(dir.join("owner"), "unknown").unwrap();
        assert!(p.reserve(INPUT, INPUT).unwrap().is_none());
        switch(&p, Product::Input, INPUT).unwrap();
        assert_eq!(fs::read_to_string(dir.join("owner")).unwrap(), INPUT);
    }

    #[test]
    fn native_watcher_forwards_only_the_fixed_activation() {
        use std::{sync::mpsc, time::Duration};

        let (_dir, p) = isolated();
        let dir = p.address(CLIPBOARD, CLIPBOARD).unwrap();
        let lock = p.reserve(CLIPBOARD, CLIPBOARD).unwrap().unwrap();
        let (tx, rx) = mpsc::channel();
        let listener = instance::watch(dir.clone(), lock, move |args| {
            tx.send(is_show_request(&args)).unwrap();
        })
        .unwrap();
        assert!(instance::is_running(&dir).unwrap());
        instance::publish(&dir, &[SHOW.into(), "unexpected".into()]).unwrap();
        assert!(!rx.recv_timeout(Duration::from_secs(10)).unwrap());
        instance::publish(&dir, &[SHOW.into()]).unwrap();
        assert!(rx.recv_timeout(Duration::from_secs(10)).unwrap());
        drop(listener);
        assert!(!instance::is_running(&dir).unwrap());
    }

    #[test]
    fn only_the_owned_feature_and_exact_show_message_can_be_used() {
        let (_dir, p) = isolated();
        assert!(switch(&p, Product::Clipboard, INPUT).is_err());
        assert!(p.reserve(INPUT, CLIPBOARD).is_err());
        assert!(switch(&p, Product::Suite, "../outside").is_err());
        assert!(is_show_request(&[SHOW.into()]));
        assert!(!is_show_request(&[]));
        assert!(!is_show_request(&["--share".into()]));
        assert!(!is_show_request(&[SHOW.into(), "/tmp/secret".into()]));
    }
}
