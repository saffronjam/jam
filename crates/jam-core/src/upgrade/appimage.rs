//! A portable desktop update replaces the image the user launched. The daemon
//! runs from a persistent release cache and participates in the desktop transaction.
use super::*;
use std::io::{Seek, SeekFrom};
use std::os::unix::fs::{MetadataExt, PermissionsExt};

pub const NAME: &str = "Jam-x86_64.AppImage";
const MAGIC: &[u8; 8] = b"JAMIMG01";

pub fn current() -> Option<PathBuf> {
    if !cfg!(target_os = "linux") {
        return None;
    }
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

#[cfg(target_os = "linux")]
pub(super) fn asset(metadata: &serde_json::Value) -> Option<&serde_json::Value> {
    metadata["assets"]
        .as_array()?
        .iter()
        .find(|a| a["name"] == NAME)
}

#[cfg(target_os = "linux")]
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

pub(super) fn portable(release: &Release) -> bool {
    release.assets.iter().any(|a| a.platform == "appimage")
}

pub(super) fn verify(path: &Path, version: &str, key: &str) -> Result<()> {
    verify_image(&mut fs::File::open(path)?, version, key)
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Image {
    pub previous_version: String,
    pub original_id: String,
    pub previous_daemon: PathBuf,
    pub bundled_daemon: PathBuf,
    pub next_daemon: PathBuf,
}

fn identity(path: &Path) -> Result<String> {
    let m = path.metadata()?;
    Ok(format!("{}:{}", m.dev(), m.ino()))
}

/// Compare the persistent binaries and remote archives with this image's
/// read-only payload before a detached helper relies on them after exchange.
#[cfg(target_os = "linux")]
pub fn verified_payload() -> Result<PathBuf> {
    current().context("Start the payload verifier from its AppImage")?;
    let mount = PathBuf::from(std::env::var_os("APPDIR").context("Missing AppImage mount")?);
    let daemon =
        fs::canonicalize(std::env::var_os("JAM_DAEMON").context("Missing cached daemon")?)?;
    let id = fs::read_to_string(mount.join("server-id"))?;
    anyhow::ensure!(
        cache_generation(&daemon) == Some(id.trim()),
        "Unexpected cache generation"
    );
    let payload = daemon.parent().unwrap().parent().unwrap();
    let mut files = vec![
        "bin/jam".into(),
        "bin/jamd".into(),
        "bin/SKILL.md".into(),
        "share/jam/release.json".into(),
    ];
    for arch in ["x86_64", "aarch64", "macos-aarch64"] {
        for suffix in ["json", "tar.gz"] {
            files.push(format!("share/jam/servers/{arch}.{suffix}"));
        }
    }
    for relative in files {
        let path = payload.join(&relative);
        anyhow::ensure!(
            fs::canonicalize(&path)? == path
                && file_digest(&mount.join("usr").join(&relative))? == file_digest(&path)?,
            "Cached AppImage payload changed: {relative}"
        );
        fs::File::open(&path)?.sync_all()?;
    }
    regular_file(&payload.join("server.sig"))?.sync_all()?;
    for dir in ["share/jam/servers", "share/jam", "share", "bin", ""] {
        fs::File::open(payload.join(dir))?.sync_all()?;
    }
    fs::File::open(payload.parent().unwrap())?.sync_all()?;
    Ok(payload.to_owned())
}

pub(super) fn prepare_payload(path: &Path, version: &str) -> Result<PathBuf> {
    verify(path, version, KEY)?;
    let mut command = Command::new(path);
    clean_environment(&mut command);
    let output = command.arg("--jam-upgrade-payload").output()?;
    anyhow::ensure!(
        output.status.success(),
        "Could not verify the AppImage server payload: {}",
        String::from_utf8_lossy(&output.stderr).trim()
    );
    let payload = PathBuf::from(String::from_utf8(output.stdout)?.trim_end());
    let daemon = fs::canonicalize(payload.join("bin/jamd"))?;
    anyhow::ensure!(
        cache_generation(&daemon).is_some(),
        "Unexpected AppImage server directory"
    );
    Ok(daemon)
}

pub(super) fn stage(release: &Release, report: &dyn Fn(u8)) -> Result<Staged> {
    current().context("Start Jam from the AppImage to update it")?;
    let asset = release.assets.first().context("Missing AppImage")?;
    anyhow::ensure!(
        release.assets.len() == 1 && asset.name == NAME && asset.platform == "appimage",
        "Unexpected AppImage asset"
    );
    let directory = stage_directory(&root()?)?;
    let archive = directory.path().join(NAME);
    download_assets(
        &format!("{ORIGIN}/v{}", semver::Version::parse(&release.version)?),
        &[(asset, archive.clone())],
        report,
    )?;
    fs::set_permissions(&archive, fs::Permissions::from_mode(0o755))?;
    fs::File::open(&archive)?.sync_all()?;
    let daemon = prepare_payload(&archive, &release.version)?;
    write_json(&directory.path().join("payload.json"), &daemon)?;
    Ok(Staged {
        // Portable journals need the signed image itself for verification.
        _lease: None,
        directory: directory.keep(),
        release: release.clone(),
        archive,
    })
}

pub(super) fn installation(staged: &Staged, target: &Path) -> Result<Image> {
    let original_id = std::env::var("JAM_APPIMAGE_ID")?;
    anyhow::ensure!(
        identity(target)? == original_id,
        "The AppImage changed since launch. Reopen it before updating"
    );
    let previous_daemon = prepare_payload(target, crate::RELEASE_VERSION)?;
    let next_daemon = serde_json::from_slice(&fs::read(staged.directory.join("payload.json"))?)?;
    Ok(Image {
        previous_version: crate::RELEASE_VERSION.into(),
        original_id,
        bundled_daemon: previous_daemon.clone(),
        previous_daemon,
        next_daemon,
    })
}

pub(super) fn original_path(image: &Image, path: &Path) -> Result<bool> {
    Ok(path.symlink_metadata()?.is_file() && identity(path)? == image.original_id)
}

impl Image {
    pub(super) fn version(&self, path: &Path, new_version: &str) -> Result<semver::Version> {
        if identity(path)? == self.original_id {
            verify(path, &self.previous_version, KEY)?;
            return Ok(semver::Version::parse(&self.previous_version)?);
        }
        verify(path, new_version, KEY)
            .context("The installed AppImage changed. Reopen Jam before updating")?;
        Ok(semver::Version::parse(new_version)?)
    }
}

fn cache_generation(daemon: &Path) -> Option<&str> {
    let cache = desktop_data()?.join("jam/appimage-servers");
    let relative = daemon.strip_prefix(cache).ok()?;
    let (generation, tail) = relative.to_str()?.split_once('/')?;
    (tail == "bin/jamd"
        && generation.len() == 64
        && generation.bytes().all(|v| v.is_ascii_hexdigit()))
    .then_some(generation)
}

fn desktop_data() -> Option<PathBuf> {
    std::env::var_os("XDG_DATA_HOME")
        .map(PathBuf::from)
        .filter(|p| p.is_absolute())
        .or_else(|| std::env::var_os("HOME").map(|p| PathBuf::from(p).join(".local/share")))
        .and_then(|p| p.canonicalize().ok())
}

pub(crate) fn previous_daemon(exe: &Path, bundled: &Path) -> Result<bool> {
    if cache_generation(bundled).is_none() {
        return Ok(false);
    }
    let Some(id) = cache_generation(exe) else {
        return Ok(false);
    };
    verified_generation(exe, id, KEY)
}

#[derive(PartialEq, Eq)]
struct CacheStamp {
    generation: String,
    daemon: (u64, u64, i64, i64, u64),
    cli: (u64, u64, i64, i64, u64),
    signature: Vec<u8>,
    key: String,
}

fn regular_file(path: &Path) -> Result<fs::File> {
    use std::os::unix::fs::OpenOptionsExt;
    let file = fs::OpenOptions::new()
        .read(true)
        .custom_flags(libc::O_NOFOLLOW | libc::O_NONBLOCK)
        .open(path)?;
    anyhow::ensure!(file.metadata()?.is_file(), "Invalid cached executable");
    Ok(file)
}

fn verified_generation(exe: &Path, id: &str, key: &str) -> Result<bool> {
    let (Ok(mut daemon), Ok(mut cli)) =
        (regular_file(exe), regular_file(&exe.with_file_name("jam")))
    else {
        return Ok(false);
    };
    let mut signature = Vec::new();
    if let Ok(file) = regular_file(&exe.parent().unwrap().parent().unwrap().join("server.sig")) {
        file.take(65).read_to_end(&mut signature)?;
    }
    let stamp = |file: &fs::File| -> Result<_> {
        let m = file.metadata()?;
        Ok((m.dev(), m.ino(), m.ctime(), m.ctime_nsec(), m.len()))
    };
    let observed = CacheStamp {
        generation: id.into(),
        daemon: stamp(&daemon)?,
        cli: stamp(&cli)?,
        signature,
        key: key.into(),
    };
    // A machine-status poll can run every second. Cache one verification,
    // invalidated by changes to either executable or the detached signature.
    static LAST: std::sync::Mutex<Option<(CacheStamp, bool)>> = std::sync::Mutex::new(None);
    let mut last = LAST
        .lock()
        .map_err(|_| anyhow::anyhow!("Cache verification lock failed"))?;
    if let Some((previous, valid)) = last.as_ref()
        && previous == &observed
    {
        return Ok(*valid);
    }
    let hash = |file: &mut fs::File| -> Result<String> {
        let mut sha = Sha256::new();
        std::io::copy(file, &mut sha)?;
        Ok(hex(&sha.finalize()))
    };
    let daemon_hash = hash(&mut daemon)?;
    let cli_hash = hash(&mut cli)?;
    if stamp(&daemon)? != observed.daemon || stamp(&cli)? != observed.cli {
        return Ok(false);
    }
    // v17 and v18 predate detached server signatures. These exact triples
    // come from the verified release images and support their first migration.
    let valid = match id {
        "be769ff719082f6dcf0baf0c51f708dd9e91ef47d48c2b47a34fa8e190407182" => {
            daemon_hash == "bc66109c69315b1ed79e72483ff35fe556b070bc2460ddbbabc72e681ba9611b"
                && cli_hash == "81d8d96ebb58606ff6f9363f47b36cb0dd361f79123d20f59f9bba3398d40aa6"
        }
        "7bc312202380be950569c2a3f926bd8f74a5a70a12402845c0b4da7f54890782" => {
            daemon_hash == "065b8b3e2b23bd3d47701fd2539537f6792d22c266dc95ae8c75b861d6191f42"
                && cli_hash == "9b0169ecca69093fbe33ea83f0d32ec36de883901b40e2215060d8e070ddbe71"
        }
        _ => {
            let public: [u8; 32] = unhex(key.trim())?
                .try_into()
                .map_err(|_| anyhow::anyhow!("Invalid release key"))?;
            let message = format!("Jam AppImage server x86_64\n{id}\n{daemon_hash}\n{cli_hash}\n");
            let valid_key = VerifyingKey::from_bytes(&public)?;
            Signature::from_slice(&observed.signature)
                .is_ok_and(|s| valid_key.verify_strict(message.as_bytes(), &s).is_ok())
        }
    };
    *last = Some((observed, valid));
    Ok(valid)
}

#[cfg(target_os = "linux")]
pub(super) fn gui_path(pid: i32, target: &Path) -> Option<PathBuf> {
    use std::os::unix::ffi::OsStrExt;
    let exe = desktop::process_path(pid)?;
    if exe.file_name()? != "Jam" {
        return None;
    }
    let env = fs::read(format!("/proc/{pid}/environ")).ok()?;
    let var = |prefix: &[u8]| {
        env.split(|b| *b == 0)
            .find_map(|s| s.strip_prefix(prefix))
            .map(std::ffi::OsStr::from_bytes)
    };
    let appdir = Path::new(var(b"APPDIR=")?);
    let image = Path::new(var(b"APPIMAGE=")?);
    (exe == appdir.join("usr/bin/Jam") && image.canonicalize().ok()?.as_path() == target)
        .then_some(exe)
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
    fn cache_ownership_requires_both_signed_executables() {
        let signer = SigningKey::from_bytes(&[13; 32]);
        let key = hex(&signer.verifying_key().to_bytes());
        let root = tempfile::tempdir().unwrap();
        let bin = root.path().join("bin");
        fs::create_dir(&bin).unwrap();
        let exe = bin.join("jamd");
        let cli = bin.join("jam");
        fs::write(&exe, "daemon").unwrap();
        fs::write(&cli, "client").unwrap();
        let receipt = root.path().join("server.sig");
        let message = format!(
            "Jam AppImage server x86_64\ngen\n{}\n{}\n",
            file_digest(&exe).unwrap(),
            file_digest(&cli).unwrap()
        );
        fs::write(&receipt, signer.sign(message.as_bytes()).to_bytes()).unwrap();
        assert!(verified_generation(&exe, "gen", &key).unwrap());
        assert!(!verified_generation(&exe, "other", &key).unwrap());
        fs::write(&cli, "edited").unwrap();
        assert!(!verified_generation(&exe, "gen", &key).unwrap());
        fs::remove_file(&cli).unwrap();
        assert!(!verified_generation(&exe, "gen", &key).unwrap());
        fs::write(&cli, "client").unwrap();
        fs::write(receipt, [0; 64]).unwrap();
        assert!(!verified_generation(&exe, "gen", &key).unwrap());
    }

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
