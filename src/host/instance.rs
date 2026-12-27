//! One host per user. Publish activation arguments atomically next to the
//! advisory lock. Watch before the initial scan so a launch during setup
//! cannot disappear. A crashed process releases the lock automatically.
use fs2::FileExt;
use notify::Watcher;
use std::{
    fs::{self, File},
    io::{self, Write},
    path::{Path, PathBuf},
    sync::mpsc,
};
const MAX: u64 = 1024 * 1024;

pub struct Instance {
    _lock: File,
    _watcher: notify::RecommendedWatcher,
}

fn claim(root: &Path, args: &[String]) -> io::Result<Option<File>> {
    fs::create_dir_all(root)?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::{MetadataExt, PermissionsExt};
        let meta = fs::symlink_metadata(root)?;
        if !meta.is_dir() || meta.uid() != unsafe { libc::geteuid() } {
            return Err(io::Error::other("invalid activation directory"));
        }
        fs::set_permissions(root, fs::Permissions::from_mode(0o700))?;
    }
    let lock = File::options()
        .create(true)
        .truncate(false)
        .read(true)
        .write(true)
        .open(root.join("instance.lock"))?;
    match FileExt::try_lock_exclusive(&lock) {
        Ok(()) => return Ok(Some(lock)),
        Err(e) if e.raw_os_error() == fs2::lock_contended_error().raw_os_error() => {}
        Err(e) => return Err(e),
    }
    let data = serde_json::to_vec(args)?;
    if data.len() as u64 > MAX {
        return Err(io::Error::other("activation arguments too large"));
    }
    let mut tmp = tempfile::NamedTempFile::new_in(root)?;
    tmp.write_all(&data)?;
    tmp.persist_noclobber(root.join(format!("{}.launch", uuid::Uuid::new_v4())))?;
    Ok(None)
}

fn drain(root: &Path, activate: &impl Fn(Vec<String>)) -> io::Result<()> {
    for entry in fs::read_dir(root)? {
        let entry = entry?;
        let path = entry.path();
        if path.extension().is_none_or(|ext| ext != "launch") || !entry.file_type()?.is_file() {
            continue;
        }
        let args = if entry.metadata()?.len() <= MAX {
            serde_json::from_slice::<Vec<String>>(&fs::read(&path)?).ok()
        } else {
            None
        };
        fs::remove_file(&path)?;
        if let Some(args) = args {
            activate(args);
        }
    }
    Ok(())
}

pub fn acquire(
    root: PathBuf,
    activate: impl Fn(Vec<String>) + Send + 'static,
) -> io::Result<Option<Instance>> {
    let Some(lock) = claim(
        &root,
        &std::env::args_os()
            .map(|s| s.to_string_lossy().into_owned())
            .collect::<Vec<_>>(),
    )?
    else {
        return Ok(None);
    };
    let (send, rx) = mpsc::sync_channel(1);
    let mut watcher = notify::recommended_watcher(move |event: notify::Result<notify::Event>| {
        if event.as_ref().is_ok_and(|e| e.kind.is_access()) {
            return;
        }
        let _ = send.try_send(());
    })
    .map_err(io::Error::other)?;
    watcher
        .watch(&root, notify::RecursiveMode::NonRecursive)
        .map_err(io::Error::other)?;
    std::thread::Builder::new()
        .name("arcrelay-activations".into())
        .spawn(move || loop {
            if let Err(error) = drain(&root, &activate) {
                tracing::warn!(%error,"activation delivery failed");
            }
            if rx.recv().is_err() {
                break;
            }
        })?;
    Ok(Some(Instance {
        _lock: lock,
        _watcher: watcher,
    }))
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn second_launch_delivers_arguments_once_and_exit_releases_lock() {
        let dir = tempfile::tempdir().unwrap();
        let lock = claim(dir.path(), &[]).unwrap().unwrap();
        let args = vec!["ArcRelay".into(), "--share".into(), "路径 a".into()];
        assert!(claim(dir.path(), &args).unwrap().is_none());
        let (tx, rx) = mpsc::channel();
        for _ in 0..2 {
            drain(dir.path(), &|a| tx.send(a).unwrap()).unwrap();
        }
        assert_eq!(rx.try_recv().unwrap(), args);
        assert!(rx.try_recv().is_err());
        drop(lock);
        assert!(claim(dir.path(), &[]).unwrap().is_some());
    }
}
