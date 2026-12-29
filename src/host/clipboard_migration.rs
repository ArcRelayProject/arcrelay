//! Opt-in, offline copy. The caller holds the feature and source application
//! locks until installation and the subsequent ownership change have finished.
use sqlx::{sqlite::SqliteConnectOptions, ConnectOptions, Connection, SqliteConnection};
#[cfg(unix)]
use std::os::unix::fs::PermissionsExt;
use std::{fs, io, path::Path};

const DATABASE: &str = "clipboard.sqlite3";
const WAL: &str = "clipboard.sqlite3-wal";
const JOURNAL: &str = "clipboard.sqlite3-journal";
const SETTINGS_ERROR: &str =
    "Cannot verify clipboard privacy. Save settings in the source app, quit it and try again.";
const DATABASE_ERROR: &str =
    "Cannot read the source history. Open the source app, quit it and try again.";
const INSTALL_ERROR: &str = "Cannot save the clipboard history. Check permissions and free space.";

fn file_size(path: &Path) -> io::Result<Option<u64>> {
    match fs::symlink_metadata(path) {
        Ok(meta) if meta.is_file() => Ok(Some(meta.len())),
        Ok(_) => Err(io::Error::other("Expected a regular file")),
        Err(e) if e.kind() == io::ErrorKind::NotFound => Ok(None),
        Err(e) => Err(e),
    }
}

fn check_destination(target: &Path) -> Result<(), String> {
    for name in [DATABASE, WAL, "clipboard.sqlite3-shm", JOURNAL] {
        if !matches!(file_size(&target.join(name)), Ok(None)) {
            return Err("This app already has clipboard data. Import cannot replace it.".into());
        }
    }
    Ok(())
}

fn check_privacy(source: &Path) -> Result<bool, String> {
    #[derive(serde::Deserialize)]
    #[serde(rename_all = "camelCase")]
    struct Privacy {
        clipboard_lock_when_owner_unconfirmed: bool,
        #[serde(default)]
        clipboard_enabled: bool,
    }

    // Never default an absent lock flag, or recover from a stale backup.
    let path = source.join("settings.json");
    if !matches!(file_size(&path), Ok(Some(1..))) {
        return Err(SETTINGS_ERROR.into());
    }
    let bytes = fs::read(path).map_err(|_| SETTINGS_ERROR)?;
    let privacy: Privacy = serde_json::from_slice(&bytes).map_err(|_| SETTINGS_ERROR)?;
    if privacy.clipboard_lock_when_owner_unconfirmed {
        return Err(
            "History protected by the source app's presence lock cannot be imported.".into(),
        );
    }
    // If normal settings loading would fall back to a backup, the primary
    // file alone cannot establish the source app's actual privacy setting.
    serde_json::from_slice::<crate::settings::AppSettings>(&bytes).map_err(|_| SETTINGS_ERROR)?;
    Ok(privacy.clipboard_enabled)
}

pub(super) fn import_history(
    source: &Path,
    target: &Path,
    before_install: impl FnOnce(bool) -> Result<(), String>,
) -> Result<(), String> {
    check_destination(target)?;
    let enabled = check_privacy(source)?;
    if !matches!(file_size(&source.join(DATABASE)), Ok(Some(1..)))
        || !matches!(file_size(&source.join(JOURNAL)), Ok(None | Some(0)))
    {
        return Err(DATABASE_ERROR.into());
    }

    fs::create_dir_all(target).map_err(|_| INSTALL_ERROR)?;
    let mut builder = tempfile::Builder::new();
    builder.prefix(".clipboard-import-");
    #[cfg(unix)]
    builder.permissions(fs::Permissions::from_mode(0o700));
    let staging = builder.tempdir_in(target).map_err(|_| INSTALL_ERROR)?;
    let staged = staging.path().join(DATABASE);

    // Immutable access skips SQLite's WAL. When a stopped app has committed
    // frames left over, let SQLite rebuild the index on a private copy. Even
    // read-only access to the original WAL could create or change its -shm.
    let wal = source.join(WAL);
    let has_wal = file_size(&wal).map_err(|_| DATABASE_ERROR)?.unwrap_or(0) > 0;
    let mut input = source.join(DATABASE);
    if has_wal {
        let copy = staging.path().join("source.sqlite3");
        fs::copy(&input, &copy).map_err(|_| INSTALL_ERROR)?;
        fs::copy(wal, staging.path().join("source.sqlite3-wal")).map_err(|_| INSTALL_ERROR)?;
        input = copy;
    }

    // A one-shot worker also supports callers already inside spawn_blocking.
    // All SQLx handles close here, before publication or runtime teardown.
    let history_enabled = std::thread::scope(|scope| {
        std::thread::Builder::new()
            .name("clipboard-import".into())
            .spawn_scoped(scope, || {
                tokio::runtime::Builder::new_current_thread()
                    .enable_all()
                    .build()
                    .map_err(|_| INSTALL_ERROR)?
                    .block_on(snapshot(&input, has_wal, &staged))
            })
            .map_err(|_| INSTALL_ERROR)?
            .join()
            .map_err(|_| INSTALL_ERROR)?
    })?;

    #[cfg(unix)]
    fs::set_permissions(&staged, fs::Permissions::from_mode(0o600)).map_err(|_| INSTALL_ERROR)?;
    fs::File::options()
        .read(true)
        .write(true)
        .open(&staged)
        .and_then(|file| file.sync_all())
        .map_err(|_| INSTALL_ERROR)?;
    let staged = tempfile::TempPath::try_from_path(staged).map_err(|_| INSTALL_ERROR)?;
    check_destination(target)?;
    before_install(enabled && history_enabled)?;
    check_destination(target)?;
    staged
        .persist_noclobber(target.join(DATABASE))
        .map_err(|_| INSTALL_ERROR)?;
    #[cfg(unix)]
    let _ = fs::File::open(target).and_then(|dir| dir.sync_all());
    Ok(())
}

async fn snapshot(input: &Path, has_wal: bool, staged: &Path) -> Result<bool, &'static str> {
    let options = SqliteConnectOptions::new()
        .filename(input)
        .read_only(true)
        .immutable(!has_wal)
        .disable_statement_logging();
    let mut source = SqliteConnection::connect_with(&options)
        .await
        .map_err(|_| DATABASE_ERROR)?;
    // Copy every table together, including tombstones, local policy and OCR.
    // The next launch will use the regular migrator on the destination only.
    let copy = sqlx::query("VACUUM main INTO ?")
        .bind(staged.to_str().ok_or(INSTALL_ERROR)?)
        .execute(&mut source)
        .await;
    source.close().await.map_err(|_| DATABASE_ERROR)?;
    copy.map_err(|_| "Cannot copy clipboard history. Check the source database and free space.")?;

    let mut db = SqliteConnection::connect_with(&options.filename(staged).immutable(true))
        .await
        .map_err(|_| INSTALL_ERROR)?;
    let result = validate(&mut db).await;
    db.close().await.map_err(|_| INSTALL_ERROR)?;
    result.map_err(|_| "Clipboard history is damaged or incompatible with this version.")
}

async fn validate(db: &mut SqliteConnection) -> sqlx::Result<bool> {
    let check: String = sqlx::query_scalar("PRAGMA integrity_check")
        .fetch_one(&mut *db)
        .await?;
    if check != "ok"
        || sqlx::query("PRAGMA foreign_key_check")
            .fetch_optional(&mut *db)
            .await?
            .is_some()
    {
        return Err(sqlx::Error::Protocol(
            "Clipboard integrity check failed".into(),
        ));
    }
    // The v5 migration DROPS the legacy tables. Never install an older
    // database that would appear to import successfully and then lose data.
    sqlx::query_scalar(
        "SELECT history_enabled FROM clipboard_state WHERE id=1 AND history_enabled IN (0,1)
         AND EXISTS (SELECT 1 FROM seaql_migrations WHERE version='m20260814_recreate_clipboard_schema_v5')
         AND NOT EXISTS (SELECT 1 FROM seaql_migrations WHERE version GLOB 'm[0-9]*'
                         AND version > 'm20261113_clipboard_sensitive_rules')",
    )
    .fetch_one(db)
    .await
}

#[cfg(test)]
mod tests {
    use super::*;
    use arcrelay_core::infrastructure::clipboard_test_support::TestClipboardRepository;
    use tempfile::TempDir;

    const SETTINGS: &str = r#"{"clipboardLockWhenOwnerUnconfirmed":false,"clipboardEnabled":true}"#;

    fn fixture() -> (TempDir, TempDir, tokio::runtime::Runtime) {
        assert!(tokio::runtime::Handle::try_current().is_err());
        let source = tempfile::tempdir().unwrap();
        let target = tempfile::tempdir().unwrap();
        fs::write(source.path().join("settings.json"), SETTINGS).unwrap();
        let runtime = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .unwrap();
        (source, target, runtime)
    }

    async fn seed(dir: &Path) -> SqliteConnection {
        let path = dir.join(DATABASE);
        // Use the production schema (including FTS), never a native clipboard.
        let _store = TestClipboardRepository::open(Some(&path)).await.unwrap();
        let mut db = SqliteConnection::connect_with(
            &SqliteConnectOptions::new()
                .filename(path)
                .pragma("wal_autocheckpoint", "0"),
        )
        .await
        .unwrap();
        sqlx::query("PRAGMA wal_checkpoint(TRUNCATE)")
            .execute(&mut db)
            .await
            .unwrap();
        sqlx::raw_sql(r#"
            INSERT INTO clipboard_entries
              (kind,text_syntax,content_hash,sync_id,source_device_id,source_device_name,
               updated_by_device_id,preview,search_text,first_captured_at_ms,captured_at_ms,
               size_bytes,storage_bytes,favorite_updated_by_device_id,deleted)
            VALUES (1,'plain','a','live','src','Desk','src','hello','hello',1,1,5,5,'src',0),
                   (1,'plain','b','gone','src','Desk','src','','',2,2,0,0,'src',1);
            INSERT INTO clipboard_payloads (entry_id, text_payload) VALUES (1,'hello');
            INSERT INTO clipboard_labels (id,name,normalized_name,color,revision,updated_by_device_id)
              VALUES ('x','Tag','tag','#ffffff',1,'src');
            INSERT INTO clipboard_entry_labels VALUES ('live','x',1,1,'src');
            INSERT INTO clipboard_collections VALUES ('c','{"name":"group"}');
            UPDATE clipboard_state SET retention_days=90,save_sensitive=1,
                sensitive_rules_json='{"customKeywords":["fixture"]}',history_enabled=0;
        "#).execute(&mut db).await.unwrap();
        db
    }

    #[test]
    fn imports_committed_wal_payloads_and_policies_without_touching_source_or_identity() {
        let (src, dst, rt) = fixture();
        let source = src.path();
        let target = dst.path();
        fs::write(source.join("identity"), "source").unwrap();
        fs::write(source.join("pairing"), "private").unwrap();
        fs::write(target.join("settings.json"), "target").unwrap();
        let writer = rt.block_on(seed(source));
        let original = [DATABASE, WAL, "clipboard.sqlite3-shm"]
            .map(|name| fs::read(source.join(name)).unwrap());
        assert!(!original[1].is_empty());
        import_history(source, target, |enabled| {
            assert!(!enabled);
            assert!(!target.join(DATABASE).exists());
            Ok(())
        })
        .unwrap();
        for (name, expected) in [DATABASE, WAL, "clipboard.sqlite3-shm"]
            .into_iter()
            .zip(original)
        {
            assert_eq!(fs::read(source.join(name)).unwrap(), expected);
        }
        assert_eq!(
            fs::read_to_string(target.join("settings.json")).unwrap(),
            "target"
        );
        assert_eq!(fs::read_dir(target).unwrap().count(), 2);
        #[cfg(unix)]
        assert_eq!(
            fs::metadata(target.join(DATABASE))
                .unwrap()
                .permissions()
                .mode()
                & 0o777,
            0o600
        );
        rt.block_on(async {
            writer.close().await.unwrap();
            let path = target.join(DATABASE);
            let store = TestClipboardRepository::open(Some(&path))
                .await
                .unwrap()
                .service();
            assert_eq!(store.text_content(1).await.unwrap(), "hello");
            assert_eq!(store.labels().await.unwrap()[0].name, "Tag");
            let policy = store.policy().await.unwrap();
            assert!(!policy.history_enabled && policy.save_sensitive);
            assert_eq!(policy.retention_days, 90);
            assert_eq!(
                store.sensitive_settings().await.unwrap().custom_keywords,
                ["fixture"]
            );
            let mut db =
                SqliteConnection::connect_with(&SqliteConnectOptions::new().filename(path))
                    .await
                    .unwrap();
            let (deleted, attached, group): (bool, bool, String) = sqlx::query_as(
                "SELECT (SELECT deleted FROM clipboard_entries WHERE sync_id='gone'),
                        (SELECT attached FROM clipboard_entry_labels WHERE label_id='x'),
                        (SELECT document FROM clipboard_collections WHERE id='c')",
            )
            .fetch_one(&mut db)
            .await
            .unwrap();
            assert!(deleted && attached);
            assert_eq!(group, r#"{"name":"group"}"#);
            db.close().await.unwrap();
        });
    }

    #[test]
    fn refuses_missing_ambiguous_or_protected_settings_even_with_an_unlocked_backup() {
        let (src, dst, _rt) = fixture();
        let path = src.path().join("settings.json");
        fs::rename(&path, src.path().join("settings.json.bak")).unwrap();
        for content in [
            None,
            Some("{"),
            Some("{}"),
            Some(r#"{"clipboardLockWhenOwnerUnconfirmed":true}"#),
            Some(r#"{"clipboardLockWhenOwnerUnconfirmed":false,"revision":"invalid"}"#),
        ] {
            if let Some(content) = content {
                fs::write(&path, content).unwrap();
            }
            let err = import_history(src.path(), dst.path(), |_| panic!("unexpected install"))
                .unwrap_err();
            assert!(err == SETTINGS_ERROR || err.contains("presence lock"));
        }
        assert_eq!(fs::read_dir(dst.path()).unwrap().count(), 0);
    }

    #[test]
    fn refuses_existing_database_or_sidecars_even_when_empty() {
        let (src, dst, _rt) = fixture();
        for file in [DATABASE, WAL, JOURNAL, "clipboard.sqlite3-shm"] {
            let path = dst.path().join(file);
            fs::write(&path, []).unwrap();
            let err = import_history(src.path(), dst.path(), |_| panic!("unexpected install"))
                .unwrap_err();
            assert!(err.contains("already"));
            assert_eq!(fs::metadata(&path).unwrap().len(), 0);
            fs::remove_file(path).unwrap();
        }
    }

    #[test]
    fn preserves_disabled_source_settings_and_never_replaces_another_install() {
        let (src, dst, rt) = fixture();
        let source = src.path();
        let target = dst.path();
        rt.block_on(async {
            let mut db = seed(source).await;
            sqlx::query("UPDATE clipboard_state SET history_enabled=1")
                .execute(&mut db)
                .await
                .unwrap();
            db.close().await.unwrap();
        });
        let failed = import_history(source, target, |enabled| {
            assert!(enabled);
            Err("stop".into())
        });
        assert_eq!(failed.unwrap_err(), "stop");
        assert_eq!(fs::read_dir(target).unwrap().count(), 0);
        fs::write(
            source.join("settings.json"),
            SETTINGS.replace("true", "false"),
        )
        .unwrap();
        let raced = import_history(source, target, |enabled| {
            assert!(!enabled);
            fs::write(target.join(DATABASE), "competing install").unwrap();
            Ok(())
        });
        assert!(raced.is_err());
        assert_eq!(
            fs::read_to_string(target.join(DATABASE)).unwrap(),
            "competing install"
        );
        assert_eq!(fs::read_dir(target).unwrap().count(), 1);
    }

    #[test]
    fn invalid_or_pre_recreation_database_never_reaches_install() {
        let (src, dst, rt) = fixture();
        let source = src.path();
        let target = dst.path();
        rt.block_on(async {
            let mut db = seed(source).await;
            sqlx::query("DELETE FROM seaql_migrations WHERE version LIKE '%schema_v5'")
                .execute(&mut db)
                .await
                .unwrap();
            db.close().await.unwrap();
        });
        let attempt = || import_history(source, target, |_| panic!("unexpected install"));
        assert!(attempt().unwrap_err().contains("incompatible"));
        fs::write(source.join(DATABASE), "invalid").unwrap();
        assert!(attempt().is_err());
        assert_eq!(fs::read_dir(target).unwrap().count(), 0);
    }
}
