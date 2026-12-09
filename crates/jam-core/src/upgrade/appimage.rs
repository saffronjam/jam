//! A portable desktop update replaces the image the user launched. The daemon
//! runs from its own persistent directory and keeps its open terminals.
use super::*;
use std::io::{Seek, SeekFrom};
use std::os::unix::fs::{MetadataExt, PermissionsExt};

pub const NAME: &str = "Jam-x86_64.AppImage";
const MAGIC: &[u8; 8] = b"JAMIMG01";

pub fn current() -> Option<PathBuf> {
    let dir = PathBuf::from(std::env::var_os("APPDIR")?);
    let exe = std::env::current_exe().ok()?;
    if exe.parent()? != dir.join("usr/bin") || !matches!(exe.file_name()?.to_str()?, "Jam" | "jam")
    {
        return None;
    }
    PathBuf::from(std::env::var_os("APPIMAGE")?)
        .canonicalize()
        .ok()
}

pub(super) fn asset(metadata: &serde_json::Value) -> Option<&serde_json::Value> {
    metadata["assets"]
        .as_array()?
        .iter()
        .find(|a| a["name"] == NAME)
}

pub(super) fn available(metadata: &serde_json::Value, version: &str) -> Result<Release> {
    let entry = asset(metadata).context("This release has no x86-64 Linux AppImage")?;
    let size = entry["size"]
        .as_u64()
        .filter(|n| (73..=2 * 1024 * 1024 * 1024).contains(n))
        .context("Invalid AppImage download size")?;
    let digest = entry["digest"]
        .as_str()
        .and_then(|s| s.strip_prefix("sha256:"))
        .filter(|s| s.len() == 64 && s.bytes().all(|b| b.is_ascii_hexdigit()))
        .context("Missing AppImage download checksum")?;
    Ok(Release {
        schema: 1,
        version: version.into(),
        min_macos: String::new(),
        protocol: String::new(),
        assets: vec![Asset {
            name: NAME.into(),
            platform: "appimage".into(),
            arch: "x86_64".into(),
            sha256: digest.into(),
            size,
        }],
    })
}

fn verify_image(file: &mut fs::File, version: &str, key: &str) -> Result<()> {
    file.seek(SeekFrom::Start(0))?;
    let length = file
        .metadata()?
        .len()
        .checked_sub(72)
        .context("Incomplete AppImage")?;
    let mut digest = Sha256::new();
    std::io::copy(&mut file.take(length), &mut digest)?;
    let mut trailer = [0; 72];
    file.read_exact(&mut trailer)?;
    anyhow::ensure!(&trailer[64..] == MAGIC, "Missing Jam AppImage signature");
    let message = format!(
        "Jam AppImage x86_64\n{version}\n{}\n",
        hex(&digest.finalize())
    );
    let public = unhex(key.trim())?
        .try_into()
        .map_err(|_| anyhow::anyhow!("Invalid release key"))?;
    VerifyingKey::from_bytes(&public)?
        .verify_strict(message.as_bytes(), &Signature::from_slice(&trailer[..64])?)
        .context("AppImage release signature verification failed")
}

pub struct Update {
    candidate: tempfile::TempDir,
    target: PathBuf,
    version: String,
}

impl Update {
    pub fn download(release: &Release) -> Result<Self> {
        let target = current().context("Start Jam from the AppImage to update it")?;
        let version = semver::Version::parse(&release.version)?;
        anyhow::ensure!(
            version > semver::Version::parse(crate::RELEASE_VERSION)?
                && version.pre.is_empty()
                && version.build.is_empty(),
            "Expected a newer stable release"
        );
        let asset = release
            .assets
            .iter()
            .find(|a| a.name == NAME && a.platform == "appimage")
            .context("Missing AppImage asset")?;
        let candidate = tempfile::Builder::new()
            .prefix(".jam-update-")
            .tempdir_in(target.parent().context("Missing AppImage directory")?)
            .context("Move Jam to a writable folder to update it")?;
        let path = candidate.path().join(NAME);
        download_asset(&format!("{ORIGIN}/v{version}"), asset, &path)?;
        verify_image(&mut fs::File::open(&path)?, &release.version, KEY)?;
        fs::set_permissions(&path, fs::Permissions::from_mode(0o755))?;
        fs::File::open(&path)?.sync_all()?;
        Ok(Self {
            candidate,
            target,
            version: release.version.clone(),
        })
    }

    pub fn apply(self, relaunch: bool) -> Result<()> {
        let mut installed = fs::File::open(&self.target)?;
        installed
            .try_lock_exclusive()
            .context("Another AppImage update is in progress")?;
        let id = installed.metadata()?;
        let original_id = std::env::var("JAM_APPIMAGE_ID")?;
        let at_path = fs::metadata(&self.target)?;
        anyhow::ensure!(
            original_id == format!("{}:{}", id.dev(), id.ino())
                && (at_path.dev(), at_path.ino()) == (id.dev(), id.ino()),
            "The AppImage has changed since launch. Reopen it before updating"
        );
        verify_image(&mut installed, crate::RELEASE_VERSION, KEY)?;
        let candidate = self.candidate.path().join(NAME);
        verify_image(&mut fs::File::open(&candidate)?, &self.version, KEY)?;
        desktop::exchange(&candidate, &self.target)?;
        fs::File::open(self.target.parent().context("Missing AppImage directory")?)?.sync_all()?;
        if relaunch {
            let mut command = Command::new(&self.target);
            command.arg("--restore-session");
            clean_environment(&mut command);
            if let Err(e) = command.spawn() {
                desktop::exchange(&candidate, &self.target)?;
                return Err(e).context("Could not relaunch the updated AppImage");
            }
        }
        Ok(())
    }
}

/// Keep host shells, tools, and future AppImage launches independent of this mount.
pub(crate) fn clean_environment(command: &mut Command) {
    if current().is_none() {
        return;
    }
    if let Ok(cwd) = std::env::current_dir()
        && Some(cwd) == std::env::var_os("APPDIR").map(|dir| PathBuf::from(dir).join("usr"))
    {
        command.current_dir("/");
    }
    for key in [
        "GDK_PIXBUF_MODULE_FILE",
        "XDG_DATA_DIRS",
        "GTK_PATH",
        "GST_PLUGIN_PATH_1_0",
        "GST_PLUGIN_SYSTEM_PATH_1_0",
        "GST_PLUGIN_SCANNER_1_0",
        "LIBHEIF_PLUGIN_PATH",
        "WEBKIT_INJECTED_BUNDLE_PATH",
        "GST_REGISTRY_1_0",
    ] {
        let saved = format!("JAM_HOST_{key}");
        if let Some(value) = std::env::var_os(&saved) {
            if value.is_empty() {
                command.env_remove(key);
            } else {
                command.env(key, value);
            }
            command.env_remove(saved);
        }
    }
    for key in ["APPDIR", "APPIMAGE", "JAM_APPIMAGE_ID", "JAM_DAEMON"] {
        command.env_remove(key);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use ed25519_dalek::{Signer, SigningKey};

    #[test]
    fn embedded_signature_binds_the_image_bytes_platform_and_version() {
        let signer = SigningKey::from_bytes(&[11; 32]);
        let key = hex(&signer.verifying_key().to_bytes());
        let payload = b"fixture AppImage squashfs";
        let digest = hex(&Sha256::digest(payload));
        let message = format!("Jam AppImage x86_64\n1.2.3\n{digest}\n");
        let mut file = tempfile::tempfile().unwrap();
        file.write_all(payload).unwrap();
        file.write_all(&signer.sign(message.as_bytes()).to_bytes())
            .unwrap();
        file.write_all(MAGIC).unwrap();
        verify_image(&mut file, "1.2.3", &key).unwrap();
        assert!(verify_image(&mut file, "1.2.4", &key).is_err());
        file.seek(SeekFrom::Start(0)).unwrap();
        file.write_all(b"X").unwrap();
        assert!(verify_image(&mut file, "1.2.3", &key).is_err());
        file.set_len(12).unwrap();
        assert!(verify_image(&mut file, "1.2.3", &key).is_err());
    }
}
