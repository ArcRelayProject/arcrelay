//! Bridge Rune's OS-owned, lazy promise writer to the host's cancellable download.
//! Only paths travel over the UI pipe. File bytes are never buffered in a view.
use crate::{Host, protocol::Request};
use serde_json::{Value, json};
use std::{
    collections::HashMap,
    fs, io,
    path::Path,
    sync::{LazyLock, Mutex, mpsc},
    time::Duration,
};

type Completed = Result<Value, String>;
static PENDING: LazyLock<Mutex<HashMap<String, mpsc::SyncSender<Completed>>>> =
    LazyLock::new(Default::default);

pub fn complete(tag: &str, result: Completed) {
    if let Some(tx) = PENDING
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .remove(tag)
    {
        let _ = tx.send(result);
    }
}

struct Reservation(String);
impl Drop for Reservation {
    fn drop(&mut self) {
        PENDING
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .remove(&self.0);
    }
}

impl Host {
    pub fn remote_drag(
        &self,
        name: &str,
        peer_id: &str,
        share_id: &str,
        relative_path: &str,
    ) -> rune::DragItem {
        let output = self.requests.clone();
        let args = json!({"peerId":peer_id,"shareId":share_id,"relativePath":relative_path});
        rune::DragItem::new().promise(name, move |destination| {
            let sender = output.ok_or_else(|| io::Error::other("disconnected file service"))?;
            let tag = format!("promise:{}", uuid::Uuid::new_v4());
            let (tx, rx) = mpsc::sync_channel(1);
            PENDING
                .lock()
                .unwrap_or_else(|e| e.into_inner())
                .insert(tag.clone(), tx);
            let _reservation = Reservation(tag.clone());
            sender
                .send(Request::Call {
                    window: "main".into(),
                    tag,
                    command: "prepare_remote_drag".into(),
                    args,
                })
                .map_err(|_| io::Error::other("disconnected file service"))?;
            let prepared = rx
                .recv_timeout(Duration::from_secs(3600))
                .map_err(io::Error::other)?
                .map_err(io::Error::other)?;
            let source = prepared["localPath"]
                .as_str()
                .ok_or_else(|| io::Error::other("missing downloaded file"))?;
            deliver(Path::new(source), destination)
        })
    }
}

fn deliver(source: &Path, destination: &Path) -> io::Result<()> {
    let meta = fs::symlink_metadata(source)?;
    if meta.is_dir() {
        fs::create_dir(destination)?;
        for entry in fs::read_dir(source)? {
            let entry = entry?;
            deliver(&entry.path(), &destination.join(entry.file_name()))?;
        }
    } else if meta.is_file() {
        let mut input = fs::File::open(source)?;
        let mut output = fs::File::create_new(destination)?;
        if let Err(e) = io::copy(&mut input, &mut output).and_then(|_| output.sync_all()) {
            drop(output);
            let _ = fs::remove_file(destination);
            return Err(e);
        }
    } else {
        return Err(io::Error::other(
            "unexpected object in remote drag staging area",
        ));
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn lazy_drop_preserves_existing_destinations_and_nested_entries() {
        let dir = std::env::temp_dir().join(uuid::Uuid::new_v4().to_string());
        let src = dir.join("source");
        let dst = dir.join("dest");
        fs::create_dir_all(src.join("nested")).unwrap();
        fs::write(src.join("nested/file"), b"test").unwrap();
        deliver(&src, &dst).unwrap();
        assert_eq!(fs::read(dst.join("nested/file")).unwrap(), b"test");
        fs::write(src.join("nested/file"), b"changed").unwrap();
        assert_eq!(
            deliver(&src.join("nested/file"), &dst.join("nested/file"))
                .unwrap_err()
                .kind(),
            io::ErrorKind::AlreadyExists
        );
        assert_eq!(fs::read(dst.join("nested/file")).unwrap(), b"test");
        fs::remove_dir_all(dir).unwrap();
    }
}
