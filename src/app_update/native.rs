//! The published manifest names an asset per platform. Never execute or
//! extract a download before validating its detached signature.
use super::{should_install_update, UpdateChannel, Version};
use base64::{engine::general_purpose::STANDARD, Engine};
use minisign_verify::{PublicKey, Signature};
use serde::Deserialize;
use std::{collections::HashMap, io, time::Duration};

#[derive(Deserialize)]
struct Manifest {
    version: String,
    notes: Option<String>,
    pub_date: Option<String>,
    platforms: HashMap<String, Asset>,
}
#[derive(Clone, Deserialize)]
struct Asset {
    url: String,
    signature: String,
}
#[derive(Clone)]
pub(super) struct Update {
    pub version: String,
    pub body: Option<String>,
    pub date: Option<String>,
    asset: Asset,
}

fn select(
    mut manifest: Manifest,
    channel: UpdateChannel,
    current: &str,
    platform: &str,
) -> Result<Option<Update>, String> {
    let new =
        Version::parse(manifest.version.trim_start_matches('v')).map_err(|e| e.to_string())?;
    let current = Version::parse(current).map_err(|e| e.to_string())?;
    if !should_install_update(channel, &current, &new) {
        return Ok(None);
    }
    let Some(asset) = manifest.platforms.remove(platform) else {
        return Ok(None);
    };
    let url = reqwest::Url::parse(&asset.url).map_err(|e| e.to_string())?;
    if url.scheme() != "https" || asset.signature.trim().is_empty() {
        return Err("invalid update asset".into());
    }
    Ok(Some(Update {
        version: new.to_string(),
        body: manifest.notes,
        date: manifest.pub_date,
        asset,
    }))
}

fn client() -> Result<reqwest::Client, String> {
    let _ = rustls::crypto::ring::default_provider().install_default();
    reqwest::Client::builder()
        .https_only(true)
        .user_agent(format!("ArcRelay/{}", crate::host::VERSION))
        .connect_timeout(Duration::from_secs(15))
        .read_timeout(Duration::from_secs(30))
        .build()
        .map_err(|e| e.to_string())
}

pub(super) async fn check(channel: UpdateChannel, current: &str) -> Result<Option<Update>, String> {
    let response = client()?
        .get(channel.endpoint())
        .header("Cache-Control", "no-cache")
        .timeout(Duration::from_secs(30))
        .send()
        .await
        .and_then(reqwest::Response::error_for_status)
        .map_err(|e| e.to_string())?;
    if response.status() == reqwest::StatusCode::NO_CONTENT {
        return Ok(None);
    }
    let manifest = response
        .json::<Manifest>()
        .await
        .map_err(|e| e.to_string())?;
    let os = if cfg!(target_os = "macos") {
        "darwin"
    } else {
        std::env::consts::OS
    };
    select(
        manifest,
        channel,
        current,
        &format!("{os}-{}", std::env::consts::ARCH),
    )
}

fn credentials(signature: &str) -> Result<(PublicKey, Signature), String> {
    let key = PublicKey::decode(include_str!("public.key")).map_err(|e| e.to_string())?;
    let decoded = STANDARD
        .decode(signature.trim())
        .map_err(|e| e.to_string())?;
    let signature = Signature::decode(std::str::from_utf8(&decoded).map_err(|e| e.to_string())?)
        .map_err(|e| e.to_string())?;
    Ok((key, signature))
}

impl Update {
    pub(super) async fn download_and_install(
        &self,
        mut progress: impl FnMut(usize, Option<u64>),
        done: impl FnOnce(),
    ) -> Result<(), String> {
        use tokio::io::AsyncWriteExt;
        const LIMIT: u64 = 1024 * 1024 * 1024;
        let (key, signature) = credentials(&self.asset.signature)?;
        let mut verifier = key.verify_stream(&signature).map_err(|e| e.to_string())?;
        let mut response = client()?
            .get(&self.asset.url)
            .header("Accept", "application/octet-stream")
            .send()
            .await
            .and_then(reqwest::Response::error_for_status)
            .map_err(|e| e.to_string())?;
        let size = response.content_length();
        if size.is_some_and(|len| len > LIMIT) {
            return Err("update exceeds size limit".into());
        }
        let (file, path) = tempfile::Builder::new()
            .prefix("ArcRelay-")
            .suffix(if cfg!(windows) { ".exe" } else { ".update" })
            .tempfile()
            .map_err(|e| e.to_string())?
            .into_parts();
        let mut file =
            tokio::io::BufWriter::with_capacity(256 * 1024, tokio::fs::File::from_std(file));
        let mut total = 0u64;
        while let Some(chunk) = response.chunk().await.map_err(|e| e.to_string())? {
            total += chunk.len() as u64;
            if total > LIMIT {
                return Err("update exceeds size limit".into());
            }
            verifier.update(&chunk);
            file.write_all(&chunk).await.map_err(|e| e.to_string())?;
            progress(chunk.len(), size);
        }
        file.flush().await.map_err(|e| e.to_string())?;
        verifier.finalize().map_err(|e| e.to_string())?;
        let file = file.into_inner().into_std().await;
        done();
        tokio::task::spawn_blocking(move || {
            use std::io::Seek;
            let mut file = tempfile::NamedTempFile::from_parts(file, path);
            file.rewind()?;
            install(file)
        })
        .await
        .map_err(|e| e.to_string())?
        .map_err(|e| e.to_string())
    }
}

#[cfg(target_os = "macos")]
fn install(data: tempfile::NamedTempFile) -> io::Result<()> {
    use std::{ffi::CString, os::unix::ffi::OsStrExt, process::Command};
    let exe = std::env::current_exe()?;
    let app = exe
        .ancestors()
        .nth(3)
        .filter(|p| p.extension().is_some_and(|ext| ext == "app"))
        .ok_or_else(|| io::Error::other("install ArcRelay in Applications before updating"))?;
    let temp = tempfile::tempdir_in(
        app.parent()
            .ok_or_else(|| io::Error::other("missing application directory"))?,
    )?;
    tar::Archive::new(flate2::read::GzDecoder::new(data)).unpack(temp.path())?;
    let next = temp.path().join("ArcRelay.app");
    if !next.join("Contents/MacOS/arcrelay-desktop").is_file()
        || !Command::new("/usr/bin/codesign")
            .args(["--verify", "--deep", "--strict"])
            .arg(&next)
            .status()?
            .success()
    {
        return Err(io::Error::other("invalid signed application bundle"));
    }
    let installed = CString::new(app.as_os_str().as_bytes())?;
    let replacement = CString::new(next.as_os_str().as_bytes())?;
    // Same-volume atomic exchange. A failed rename leaves the old app intact.
    if unsafe { libc::renamex_np(replacement.as_ptr(), installed.as_ptr(), libc::RENAME_SWAP) } != 0
    {
        return Err(io::Error::last_os_error());
    }
    Ok(())
}

#[cfg(target_os = "windows")]
fn install(data: tempfile::NamedTempFile) -> io::Result<()> {
    use std::process::Command;
    let path = data.into_temp_path();
    Command::new(&path).args(["/P", "/UPDATE", "/R"]).spawn()?;
    path.keep().map_err(|e| e.error)?;
    Ok(())
}

#[cfg(target_os = "linux")]
fn install(mut data: tempfile::NamedTempFile) -> io::Result<()> {
    use std::{
        io::{Read, Seek},
        os::unix::fs::PermissionsExt,
        path::PathBuf,
    };
    let file =
        PathBuf::from(std::env::var_os("APPIMAGE").ok_or_else(|| {
            io::Error::other("use the system package manager to update ArcRelay")
        })?);
    let mut magic = [0; 4];
    data.read_exact(&mut magic)?;
    if &magic != b"\x7fELF" {
        return Err(io::Error::other("expected an AppImage"));
    }
    let mut next = tempfile::NamedTempFile::new_in(
        file.parent()
            .ok_or_else(|| io::Error::other("missing AppImage directory"))?,
    )?;
    data.rewind()?;
    io::copy(&mut data, &mut next)?;
    next.as_file()
        .set_permissions(std::fs::Permissions::from_mode(0o755))?;
    next.persist(file)?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn platform_selection_and_trust_checks_do_not_need_tokio() {
        let manifest = |url: &str| {
            serde_json::from_value(serde_json::json!({"version":"1.1.0","platforms":{"darwin-aarch64":{"url":url,"signature":"invalid"}}})).unwrap()
        };
        let selected = |url| {
            select(
                manifest(url),
                UpdateChannel::Stable,
                "1.0.0",
                "darwin-aarch64",
            )
        };
        assert!(selected("https://example.org/update").unwrap().is_some());
        assert!(selected("http://example.org/update").is_err());
        assert!(select(
            manifest("https://example.org/update"),
            UpdateChannel::Stable,
            "1.0.0",
            "windows-aarch64"
        )
        .unwrap()
        .is_none());
        PublicKey::decode(include_str!("public.key")).unwrap();
        assert!(credentials(&STANDARD.encode("invalid")).is_err());
    }
}
