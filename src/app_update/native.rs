//! The published manifest names an asset per platform. Never execute or
//! extract a download before validating its detached signature.
use super::{should_install_update, UpdateChannel, Version};
use base64::{engine::general_purpose::STANDARD, Engine};
use minisign_verify::{PublicKey, Signature};
use serde::Deserialize;
use std::{collections::HashMap, io, path::Path, time::Duration};

const MANIFEST_LIMIT: usize = 1024 * 1024;
const PAYLOAD_LIMIT: u64 = 1024 * 1024 * 1024;
const STANDALONE_PLATFORMS: [&str; 4] = [
    "darwin-aarch64",
    "darwin-x86_64",
    "windows-aarch64",
    "windows-x86_64",
];

#[derive(Clone, Deserialize)]
struct Manifest {
    product_id: Option<String>,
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
    url: String,
    key: PublicKey,
    signature: Signature,
}

/// These values come from the installed product, never from the manifest.
#[derive(Clone, Copy)]
struct Standalone {
    id: &'static str,
    name: &'static str,
    repo: &'static str,
    public_key: &'static str,
}

impl Standalone {
    fn current() -> Result<Option<Self>, String> {
        if crate::product::is_suite() {
            return Ok(None);
        }
        Ok(Some(Self {
            id: crate::product::bundle_id(),
            name: crate::product::name(),
            repo: crate::product::repo(),
            public_key: crate::product::updater_key().ok_or("missing product update key")?,
        }))
    }

    fn asset_url(self, version: &Version, platform: &str) -> Result<String, String> {
        let filename = self.asset_filename(version, platform)?;
        Ok(format!(
            "https://github.com/{}/releases/download/v{version}/{filename}",
            self.repo
        ))
    }

    fn asset_filename(self, version: &Version, platform: &str) -> Result<String, String> {
        let suffix = match platform {
            "darwin-aarch64" => "aarch64.app.tar.gz",
            "darwin-x86_64" => "x64.app.tar.gz",
            "windows-aarch64" => "arm64-setup.exe",
            "windows-x86_64" => "x64-setup.exe",
            _ => return Err("unsupported standalone update platform".into()),
        };
        let prefix = self.name.replace(' ', "");
        Ok(format!("{prefix}_{version}_{suffix}"))
    }
}

/// Run the installed client's selection and signature checks for all four
/// standalone installers before publishing a release. This path never connects
/// to the network, launches an installer or opens a user profile.
pub fn verify_release_assets(
    directory: &Path,
    product_id: &'static str,
    name: &'static str,
    repo: &'static str,
    version: &'static str,
    public_key: &'static str,
) -> Result<(), String> {
    use std::io::Read;
    let product = Standalone {
        id: product_id,
        name,
        repo,
        public_key,
    };
    let mut bytes = Vec::new();
    std::fs::File::open(directory.join("latest.json"))
        .and_then(|file| file.take(MANIFEST_LIMIT as u64 + 1).read_to_end(&mut bytes))
        .map_err(|e| e.to_string())?;
    let manifest = parse_manifest(&bytes)?;
    if manifest.version != version || manifest.platforms.len() != STANDALONE_PLATFORMS.len() {
        return Err("release manifest does not match the application build".into());
    }
    let version = Version::parse(version).map_err(|e| e.to_string())?;
    let mut buffer = [0u8; 64 * 1024];
    for platform in STANDALONE_PLATFORMS {
        // Simulate an older client. Every stable version is newer than 0.0.0-0.
        let update = select(
            manifest.clone(),
            UpdateChannel::Stable,
            "0.0.0-0",
            platform,
            Some(product),
        )?
        .ok_or_else(|| format!("missing update for {platform}"))?;
        let path = directory.join(product.asset_filename(&version, platform)?);
        let metadata = path
            .symlink_metadata()
            .map_err(|e| format!("{platform}: {e}"))?;
        if !metadata.is_file() || !(1..=PAYLOAD_LIMIT).contains(&metadata.len()) {
            return Err(format!("invalid installer for {platform}"));
        }
        let mut file = std::fs::File::open(path).map_err(|e| e.to_string())?;
        let mut verifier = update
            .key
            .verify_stream(&update.signature)
            .map_err(|e| e.to_string())?;
        loop {
            let length = file.read(&mut buffer).map_err(|e| e.to_string())?;
            if length == 0 {
                break;
            }
            verifier.update(&buffer[..length]);
        }
        verifier
            .finalize()
            .map_err(|e| format!("{platform}: {e}"))?;
        #[cfg(target_os = "macos")]
        if platform.starts_with("darwin-") {
            // Exercise the exact replacement path for both signed Mac archives.
            // The target lives only in this private temporary directory.
            let bundle = Bundle {
                id: product_id,
                name,
                executable: crate::product::executable(),
                version: &update.version,
            };
            verify_replacement(file, bundle).map_err(|e| format!("{platform}: {e}"))?;
        }
    }
    Ok(())
}

fn parse_manifest(bytes: &[u8]) -> Result<Manifest, String> {
    if bytes.len() > MANIFEST_LIMIT {
        return Err("update manifest exceeds size limit".into());
    }
    serde_json::from_slice(bytes).map_err(|e| e.to_string())
}

fn select(
    mut manifest: Manifest,
    channel: UpdateChannel,
    current: &str,
    platform: &str,
    product: Option<Standalone>,
) -> Result<Option<Update>, String> {
    let version = manifest
        .version
        .strip_prefix('v')
        .unwrap_or(&manifest.version);
    let new = Version::parse(version).map_err(|e| e.to_string())?;
    let current = Version::parse(current).map_err(|e| e.to_string())?;
    if let Some(product) = product {
        if manifest.product_id.as_deref() != Some(product.id)
            || !new.pre.is_empty()
            || !new.build.is_empty()
            || channel != UpdateChannel::Stable
        {
            return Err("unexpected product or release channel".into());
        }
        // Standalone projects have no suite test channel or downgrade exception.
        if new <= current {
            return Ok(None);
        }
    } else if !should_install_update(channel, &current, &new) {
        return Ok(None);
    }
    let Some(asset) = manifest.platforms.remove(platform) else {
        return Ok(None);
    };
    let url = reqwest::Url::parse(&asset.url).map_err(|e| e.to_string())?;
    if url.scheme() != "https" || asset.signature.trim().is_empty() {
        return Err("invalid update asset".into());
    }
    let public_key = product.map_or(include_str!("public.key"), |p| p.public_key);
    let (key, signature) = credentials(public_key, &asset.signature)?;
    if let Some(product) = product {
        // The detached signature covers these fields as a trusted comment.
        // Its authenticity is checked with the payload before installation.
        let expected = format!("product:{} version:{new} platform:{platform}", product.id);
        if asset.url != product.asset_url(&new, platform)?
            || signature.trusted_comment() != expected
        {
            return Err("update does not match the installed product, version or platform".into());
        }
    }
    Ok(Some(Update {
        version: new.to_string(),
        body: manifest.notes,
        date: manifest.pub_date,
        url: asset.url,
        key,
        signature,
    }))
}

fn client() -> Result<reqwest::Client, String> {
    let _ = rustls::crypto::ring::default_provider().install_default();
    reqwest::Client::builder()
        .https_only(true)
        .user_agent(format!(
            "{}/{}",
            crate::product::executable(),
            crate::product::version()
        ))
        .connect_timeout(Duration::from_secs(15))
        .read_timeout(Duration::from_secs(30))
        .build()
        .map_err(|e| e.to_string())
}

pub(super) async fn check(channel: UpdateChannel, current: &str) -> Result<Option<Update>, String> {
    let mut response = client()?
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
    let mut bytes = Vec::new();
    while let Some(chunk) = response.chunk().await.map_err(|e| e.to_string())? {
        if chunk.len() > MANIFEST_LIMIT - bytes.len() {
            return Err("update manifest exceeds size limit".into());
        }
        bytes.extend_from_slice(&chunk);
    }
    let manifest = parse_manifest(&bytes)?;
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
        Standalone::current()?,
    )
}

fn credentials(public_key: &str, signature: &str) -> Result<(PublicKey, Signature), String> {
    let key = PublicKey::decode(public_key).map_err(|e| e.to_string())?;
    let decoded = STANDARD
        .decode(signature.trim())
        .map_err(|e| e.to_string())?;
    let signature = Signature::decode(std::str::from_utf8(&decoded).map_err(|e| e.to_string())?)
        .map_err(|e| e.to_string())?;
    // Reject signatures with a different key ID or a non-streaming algorithm
    // before offering the user a download.
    key.verify_stream(&signature).map_err(|e| e.to_string())?;
    Ok((key, signature))
}

impl Update {
    pub(super) async fn download_and_install(
        &self,
        mut progress: impl FnMut(usize, Option<u64>),
        done: impl FnOnce(),
    ) -> Result<(), String> {
        use tokio::io::AsyncWriteExt;
        let mut verifier = self
            .key
            .verify_stream(&self.signature)
            .map_err(|e| e.to_string())?;
        let mut response = client()?
            .get(&self.url)
            .header("Accept", "application/octet-stream")
            .send()
            .await
            .and_then(reqwest::Response::error_for_status)
            .map_err(|e| e.to_string())?;
        let size = response.content_length();
        if size.is_some_and(|len| len > PAYLOAD_LIMIT) {
            return Err("update exceeds size limit".into());
        }
        let (file, path) = tempfile::Builder::new()
            .prefix(crate::product::executable())
            .suffix(if cfg!(windows) { ".exe" } else { ".update" })
            .tempfile()
            .map_err(|e| e.to_string())?
            .into_parts();
        let mut file =
            tokio::io::BufWriter::with_capacity(256 * 1024, tokio::fs::File::from_std(file));
        let mut total = 0u64;
        while let Some(chunk) = response.chunk().await.map_err(|e| e.to_string())? {
            total += chunk.len() as u64;
            if total > PAYLOAD_LIMIT {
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
        let version = self.version.clone();
        tokio::task::spawn_blocking(move || {
            use std::io::Seek;
            let mut file = tempfile::NamedTempFile::from_parts(file, path);
            file.rewind()?;
            install(file, &version)
        })
        .await
        .map_err(|e| e.to_string())?
        .map_err(|e| e.to_string())
    }
}

#[cfg(target_os = "macos")]
#[derive(Clone, Copy)]
struct Bundle<'a> {
    id: &'a str,
    name: &'a str,
    executable: &'a str,
    version: &'a str,
}

#[cfg(target_os = "macos")]
fn verify_replacement(mut archive: std::fs::File, bundle: Bundle<'_>) -> io::Result<()> {
    use std::io::Seek;
    let target = tempfile::tempdir()?;
    let previous = target.path().join("Previous.app");
    std::fs::create_dir(&previous)?;
    archive.rewind()?;
    replace_bundle(archive, &previous, bundle)?;
    verify_bundle(&previous, bundle)
}

#[cfg(target_os = "macos")]
fn verify_bundle(app: &Path, bundle: Bundle<'_>) -> io::Result<()> {
    let plist = app.join("Contents/Info.plist");
    for (key, expected) in [
        ("CFBundleIdentifier", bundle.id),
        ("CFBundleExecutable", bundle.executable),
        ("CFBundleShortVersionString", bundle.version),
    ] {
        let value = std::process::Command::new("/usr/bin/plutil")
            .args(["-extract", key, "raw", "-o", "-", "--"])
            .arg(&plist)
            .output()?;
        if !value.status.success() || value.stdout.trim_ascii_end() != expected.as_bytes() {
            return Err(io::Error::other(format!(
                "incorrect {key} in update bundle"
            )));
        }
    }
    Ok(())
}

#[cfg(target_os = "macos")]
fn install(data: tempfile::NamedTempFile, version: &str) -> io::Result<()> {
    let exe = std::env::current_exe()?;
    let app = exe
        .ancestors()
        .nth(3)
        .filter(|p| p.extension().is_some_and(|ext| ext == "app"))
        .ok_or_else(|| io::Error::other("install the app in Applications before updating"))?;
    let bundle = Bundle {
        id: crate::product::bundle_id(),
        name: crate::product::name(),
        executable: crate::product::executable(),
        version,
    };
    replace_bundle(data, app, bundle)
}

#[cfg(target_os = "macos")]
fn replace_bundle(data: impl io::Read, app: &Path, bundle: Bundle<'_>) -> io::Result<()> {
    use std::{ffi::CString, os::unix::ffi::OsStrExt, process::Command};
    let temp = tempfile::tempdir_in(
        app.parent()
            .ok_or_else(|| io::Error::other("missing application directory"))?,
    )?;
    tar::Archive::new(flate2::read::GzDecoder::new(data)).unpack(temp.path())?;
    let next = temp.path().join(format!("{}.app", bundle.name));
    if !next
        .join("Contents/MacOS")
        .join(bundle.executable)
        .is_file()
        || !Command::new("/usr/bin/codesign")
            .args(["--verify", "--deep", "--strict"])
            .arg(&next)
            .status()?
            .success()
    {
        return Err(io::Error::other("invalid signed application bundle"));
    }
    verify_bundle(&next, bundle)?;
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
fn install(data: tempfile::NamedTempFile, _version: &str) -> io::Result<()> {
    use std::process::Command;
    let path = data.into_temp_path();
    Command::new(&path).args(["/P", "/UPDATE", "/R"]).spawn()?;
    path.keep().map_err(|e| e.error)?;
    Ok(())
}

#[cfg(target_os = "linux")]
fn install(mut data: tempfile::NamedTempFile, _version: &str) -> io::Result<()> {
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

    // Ephemeral test keypairs signed the literal bytes "update test". Their
    // private halves are discarded; neither key is a product release key.
    const CLIPBOARD: Standalone = Standalone {
        id: "com.arcrelay.clipboard",
        name: "ArcRelay Clipboard",
        repo: "ArcRelayProject/arcrelay-clipboard",
        public_key: "untrusted comment: minisign public key: 22C9717DDC9F0819
RWQZCJ/cfXHJIqHo20fj3YUPxfOOMt8A3eVVYUj91fLcW7zjG6JGW5tQ",
    };
    const INPUT: Standalone = Standalone {
        id: "com.arcrelay.input",
        name: "ArcRelay Input",
        repo: "ArcRelayProject/arcrelay-input-desktop",
        public_key: "untrusted comment: minisign public key: EE386ED017380821
RWQhCDgX0G447mjYS1lhNPtxv6hBN/pRnZUxxmlrgMwNfESz7Wjg2RpK",
    };
    const CLIPBOARD_SIG: &str = "untrusted comment: test fixture
RUQZCJ/cfXHJIqLcGTybyDzJLCkI6YIdPMH2wd0bXLTxnzzpKd7O/ozKU/FgEOEBanlw5ELLfDH1spN/1LlmxYwY6/iL6qf4Gww=
trusted comment: product:com.arcrelay.clipboard version:1.1.0 platform:darwin-aarch64
Q1kkrwP2q2VZuh/ZB0efunUEQ8pV3DmKZLCnubj8H8spGkM8Yt/UFE89KTAo4UGhsU4sxN8Srwfig6mlhLAJBA==";
    const INPUT_SIG: &str = "untrusted comment: test fixture
RUQhCDgX0G447toEnNvwlHT1KTeXH7MfhZGCuganT1MjZKyg7SRljNTQw4Idnule8OIt2mwEwEbsFMJkCffEh9Z95Pf8vNZhWAo=
trusted comment: product:com.arcrelay.input version:1.1.0 platform:windows-x86_64
MxzPpFxdkB+tXechH81CzC2AGh2d51xjYFOk/dSLH56HnlZSuHjn5K6zX/I5cqwKmXap/gVdU/esnBS86DS2BA==";

    fn manifest(product: Standalone, platform: &str, url: &str, signature: &str) -> Manifest {
        serde_json::from_value(serde_json::json!({
            "product_id":product.id,
            "version":"1.1.0",
            "platforms":{(platform):{"url":url,"signature":STANDARD.encode(signature)}}
        }))
        .unwrap()
    }

    #[test]
    fn platform_selection_and_trust_checks_do_not_need_tokio() {
        for (product, platform, url, sig) in [
            (CLIPBOARD, "darwin-aarch64", "https://github.com/ArcRelayProject/arcrelay-clipboard/releases/download/v1.1.0/ArcRelayClipboard_1.1.0_aarch64.app.tar.gz", CLIPBOARD_SIG),
            (INPUT, "windows-x86_64", "https://github.com/ArcRelayProject/arcrelay-input-desktop/releases/download/v1.1.0/ArcRelayInput_1.1.0_x64-setup.exe", INPUT_SIG),
        ] {
            let selected = |url| {
                select(manifest(product, platform, url, sig), UpdateChannel::Stable, "1.0.0", platform, Some(product))
            };
            let update = selected(url).unwrap().unwrap();
            let mut verification = update.key.verify_stream(&update.signature).unwrap();
            verification.update(b"update test");
            verification.finalize().unwrap();
            let mut corrupted = update.key.verify_stream(&update.signature).unwrap();
            corrupted.update(b"different file");
            assert!(corrupted.finalize().is_err());
            assert!(selected("http://example.org/update").is_err());
            assert!(selected("https://example.org/update").is_err());
            assert!(select(
                manifest(product, platform, url, sig),
                UpdateChannel::Stable,
                "1.0.0",
                "windows-aarch64",
                Some(product),
            )
            .unwrap()
            .is_none());
        }
        PublicKey::decode(include_str!("public.key")).unwrap();
        assert!(credentials(include_str!("public.key"), &STANDARD.encode("invalid")).is_err());
    }

    #[test]
    fn standalone_cannot_relabel_another_release_or_replay_an_old_version() {
        let new = Version::parse("1.1.0").unwrap();
        let platform = "darwin-aarch64";
        let url = CLIPBOARD.asset_url(&new, platform).unwrap();
        let data = || manifest(CLIPBOARD, platform, &url, CLIPBOARD_SIG);
        let select_clipboard = |m, p| select(m, UpdateChannel::Stable, "1.0.0", p, Some(CLIPBOARD));
        // Product identifier missing, foreign repository, or foreign signing key.
        let mut other = data();
        other.product_id = None;
        assert!(select_clipboard(other, platform).is_err());
        assert!(select(
            data(),
            UpdateChannel::Stable,
            "1.0.0",
            platform,
            Some(INPUT)
        )
        .is_err());
        assert!(select_clipboard(
            manifest(
                CLIPBOARD,
                platform,
                &INPUT.asset_url(&new, platform).unwrap(),
                CLIPBOARD_SIG
            ),
            platform
        )
        .is_err());
        assert!(
            select_clipboard(manifest(CLIPBOARD, platform, &url, INPUT_SIG), platform).is_err()
        );

        let mut future = data();
        future.version = "1.1.1".into();
        future.platforms.get_mut(platform).unwrap().url = url.replace("1.1.0", "1.1.1");
        assert!(select_clipboard(future, platform).is_err());
        let intel = "darwin-x86_64";
        let swapped = manifest(
            CLIPBOARD,
            intel,
            &CLIPBOARD.asset_url(&new, intel).unwrap(),
            CLIPBOARD_SIG,
        );
        assert!(select_clipboard(swapped, intel).is_err());

        for version in ["1.1.0", "1.1.10099", "2.0.0"] {
            assert!(select(
                data(),
                UpdateChannel::Stable,
                version,
                platform,
                Some(CLIPBOARD)
            )
            .unwrap()
            .is_none());
        }
    }

    #[cfg(target_os = "macos")]
    #[test]
    fn invalid_archive_leaves_the_installed_copy_untouched() {
        let directory = tempfile::tempdir().unwrap();
        let previous = directory.path().join("Previous.app");
        std::fs::create_dir(&previous).unwrap();
        std::fs::write(previous.join("marker"), b"previous").unwrap();
        let expected = Bundle {
            id: CLIPBOARD.id,
            executable: "arcrelay-clipboard",
            name: CLIPBOARD.name,
            version: "1.1.0",
        };
        assert!(replace_bundle(&b"invalid package"[..], &previous, expected).is_err());
        assert_eq!(std::fs::read(previous.join("marker")).unwrap(), b"previous");
    }

    #[cfg(target_os = "macos")]
    #[test]
    fn installed_bundle_must_match_executable_identity_and_version() {
        let dir = tempfile::tempdir().unwrap();
        std::fs::create_dir(dir.path().join("Contents")).unwrap();
        let write_info = |identifier: &str, executable: &str| {
            std::fs::write(
                dir.path().join("Contents/Info.plist"),
                format!(
                    r#"<?xml version="1.0" encoding="UTF-8"?>
                <plist version="1.0"><dict>
                <key>CFBundleIdentifier</key><string>{identifier}</string>
                <key>CFBundleExecutable</key><string>{executable}</string>
                <key>CFBundleShortVersionString</key><string>1.1.0</string>
                </dict></plist>"#
                ),
            )
            .unwrap();
        };
        let id = crate::product::bundle_id();
        let exe = crate::product::executable();
        let bundle = Bundle {
            id,
            executable: exe,
            name: crate::product::name(),
            version: "1.1.0",
        };
        write_info(id, exe);
        verify_bundle(dir.path(), bundle).unwrap();
        assert!(verify_bundle(
            dir.path(),
            Bundle {
                version: "1.2.0",
                ..bundle
            }
        )
        .is_err());
        write_info("com.example.other", exe);
        assert!(verify_bundle(dir.path(), bundle).is_err());
        write_info(id, "wrong-binary");
        assert!(verify_bundle(dir.path(), bundle).is_err());
    }
}
