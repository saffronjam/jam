//! Authenticated release discovery and staged, recoverable managed installation.
use anyhow::{Context, Result, bail};
use ed25519_dalek::{Signature, VerifyingKey};
use fs2::FileExt;
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::{
    fs,
    io::{Read, Write},
    path::{Path, PathBuf},
    process::{Command, Stdio},
    sync::atomic::{AtomicU8, Ordering},
    time::Duration,
};
pub mod appimage;
mod desktop;
#[cfg(target_os = "linux")]
use desktop::{exchange, relaunch};

const ORIGIN: &str = crate::services::RELEASE_ORIGIN;
const LATEST: &str = crate::services::RELEASE_LATEST;
const KEY: &str = crate::services::UPDATE_KEY;
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Asset {
    pub name: String,
    pub platform: String,
    pub arch: String,
    pub sha256: String,
    pub size: u64,
}
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Release {
    pub schema: u32,
    pub version: String,
    pub protocol: String,
    pub min_macos: String,
    pub assets: Vec<Asset>,
}
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Check {
    pub current: String,
    pub available: bool,
    pub release: Option<Release>,
}
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Staged {
    // A prepared download may be awaiting confirmation in another process.
    // The durable journal takes over ownership at launch.
    #[serde(skip)]
    _lease: Option<std::sync::Arc<fs::File>>,
    pub directory: PathBuf,
    pub release: Release,
    pub archive: PathBuf,
}
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Target {
    pub endpoint: String,
    pub name: String,
    pub panes: Vec<String>,
    #[serde(default)]
    pub sessions: std::collections::BTreeMap<String, String>,
    pub incarnation: String,
    pub build: String,
    pub version: Option<String>,
}
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Plan {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub image: Option<appimage::Image>,
    pub installation: PathBuf,
    pub local_running: bool,
    #[serde(default)]
    pub independent_server: bool,
    pub targets: Vec<Target>,
    pub offline: Vec<String>,
    pub app_pids: Vec<i32>,
}
#[derive(Clone, Debug, Serialize, Deserialize)]
struct Journal {
    schema: u32,
    token: String,
    staged: Staged,
    plan: Plan,
    phase: String,
    error: Option<String>,
    environment: std::collections::BTreeMap<String, String>,
}
const PROFILE_ENV: &[&str] = &[
    "HOME",
    "JAM_SOCKET",
    "JAM_STATE_DIR",
    "XDG_CONFIG_HOME",
    "XDG_RUNTIME_DIR",
    "XDG_DATA_HOME",
    "XDG_STATE_HOME",
    "JAM_DEFAULTS_SUITE",
    "WAYLAND_DISPLAY",
    "DISPLAY",
    "DBUS_SESSION_BUS_ADDRESS",
    "APPIMAGE_EXTRACT_AND_RUN",
];
#[cfg(target_os = "macos")]
fn relaunch(journal: &Journal) -> Result<()> {
    if !app_pids(&journal.plan.installation)?.is_empty() {
        return Ok(());
    }
    let mut command = Command::new("/usr/bin/open");
    // A different installation may share our bundle identifier. Never reuse it.
    command.arg("-n");
    for (key, value) in &journal.environment {
        if PROFILE_ENV.contains(&key.as_str()) {
            command.arg("--env").arg(format!("{key}={value}"));
        }
    }
    run(command
        .arg(&journal.plan.installation)
        .args(["--args", "--restore-session"]))
}
const CHECKPOINT_FILES: &[&str] = &[
    "layout.json",
    "layout.pre-migration.json",
    "coordination.sqlite",
    "coordination.sqlite-wal",
    "coordination.sqlite-shm",
    "app-settings.json",
    ".upgrade-boot.json",
];
fn checkpoint(path: &Path) -> Result<()> {
    checkpoint_at(path, &crate::state_dir())
}
pub(crate) fn checkpoint_at(path: &Path, state: &Path) -> Result<()> {
    let backup = path
        .parent()
        .context("Missing transaction directory")?
        .join("checkpoint");
    if backup.exists() {
        fs::remove_dir_all(&backup)?;
    }
    crate::server::private_dir(&backup)?;
    let mut files = std::collections::BTreeMap::new();
    for name in CHECKPOINT_FILES {
        let source = state.join(name);
        if source.exists() {
            fs::copy(source, backup.join(name))?;
            fs::File::open(backup.join(name))?.sync_all()?;
            files.insert((*name).to_owned(), file_digest(&backup.join(name))?);
        }
    }
    write_json(&backup.join("files.json"), &files)?;
    write_json(&backup.join("complete.json"), &true)
}
pub(crate) fn restore_checkpoint_at(path: &Path, state: &Path) -> Result<()> {
    let backup = path
        .parent()
        .context("Missing transaction directory")?
        .join("checkpoint");
    if !backup.join("complete.json").is_file() {
        return Ok(());
    }
    let files = validated_checkpoint_files(&backup)?;
    for name in CHECKPOINT_FILES {
        let target = state.join(name);
        if files.contains_key(*name) {
            fs::copy(backup.join(name), &target)?;
            fs::File::open(target)?.sync_all()?;
        } else if target.exists() {
            fs::remove_file(target)?;
        }
    }
    fs::File::open(state)?.sync_all()?;
    Ok(())
}
fn validated_checkpoint_files(backup: &Path) -> Result<std::collections::BTreeMap<String, String>> {
    let files: std::collections::BTreeMap<String, String> = serde_json::from_slice(
        &fs::read(backup.join("files.json"))
            .context("Checkpoint file index is missing. Application and state were retained")?,
    )?;
    for (name, digest) in &files {
        if !CHECKPOINT_FILES.contains(&name.as_str()) {
            bail!("Unexpected checkpoint entry");
        }
        if !backup.join(name).symlink_metadata()?.is_file()
            || file_digest(&backup.join(name))? != *digest
        {
            bail!("Checkpoint file is invalid. Application and state were retained");
        }
    }
    for name in CHECKPOINT_FILES {
        match backup.join(name).symlink_metadata() {
            Ok(metadata) if !metadata.is_file() || !files.contains_key(*name) => {
                bail!("Checkpoint file is invalid. Application and state were retained")
            }
            Ok(_) => {}
            Err(error)
                if error.kind() == std::io::ErrorKind::NotFound && !files.contains_key(*name) => {}
            Err(error) => {
                return Err(error)
                    .context("Checkpoint file is missing. Application and state were retained");
            }
        }
    }
    Ok(files)
}
fn file_digest(path: &Path) -> Result<String> {
    let mut file = fs::File::open(path)?;
    let mut hasher = Sha256::new();
    let mut buffer = [0; 65536];
    loop {
        let count = file.read(&mut buffer)?;
        if count == 0 {
            break;
        }
        hasher.update(&buffer[..count]);
    }
    Ok(hex(&hasher.finalize()))
}
fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|b| format!("{b:02x}")).collect()
}
fn unhex(s: &str) -> Result<Vec<u8>> {
    if !s.len().is_multiple_of(2) || !s.bytes().all(|b| b.is_ascii_hexdigit()) {
        bail!("Invalid hexadecimal data");
    }
    (0..s.len())
        .step_by(2)
        .map(|i| u8::from_str_radix(&s[i..i + 2], 16).map_err(Into::into))
        .collect()
}
fn authenticate(bytes: &[u8], signature: &str, key: &str) -> Result<Release> {
    let public: [u8; 32] = unhex(key.trim())?
        .try_into()
        .map_err(|_| anyhow::anyhow!("Invalid release public key"))?;
    let signature = Signature::from_slice(&unhex(signature.trim())?)?;
    VerifyingKey::from_bytes(&public)?
        .verify_strict(bytes, &signature)
        .context("Release signature verification failed")?;
    let release: Release = serde_json::from_slice(bytes)?;
    if release.schema != 1 {
        bail!("Upgrade Jam using a supported installer: unknown release manifest format");
    }
    let version = semver::Version::parse(&release.version)?;
    if !version.pre.is_empty() || !version.build.is_empty() {
        bail!("Not a stable Jam release");
    }
    let mut names = std::collections::HashSet::new();
    for asset in &release.assets {
        let expected = match (asset.platform.as_str(), asset.arch.as_str()) {
            ("linux-desktop", "x86_64") => {
                let legacy = format!("Jam-v{}-linux-x86_64.tar.gz", release.version);
                if asset.name == legacy {
                    legacy
                } else {
                    format!("Jam-v{}-linux-desktop-x86_64.tar.gz", release.version)
                }
            }
            ("macos", "aarch64") => format!("Jam-v{}-macos-arm64.zip", release.version),
            ("linux", "x86_64" | "aarch64") => {
                format!("jam-v{}-linux-{}.tar.gz", release.version, asset.arch)
            }
            _ => bail!("Unsupported release asset"),
        };
        if asset.name != expected
            || asset.sha256.len() != 64
            || unhex(&asset.sha256)?.len() != 32
            || asset.size == 0
            || asset.size > 2 * 1024 * 1024 * 1024
            || !names.insert(&asset.name)
        {
            bail!("Invalid release asset metadata");
        }
    }
    Ok(release)
}
fn response_body(url: &str) -> Result<ureq::Body> {
    let agent: ureq::Agent = ureq::Agent::config_builder()
        .tls_config(crate::services::tls_config())
        .timeout_global(Some(Duration::from_secs(180)))
        .build()
        .into();
    Ok(agent
        .get(url)
        .header("User-Agent", concat!("Jam/", env!("CARGO_PKG_VERSION")))
        .call()?
        .into_body())
}
fn get(url: &str, limit: u64) -> Result<Vec<u8>> {
    Ok(response_body(url)?
        .into_with_config()
        .limit(limit)
        .read_to_vec()?)
}

// The app serializes staging under DOWNLOAD. A sheet reopened while it is
// running can sample the same transfer without waiting for that lock.
static APP_DOWNLOAD_PERCENT: AtomicU8 = AtomicU8::new(0);

/// Percentage of all required archive bytes received. At 100 the download
/// is complete, but verification and the interruption plan can still fail.
pub fn download_percent() -> u8 {
    APP_DOWNLOAD_PERCENT.load(Ordering::Relaxed)
}

fn download_assets(base: &str, assets: &[(&Asset, PathBuf)], report: &dyn Fn(u8)) -> Result<()> {
    let total = assets.iter().map(|(asset, _)| asset.size).sum::<u64>();
    let mut received = 0;
    for (asset, path) in assets {
        let body = response_body(&format!("{base}/{}", asset.name))?;
        let mut reader = body.into_with_config().limit(asset.size).reader();
        let mut file = fs::File::create_new(path)?;
        copy_download(&mut reader, &mut file, &mut received, total, report)?;
        verify_file(path, asset)?;
    }
    Ok(())
}

fn copy_download(
    mut reader: impl Read,
    mut file: impl Write,
    received: &mut u64,
    total: u64,
    report: &dyn Fn(u8),
) -> std::io::Result<()> {
    let mut buffer = [0; 64 * 1024];
    loop {
        let n = match reader.read(&mut buffer) {
            Ok(0) => return Ok(()),
            Ok(n) => n,
            Err(e) if e.kind() == std::io::ErrorKind::Interrupted => continue,
            Err(e) => return Err(e),
        };
        file.write_all(&buffer[..n])?;
        let previous = *received * 100 / total;
        *received += n as u64;
        let percent = *received * 100 / total;
        if percent != previous {
            report(percent as u8);
        }
    }
}

pub fn check() -> Result<Check> {
    let current = crate::RELEASE_VERSION.to_owned();
    let bytes = match get(LATEST, 1024 * 1024) {
        Ok(bytes) => bytes,
        Err(e)
            if matches!(
                e.downcast_ref::<ureq::Error>(),
                Some(ureq::Error::StatusCode(404))
            ) =>
        {
            return Ok(Check {
                current,
                available: false,
                release: None,
            });
        }
        Err(e) => return Err(e).context("Could not check GitHub for Jam releases"),
    };
    let metadata: serde_json::Value = serde_json::from_slice(&bytes)?;
    if metadata["draft"] == true || metadata["prerelease"] == true {
        bail!("GitHub returned a non-stable release");
    }
    let version = metadata["tag_name"]
        .as_str()
        .and_then(|t| t.strip_prefix('v'))
        .context("Release has no version tag")?;
    let candidate = semver::Version::parse(version)?;
    if candidate <= semver::Version::parse(&current)? {
        return Ok(Check {
            current,
            available: false,
            release: None,
        });
    }
    if !candidate.pre.is_empty() || !candidate.build.is_empty() {
        bail!("Not a stable release");
    }
    #[cfg(target_os = "linux")]
    if appimage::current().is_some()
        || (desktop::app_process()
            && appimage::asset(&metadata).is_some()
            && managed_installation().is_err())
    {
        return Ok(Check {
            current,
            available: true,
            release: Some(appimage::available(&metadata, version)?),
        });
    }
    let base = format!("{ORIGIN}/v{candidate}");
    let name = manifest_name(platform());
    let manifest = get(&format!("{base}/{name}.json"), 1024 * 1024)?;
    let sig = String::from_utf8(get(&format!("{base}/{name}.sig"), 1024)?)?;
    let release = authenticate(&manifest, &sig, KEY)?;
    if release.version != version {
        bail!("Release tag and signed manifest do not match");
    }
    Ok(Check {
        current,
        available: true,
        release: Some(release),
    })
}
fn manifest_name(platform: &str) -> &'static str {
    if platform == "linux-desktop" {
        "manifest-linux-desktop"
    } else {
        "manifest"
    }
}
fn platform() -> &'static str {
    if cfg!(target_os = "macos") {
        "macos"
    } else if desktop::app_process() {
        "linux-desktop"
    } else {
        "linux"
    }
}
fn root() -> Result<PathBuf> {
    let path = crate::state_dir().join("upgrades");
    crate::server::private_dir(&crate::state_dir())?;
    crate::server::private_dir(&path)?;
    Ok(path)
}
fn write_json(path: &Path, value: &impl Serialize) -> Result<()> {
    use std::os::unix::fs::OpenOptionsExt;
    let tmp = path.with_extension(format!("tmp-{}", crate::id()));
    let mut file = fs::OpenOptions::new()
        .write(true)
        .create_new(true)
        .mode(0o600)
        .open(&tmp)?;
    serde_json::to_writer(&mut file, value)?;
    file.write_all(b"\n")?;
    file.sync_all()?;
    fs::rename(tmp, path)?;
    fs::File::open(path.parent().context("Missing journal parent")?)?.sync_all()?;
    Ok(())
}
fn verify_file(path: &Path, asset: &Asset) -> Result<()> {
    let mut file = fs::File::open(path)?;
    if file.metadata()?.len() != asset.size {
        bail!("Downloaded asset size differs from signed manifest");
    }
    let mut hash = Sha256::new();
    let mut buffer = [0; 65536];
    loop {
        let n = file.read(&mut buffer)?;
        if n == 0 {
            break;
        }
        hash.update(&buffer[..n]);
    }
    if hex(&hash.finalize()) != asset.sha256.to_ascii_lowercase() {
        bail!("Downloaded asset checksum differs from signed manifest");
    }
    Ok(())
}
impl Staged {
    fn verify_manifest(&self, key: &str) -> Result<()> {
        if appimage::portable(&self.release) {
            return appimage::verify(&self.archive, &self.release.version, key);
        }
        let signed = authenticate(
            &fs::read(self.directory.join("manifest.json"))?,
            &fs::read_to_string(self.directory.join("manifest.sig"))?,
            key,
        )?;
        if signed != self.release {
            bail!("Staged release metadata changed");
        }
        Ok(())
    }

    fn verify_cached_files(&self, key: &str) -> Result<()> {
        self.verify_manifest(key)?;
        if appimage::portable(&self.release) {
            return Ok(());
        }
        anyhow::ensure!(
            self.directory.join("extracted").is_dir(),
            "Staged installation is missing"
        );
        let asset = self
            .release
            .assets
            .iter()
            .find(|a| a.platform == platform() && a.arch == std::env::consts::ARCH)
            .context("No release for this platform")?;
        verify_file(&self.archive, asset)?;
        for asset in self.release.assets.iter().filter(|a| a.platform == "linux") {
            verify_file(
                &self.directory.join(format!("remote-{}.tar.gz", asset.arch)),
                asset,
            )?;
        }
        Ok(())
    }
}

/// Keep the verified download for the lifetime of the app. A reopened sheet
/// can join an in-flight download, but always builds a fresh interruption plan.
pub fn stage_for_app(release: &Release) -> Result<Staged> {
    static DOWNLOAD: std::sync::Mutex<Option<Staged>> = std::sync::Mutex::new(None);
    let mut cached = DOWNLOAD
        .lock()
        .map_err(|_| anyhow::anyhow!("Upgrade download lock failed"))?;
    let report = |percent| APP_DOWNLOAD_PERCENT.store(percent, Ordering::Relaxed);
    if cached.as_ref().is_some_and(|s| &s.release == release) {
        report(100); // Rechecking the cached files.
    }
    reuse_or_stage(&mut cached, release, KEY, |release| {
        report(0);
        stage_with_progress(release, &report)
    })
}

fn reuse_or_stage(
    cached: &mut Option<Staged>,
    release: &Release,
    key: &str,
    download: impl FnOnce(&Release) -> Result<Staged>,
) -> Result<Staged> {
    if let Some(staged) = cached.as_ref()
        && &staged.release == release
        && staged.verify_cached_files(key).is_ok()
    {
        return Ok(staged.clone());
    }
    let staged = download(release)?;
    *cached = Some(staged.clone());
    Ok(staged)
}

fn stage_directory(root: &Path) -> Result<tempfile::TempDir> {
    use std::os::unix::fs::PermissionsExt;
    Ok(tempfile::Builder::new()
        .prefix("stage-")
        .permissions(fs::Permissions::from_mode(0o700))
        .tempdir_in(root)?)
}

pub fn stage(release: &Release) -> Result<Staged> {
    stage_with_progress(release, &|_| {})
}

fn stage_with_progress(release: &Release, report: &dyn Fn(u8)) -> Result<Staged> {
    if semver::Version::parse(&release.version)? <= semver::Version::parse(crate::RELEASE_VERSION)?
    {
        bail!("Jam never installs an older or identical release");
    }
    if appimage::portable(release) {
        return appimage::stage(release, report);
    }
    if cfg!(target_os = "macos") {
        let output = Command::new("/usr/bin/sw_vers")
            .arg("-productVersion")
            .output()?;
        let parse = |s: &str| -> Result<semver::Version> {
            let mut p = s.trim().split('.').map(str::to_owned).collect::<Vec<_>>();
            while p.len() < 3 {
                p.push("0".into());
            }
            Ok(semver::Version::parse(&p.join("."))?)
        };
        if parse(std::str::from_utf8(&output.stdout)?)? < parse(&release.min_macos)? {
            bail!("This release requires macOS {} or later", release.min_macos);
        }
    }
    let scratch = stage_directory(&root()?)?;
    let directory = scratch.path().to_owned();
    let lease = fs::File::open(&directory)?;
    FileExt::lock_shared(&lease)?;
    // Authenticate again when given a release by an FFI/UI caller.
    let base = format!("{ORIGIN}/v{}", semver::Version::parse(&release.version)?);
    let name = manifest_name(platform());
    let bytes = get(&format!("{base}/{name}.json"), 1024 * 1024)?;
    let sig = String::from_utf8(get(&format!("{base}/{name}.sig"), 1024)?)?;
    let verified = authenticate(&bytes, &sig, KEY)?;
    if serde_json::to_vec(&verified)? != serde_json::to_vec(release)? {
        bail!("Release metadata changed. Check for updates again");
    }
    fs::write(directory.join("manifest.json"), bytes)?;
    fs::write(directory.join("manifest.sig"), sig)?;
    let asset = release
        .assets
        .iter()
        .find(|a| a.platform == platform() && a.arch == std::env::consts::ARCH)
        .context("No release for this platform")?;
    let archive = directory.join(&asset.name);
    let mut downloads = vec![(asset, archive.clone())];
    // Stage every platform artifact needed by connected remotes before the
    // interruption prompt. A later offline machine still needs fresh consent.
    for remote_asset in release
        .assets
        .iter()
        .filter(|asset| asset.platform == "linux")
    {
        let remote_archive = directory.join(format!("remote-{}.tar.gz", remote_asset.arch));
        downloads.push((remote_asset, remote_archive));
    }
    if platform() != "macos"
        && crate::remote::list()?
            .iter()
            .any(|r| r.os.as_ref().is_none_or(|os| os.platform == "macos"))
    {
        let mac = release
            .assets
            .iter()
            .find(|a| a.platform == "macos" && a.arch == "aarch64")
            .context("Missing Mac release archive")?;
        downloads.push((mac, directory.join(&mac.name)));
    }
    download_assets(&base, &downloads, report)?;
    let staged = Staged {
        _lease: Some(std::sync::Arc::new(lease)),
        directory,
        release: release.clone(),
        archive,
    };
    unpack(&staged)?;
    let _ = scratch.keep();
    Ok(staged)
}
fn managed(exe: &Path) -> Result<PathBuf> {
    let exe = fs::canonicalize(exe)?;
    if exe
        .ancestors()
        .any(|p| p.join("Cargo.toml").exists() || p.join(".git").exists())
    {
        bail!("Development checkouts are never self-updated. Install the release app first");
    }
    #[cfg(target_os = "linux")]
    if desktop::app_process() {
        let root = desktop::managed_root()?;
        anyhow::ensure!(
            root.is_dir()
                && root.canonicalize()?.join("bin")
                    == exe.parent().context("Missing installation")?,
            "Install the managed Linux desktop release to enable upgrades"
        );
        let marker: serde_json::Value = serde_json::from_slice(
            &fs::read(root.join(desktop::MARKER))
                .context("Missing managed desktop release metadata")?,
        )?;
        anyhow::ensure!(
            marker["platform"] == "linux-desktop"
                && marker["version"] == crate::RELEASE_VERSION
                && marker["arch"] == std::env::consts::ARCH,
            "Installed Jam release metadata does not match this executable"
        );
        return Ok(root.canonicalize()?);
    }
    if cfg!(target_os = "macos") {
        let app = exe
            .ancestors()
            .find(|p| p.extension().is_some_and(|x| x == "app"))
            .context("Install the release Jam.app before upgrading")?;
        let marker: serde_json::Value = serde_json::from_slice(
            &fs::read(app.join("Contents/Resources/release.json"))
                .context("This is not a managed Jam release app")?,
        )?;
        if marker["version"] != crate::RELEASE_VERSION {
            bail!("Installed Jam version metadata does not match this CLI");
        }
        Ok(app.into())
    } else {
        let home = std::env::var_os("HOME").context("HOME is missing")?;
        let base = std::env::var_os("XDG_DATA_HOME")
            .map(PathBuf::from)
            .unwrap_or_else(|| PathBuf::from(home).join(".local/share"))
            .join("jam/servers");
        let current = fs::canonicalize(base.join("current"))?;
        if exe.parent() != Some(current.as_path()) {
            bail!("Only managed Jam server installations can self-upgrade");
        }
        Ok(current)
    }
}
pub fn managed_installation() -> Result<PathBuf> {
    managed(&std::env::current_exe()?)
}
pub fn install_cli() -> Result<PathBuf> {
    let exe = fs::canonicalize(std::env::current_exe()?)?;
    managed(&exe)?;
    let directory =
        PathBuf::from(std::env::var_os("HOME").context("HOME is missing")?).join(".local/bin");
    fs::create_dir_all(&directory)?;
    let target = directory.join("jam");
    if target.symlink_metadata().is_ok() {
        if fs::canonicalize(&target).ok().as_ref() == Some(&exe) {
            return Ok(target);
        }
        bail!(
            "{} already exists. Refusing to overwrite another command",
            target.display()
        );
    }
    let link = if desktop::app_process() {
        managed(&exe)?.join(desktop::CLI)
    } else {
        exe.parent().unwrap().parent().unwrap().join("current/jam")
    };
    std::os::unix::fs::symlink(link, &target)?;
    Ok(target)
}
// The upgrade probe only uses stable read-only control messages. It never
// admits ordinary mutations through an incompatible terminal protocol.
fn probe(path: &Path, request: crate::Request) -> Result<crate::Message> {
    if !matches!(request, crate::Request::HostInfo | crate::Request::State) {
        bail!("Only read-only upgrade probes are allowed");
    }
    let mut socket = std::os::unix::net::UnixStream::connect(path)?;
    socket.set_read_timeout(Some(Duration::from_secs(10)))?;
    socket.set_write_timeout(Some(Duration::from_secs(10)))?;
    if !matches!(crate::read_frame::<crate::Message>(&mut socket)?,crate::Message::Hello(ref version) if version.starts_with("jam/"))
    {
        bail!("Unrecognized server. Left unchanged");
    }
    crate::write_frame(&mut socket, &request)?;
    let response = crate::read_frame(&mut socket)?;
    if let crate::Message::Error(ref error) = response {
        bail!("{error}");
    }
    Ok(response)
}
pub(crate) fn session_approval(path: &Path) -> Result<serde_json::Value> {
    Ok(serde_json::to_value(admission(
        &state_target("", "", path)?,
        &crate::id(),
    ))?)
}
fn admission(target: &Target, token: &str) -> crate::Request {
    crate::Request::PrepareUpgradeApproved {
        token: token.into(),
        incarnation: target.incarnation.clone(),
        build: target.build.clone(),
        panes: target.panes.clone(),
        sessions: target.sessions.clone(),
    }
}
fn wait_stopped(path: &Path) -> Result<()> {
    let deadline = std::time::Instant::now() + Duration::from_secs(10);
    while std::os::unix::net::UnixStream::connect(path).is_ok() {
        if std::time::Instant::now() > deadline {
            bail!("Daemon did not stop");
        }
        std::thread::sleep(Duration::from_millis(20));
    }
    Ok(())
}
fn state_target(endpoint: &str, name: &str, path: &Path) -> Result<Target> {
    let crate::Message::HostInfo {
        incarnation,
        build,
        release_version,
        ..
    } = probe(path, crate::Request::HostInfo)?
    else {
        bail!("Unexpected server metadata");
    };
    let crate::Message::State(state) = probe(path, crate::Request::State)? else {
        bail!("Unexpected server state");
    };
    let sessions=state.panes.iter().filter(|pane|!pane.exited).map(|pane| {
        Ok((pane.id.clone(),pane.session_generation.clone().context("This server cannot identify terminal sessions. Explicit server migration is required")?))
    }).collect::<Result<std::collections::BTreeMap<_,_>>>()?;
    Ok(Target {
        endpoint: endpoint.into(),
        name: name.into(),
        panes: state
            .panes
            .iter()
            .filter(|p| !p.exited)
            .map(|p| p.id.clone())
            .collect(),
        sessions,
        incarnation,
        build,
        version: release_version,
    })
}
// A forwarding endpoint belongs to this process. A caller must establish its
// own transport; another GUI/CLI process's listener is not an availability signal.
fn connect_remote_target(endpoint: &str, name: &str) -> Result<(PathBuf, Target)> {
    let socket = crate::remote::connect(endpoint)?;
    let target = state_target(endpoint, name, &socket)?;
    Ok((socket, target))
}
fn revalidate_target(approved: &mut Target, current: &Target) -> Result<()> {
    if current.incarnation != approved.incarnation
        || current.build != approved.build
        || current
            .sessions
            .iter()
            .any(|(pane, generation)| approved.sessions.get(pane) != Some(generation))
    {
        bail!("Sessions changed after confirmation. Confirm the upgrade again");
    }
    approved.panes.retain(|pane| current.panes.contains(pane));
    approved
        .sessions
        .retain(|pane, _| current.panes.contains(pane));
    Ok(())
}
fn revalidate_remote_target(approved: &mut Target) -> Result<Option<PathBuf>> {
    let Ok((socket, current)) = connect_remote_target(&approved.endpoint, &approved.name) else {
        return Ok(None);
    };
    revalidate_target(approved, &current)?;
    Ok(Some(socket))
}
fn revalidate_plan_targets(plan: &mut Plan) -> Result<()> {
    let mut unavailable = std::collections::HashSet::new();
    for target in &mut plan.targets {
        if !target.endpoint.is_empty() {
            if revalidate_remote_target(target)?.is_none() {
                unavailable.insert(target.endpoint.clone());
                if !plan.offline.contains(&target.name) {
                    plan.offline.push(target.name.clone());
                }
            }
        } else if std::os::unix::net::UnixStream::connect(crate::socket()).is_ok() {
            let current = state_target("", &target.name, &crate::socket())?;
            revalidate_target(target, &current)?;
        }
    }
    plan.targets
        .retain(|target| !unavailable.contains(&target.endpoint));
    Ok(())
}
#[cfg(target_os = "macos")]
fn process_path(pid: i32) -> Option<PathBuf> {
    unsafe extern "C" {
        fn proc_pidpath(pid: libc::c_int, buffer: *mut libc::c_void, size: u32) -> libc::c_int;
    }
    let mut bytes = [0u8; 4096];
    let n = unsafe { proc_pidpath(pid, bytes.as_mut_ptr().cast(), bytes.len() as u32) };
    if n <= 0 {
        return None;
    }
    let end = bytes.iter().position(|b| *b == 0).unwrap_or(n as usize);
    Some(PathBuf::from(std::str::from_utf8(&bytes[..end]).ok()?))
}
fn app_pids(_installation: &Path) -> Result<Vec<i32>> {
    #[cfg(target_os = "macos")]
    {
        let out = Command::new("/bin/ps").args(["-axo", "pid="]).output()?;
        let app = _installation.join("Contents/MacOS/Jam");
        Ok(String::from_utf8(out.stdout)?
            .split_whitespace()
            .filter_map(|p| p.parse::<i32>().ok())
            .filter(|pid| process_path(*pid).as_ref() == Some(&app))
            .collect())
    }
    #[cfg(not(target_os = "macos"))]
    {
        let app = _installation.join(desktop::APP);
        if !app.is_file() && !_installation.is_file() {
            return Ok(Vec::new());
        }
        Ok(fs::read_dir("/proc")?
            .filter_map(|entry| {
                let pid = entry.ok()?.file_name().to_str()?.parse::<i32>().ok()?;
                (desktop::process_path(pid).as_ref() == Some(&app)
                    || (_installation.is_file()
                        && appimage::gui_path(pid, _installation).is_some()))
                .then_some(pid)
            })
            .collect())
    }
}
fn tree_bytes(path: &Path) -> Result<u64> {
    let metadata = fs::symlink_metadata(path)?;
    if metadata.is_file() {
        return Ok(metadata.len());
    }
    if !metadata.is_dir() {
        bail!("Unexpected staged artifact type");
    }
    let mut bytes = 0u64;
    for entry in fs::read_dir(path)? {
        bytes = bytes
            .checked_add(tree_bytes(&entry?.path())?)
            .context("Artifact size overflow")?;
    }
    Ok(bytes)
}
fn check_space(staged: &Staged, installation: &Path) -> Result<()> {
    use std::os::unix::fs::MetadataExt;
    let state = crate::state_dir();
    let parent = installation
        .parent()
        .context("Missing installation parent")?;
    let installation_bytes = if appimage::portable(&staged.release) {
        staged.archive.metadata()?.len()
    } else {
        tree_bytes(&staged.directory.join("extracted"))?
    };
    let mut checkpoint_bytes = 0u64;
    for name in CHECKPOINT_FILES {
        match fs::metadata(state.join(name)) {
            Ok(metadata) => checkpoint_bytes = checkpoint_bytes.saturating_add(metadata.len()),
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => {}
            Err(error) => return Err(error.into()),
        }
    }
    let reserve = 32 * 1024 * 1024;
    let shared = fs::metadata(&state)?.dev() == fs::metadata(parent)?.dev();
    let required = if shared {
        installation_bytes.saturating_add(checkpoint_bytes)
    } else {
        installation_bytes
    };
    if fs2::available_space(parent)? < required.saturating_add(reserve)
        || fs2::available_space(&state)? < checkpoint_bytes.saturating_add(reserve)
    {
        bail!(
            "Not enough free disk space to stage the installation and preserve its state. No sessions were stopped"
        );
    }
    Ok(())
}
pub fn plan(staged: &Staged) -> Result<Plan> {
    let (installation, mut image) = if appimage::portable(&staged.release) {
        let path = appimage::current().context("Start Jam from the AppImage to update it")?;
        let image = appimage::installation(staged, &path)?;
        (path, Some(image))
    } else {
        (managed(&std::env::current_exe()?)?, None)
    };
    check_space(staged, &installation)?;
    let mut targets = vec![];
    let mut offline = vec![];
    let running = std::os::unix::net::UnixStream::connect(crate::socket()).is_ok();
    let standalone = crate::state_dir().join("servers/current/jamd");
    let independent_server = cfg!(target_os = "macos")
        && standalone.is_file()
        && (!running
            || crate::protocol::local_daemon_executable(&crate::socket())?
                == fs::canonicalize(standalone)?);
    let local_running = running && !independent_server;
    if local_running {
        let local = state_target("", "Local", &crate::socket())?;
        let expected = if let Some(image) = &image {
            image.previous_daemon.clone()
        } else if desktop::desktop_release(&staged.release) {
            installation.join(desktop::DAEMON)
        } else {
            installation.join("jamd")
        };
        let actual = crate::protocol::local_daemon_executable(&crate::socket())?;
        if actual != expected {
            if let Some(image) = &mut image
                && appimage::previous_daemon(&actual, &expected)?
                && local
                    .version
                    .as_deref()
                    .and_then(|v| semver::Version::parse(v).ok())
                    .is_some_and(|v| v <= semver::Version::parse(crate::RELEASE_VERSION).unwrap())
            {
                image.previous_daemon = actual;
            } else {
                return Err(crate::server_control::OwnershipConflict.into());
            }
        } else if local.build != crate::SERVER_BUILD {
            bail!(
                "Another Jam build owns the local daemon. Restart it explicitly from this installation before upgrading"
            );
        }
        targets.push(local);
    }
    for remote in crate::remote::list()? {
        match connect_remote_target(&remote.id, &remote.name) {
            Ok((_, target)) => targets.push(target),
            Err(_) => offline.push(remote.name),
        }
    }
    let app_pids = app_pids(&installation)?;
    Ok(Plan {
        image,
        installation,
        local_running,
        independent_server,
        targets,
        offline,
        app_pids,
    })
}
pub fn launch(staged: &Staged, plan: &Plan) -> Result<PathBuf> {
    let upgrades = root()?;
    let lock = installation_lock(&upgrades)?;
    lock.try_lock_exclusive()
        .context("Another Jam upgrade or recovery is running")?;
    if !crash_recovery::pending_locked(&upgrades, None)?.is_empty() {
        bail!("Recover the interrupted Jam upgrade before starting another upgrade");
    }
    let directory = upgrades.join(format!("apply-{}", crate::id()));
    crate::server::private_dir(&directory)?;
    let journal = directory.join("journal.json");
    write_json(
        &journal,
        &Journal {
            schema: 1,
            token: crate::id(),
            staged: staged.clone(),
            plan: plan.clone(),
            phase: "staged".into(),
            error: None,
            environment: std::env::vars()
                .filter(|(key, _)| PROFILE_ENV.contains(&key.as_str()))
                .collect(),
        },
    )?;
    let helper = directory.join("jam-updater");
    fs::copy(crate::cli_path()?, &helper)?;
    let log = fs::OpenOptions::new()
        .append(true)
        .create(true)
        .open(directory.join("update.log"))?;
    let service = cfg!(target_os = "linux") && !desktop::desktop_release(&staged.release);
    let mut command = if service {
        let mut c = Command::new("systemd-run");
        c.args(["--user", "--collect", "--quiet", "--unit"])
            .arg(format!("jam-upgrade-{}", crate::id()));
        for key in PROFILE_ENV {
            if let Ok(value) = std::env::var(key) {
                c.arg(format!("--setenv={key}={value}"));
            }
        }
        c.arg(&helper);
        c
    } else {
        Command::new(&helper)
    };
    appimage::clean_environment(&mut command);
    command
        .arg("__upgrade-apply")
        .arg(&journal)
        .stdin(Stdio::null())
        .stdout(log.try_clone()?)
        .stderr(log);
    use std::os::unix::process::CommandExt;
    unsafe {
        command.pre_exec(|| {
            if libc::setsid() < 0 {
                return Err(std::io::Error::last_os_error());
            }
            Ok(())
        });
    }
    // The durable staged journal is now the admission barrier. Release before
    // spawning so the helper can acquire the lock without timing assumptions;
    // another launcher must see this journal before it can create its own.
    drop(lock);
    let mut child = command.spawn()?;
    if service && !child.wait()?.success() {
        bail!("Could not launch detached updater service");
    }
    Ok(journal)
}
fn run(command: &mut Command) -> Result<()> {
    let output = command.output()?;
    if !output.status.success() {
        bail!(
            "{}: {}",
            String::from_utf8_lossy(&output.stdout),
            String::from_utf8_lossy(&output.stderr)
        );
    }
    Ok(())
}
fn sync_tree(path: &Path) -> Result<()> {
    let metadata = path.symlink_metadata()?;
    if metadata.is_symlink() {
        bail!("Unexpected symlink in staged release");
    }
    if metadata.is_dir() {
        for entry in fs::read_dir(path)? {
            sync_tree(&entry?.path())?;
        }
    }
    fs::File::open(path)?.sync_all()?;
    Ok(())
}
fn safe_names(text: &str) -> Result<()> {
    for line in text.lines() {
        let path = Path::new(line);
        if path.is_absolute()
            || path
                .components()
                .any(|c| matches!(c, std::path::Component::ParentDir))
            || line.contains('\\')
        {
            bail!("Archive contains an unsafe path");
        }
    }
    Ok(())
}
fn unpack(staged: &Staged) -> Result<PathBuf> {
    let asset = staged
        .release
        .assets
        .iter()
        .find(|a| {
            a.name
                == staged
                    .archive
                    .file_name()
                    .unwrap_or_default()
                    .to_string_lossy()
        })
        .context("Missing staged asset")?;
    verify_file(&staged.archive, asset)?;
    let destination = staged.directory.join("extracted");
    if destination.exists() {
        fs::remove_dir_all(&destination)?;
    }
    fs::create_dir(&destination)?;
    let (listing, details) = if asset.platform == "macos" {
        (
            Command::new("/usr/bin/unzip")
                .args(["-Z", "-1"])
                .arg(&staged.archive)
                .output()?,
            Command::new("/usr/bin/zipinfo")
                .arg("-l")
                .arg(&staged.archive)
                .output()?,
        )
    } else {
        (
            Command::new("tar")
                .arg("-tzf")
                .arg(&staged.archive)
                .output()?,
            Command::new("tar")
                .arg("-tvzf")
                .arg(&staged.archive)
                .output()?,
        )
    };
    if !listing.status.success() || !details.status.success() {
        bail!("Invalid release archive");
    }
    safe_names(std::str::from_utf8(&listing.stdout)?)?;
    if std::str::from_utf8(&details.stdout)?.lines().any(|l| {
        l.starts_with('l')
            || l.starts_with('h')
            || (asset.platform == "linux-desktop" && !l.starts_with(['d', '-']))
    }) {
        bail!("Release archives may not contain symbolic or hard links");
    }
    if asset.platform == "macos" {
        run(Command::new("/usr/bin/ditto")
            .args(["-x", "-k"])
            .arg(&staged.archive)
            .arg(&destination))?;
        let app = destination.join("Jam.app");
        let marker: serde_json::Value =
            serde_json::from_slice(&fs::read(app.join("Contents/Resources/release.json"))?)?;
        if marker["version"] != staged.release.version {
            bail!("Packaged app version differs from signed manifest");
        }
        run(Command::new("/usr/bin/codesign")
            .args(["--verify", "--deep", "--strict"])
            .arg(&app))?;
        let output = Command::new(app.join("Contents/Resources/bin/jam"))
            .arg("--version")
            .output()?;
        if !output.status.success()
            || String::from_utf8(output.stdout)?.trim() != format!("jam {}", staged.release.version)
        {
            bail!("Packaged CLI failed version verification");
        }
    } else {
        run(Command::new("tar")
            .arg("-xzf")
            .arg(&staged.archive)
            .arg("-C")
            .arg(&destination))?;
    }
    if asset.platform == "linux-desktop" {
        let prefix = destination.join("Jam");
        let marker: serde_json::Value =
            serde_json::from_slice(&fs::read(prefix.join("share/jam/release.json"))?)?;
        anyhow::ensure!(
            marker["version"] == staged.release.version
                && marker["platform"] == asset.platform
                && marker["arch"] == asset.arch,
            "Packaged Linux desktop metadata differs from signed manifest"
        );
        for binary in ["Jam", "jam", "jamd"] {
            anyhow::ensure!(
                prefix
                    .join("bin")
                    .join(binary)
                    .symlink_metadata()?
                    .is_file(),
                "Missing desktop executable {binary}"
            );
        }
        let version = Command::new(prefix.join("bin/jam"))
            .arg("--version")
            .output()?;
        anyhow::ensure!(
            version.status.success()
                && std::str::from_utf8(&version.stdout)?.trim()
                    == format!("jam {}", staged.release.version),
            "Packaged CLI failed version verification"
        );
    }
    Ok(destination)
}
fn journal_metadata(path: &Path) -> Result<Journal> {
    use std::os::unix::fs::MetadataExt;
    let info = path.symlink_metadata()?;
    if !info.is_file() || info.uid() != unsafe { libc::geteuid() } || info.mode() & 0o077 != 0 {
        bail!("Upgrade journal must be a private, owned regular file");
    }
    let journal: Journal = serde_json::from_slice(&fs::read(path)?)?;
    if journal.schema != 1 {
        bail!("Unsupported upgrade journal");
    }
    Ok(journal)
}
fn read_journal(path: &Path) -> Result<Journal> {
    read_journal_with_key(path, KEY)
}
fn read_journal_with_key(path: &Path, key: &str) -> Result<Journal> {
    let journal = journal_metadata(path)?;
    journal.staged.verify_manifest(key)?;
    Ok(journal)
}
fn save_journal(path: &Path, journal: &mut Journal, phase: &str) -> Result<()> {
    journal.phase = phase.into();
    write_json(path, journal)
}
#[cfg(target_os = "macos")]
fn exchange(a: &Path, b: &Path) -> Result<()> {
    use std::os::unix::ffi::OsStrExt;
    let parent = a.parent().context("Missing app directory")?.to_path_buf();
    let a = std::ffi::CString::new(a.as_os_str().as_bytes())?;
    let b = std::ffi::CString::new(b.as_os_str().as_bytes())?;
    if unsafe { libc::renameatx_np(libc::AT_FDCWD, a.as_ptr(), libc::AT_FDCWD, b.as_ptr(), 2) } < 0
    {
        return Err(std::io::Error::last_os_error().into());
    }
    fs::File::open(parent)?.sync_all()?;
    Ok(())
}
fn installation_lock(directory: &Path) -> Result<fs::File> {
    use std::os::unix::fs::OpenOptionsExt;
    Ok(fs::OpenOptions::new()
        .create(true)
        .truncate(false)
        .read(true)
        .write(true)
        .mode(0o600)
        .custom_flags(libc::O_NOFOLLOW)
        .open(directory.join("install.lock"))?)
}
pub fn apply(path: &Path) -> Result<()> {
    std::thread::sleep(Duration::from_millis(300));
    let _ = std::env::set_current_dir("/");
    let upgrades = root()?;
    let lock = installation_lock(&upgrades)?;
    lock.try_lock_exclusive()
        .context("Another Jam upgrade is in progress")?;
    let mut journal = read_journal(path)?;
    if journal.phase != "staged" {
        bail!(
            "This upgrade attempt has already started or finished. Use explicit recovery if needed"
        );
    }
    // Discovery in another process can race launch. Recheck under the same
    // exclusive lock used for application replacement, before stopping anything
    // or creating a new checkpoint. Refusal needs no rollback of this attempt.
    if !crash_recovery::pending_locked(&upgrades, Some(path))?.is_empty() {
        journal.error =
            Some("Recover the interrupted Jam upgrade before starting another upgrade".into());
        save_journal(path, &mut journal, "abandoned")?;
        bail!("Recover the interrupted Jam upgrade before starting another upgrade");
    }
    let result = apply_inner(path, &mut journal);
    if let Err(ref error) = result {
        // Before preparation, no app, daemon or live state has been changed.
        // A refusal (such as fresh sessions invalidating consent) must not
        // run restoration or relaunch another copy of the still-running app.
        if desktop::desktop_release(&journal.staged.release) && journal.phase == "staged" {
            journal.error = Some(format!("{error:#}"));
            save_journal(path, &mut journal, "abandoned")?;
            return result;
        }
        if journal.plan.local_running {
            let expected = desktop::daemon_for_plan(&journal, false)?;
            if let Ok(expected) = fs::canonicalize(expected) {
                let _ = owned_call(
                    &crate::socket(),
                    &expected,
                    crate::Request::AbortUpgrade {
                        token: journal.token.clone(),
                    },
                );
            }
        }
        let latest = read_journal(path)?;
        if !["local_verified", "complete", "complete_with_pending"].contains(&latest.phase.as_str())
            && let Err(rollback) = recover_previous(path, &journal)
        {
            let mut retained = read_journal(path)?;
            retained.error = Some(format!(
                "Upgrade failed: {error:#}. Recovery needs attention: {rollback:#}"
            ));
            write_json(path, &retained)?;
            return Err(rollback).context("Upgrade failed and rollback also failed. Inspect the retained transaction directory");
        }
        let latest = read_journal(path)?;
        let phase = if [
            "local_verified",
            "complete",
            "complete_with_pending",
            "recovered",
            "rolled_back",
        ]
        .contains(&latest.phase.as_str())
        {
            latest.phase.clone()
        } else {
            "failed".into()
        };
        journal = latest;
        journal.error = Some(format!("{error:#}"));
        save_journal(path, &mut journal, &phase)?;
    }
    if result.is_ok() {
        // The detached apply process still owns install.lock. A maintenance
        // failure cannot turn a verified upgrade into a rollback.
        if let Err(error) = retention::sweep_after_apply(&upgrades, path, KEY) {
            jam_log::warn!("Could not retire obsolete upgrade stages: {error:#}");
        }
    }
    result
}
fn candidate_path(path: &Path, journal: &Journal) -> Result<PathBuf> {
    Ok(journal
        .plan
        .installation
        .parent()
        .context("Missing application parent")?
        .join(format!(
            ".Jam-upgrade-{}",
            path.parent()
                .context("Missing transaction directory")?
                .file_name()
                .context("Missing transaction ID")?
                .to_string_lossy()
        )))
}
fn owned_call(socket: &Path, executable: &Path, request: crate::Request) -> Result<crate::Message> {
    let mut stream = std::os::unix::net::UnixStream::connect(socket)?;
    stream.set_read_timeout(Some(Duration::from_secs(10)))?;
    stream.set_write_timeout(Some(Duration::from_secs(10)))?;
    // Identity belongs to this connection, not a prior path probe which another
    // installation could replace before the mutating request is delivered.
    if crate::protocol::local_daemon_executable_on(&stream)? != executable {
        bail!("Another installation owns the local daemon. It was left unchanged");
    }
    if !matches!(crate::read_frame::<crate::Message>(&mut stream)?,crate::Message::Hello(ref version) if version.starts_with("jam/"))
    {
        bail!("Unknown daemon. It was left unchanged");
    }
    crate::write_frame(&mut stream, &request)?;
    match crate::read_frame::<crate::Message>(&mut stream)? {
        crate::Message::Error(error) => bail!("{error}"),
        reply => Ok(reply),
    }
}
fn stop_owned_rollback_daemon(
    socket: &Path,
    daemon: &Path,
    state: &Path,
    token: &str,
    version: &str,
) -> Result<()> {
    if !crash_recovery::daemon_present(socket)? {
        return Ok(());
    }
    let executable = fs::canonicalize(daemon)?;
    let crate::Message::HostInfo {
        release_version,
        build,
        ..
    } = owned_call(socket, &executable, crate::Request::HostInfo)?
    else {
        bail!("Cannot establish daemon ownership. It was left unchanged");
    };
    if release_version.as_deref() != Some(version) {
        bail!("Another daemon version owns the socket. It was left unchanged");
    }
    let info = Command::new(&executable).arg("--build-info").output()?;
    let info_value: serde_json::Value = serde_json::from_slice(&info.stdout)?;
    if !info.status.success() || info_value["build"].as_str() != Some(build.as_str()) {
        bail!("The daemon build changed. Existing sessions were left unchanged");
    }
    use std::os::unix::fs::{MetadataExt, OpenOptionsExt};
    let boot = fs::OpenOptions::new()
        .read(true)
        .custom_flags(libc::O_NOFOLLOW)
        .open(state.join(crate::server::UPGRADE_BOOT_FILE))?;
    let metadata = boot.metadata()?;
    if !metadata.is_file()
        || metadata.uid() != unsafe { libc::geteuid() }
        || metadata.mode() & 0o077 != 0
    {
        bail!("Cannot verify upgrade startup ownership. Existing sessions were left unchanged");
    }
    let marker: serde_json::Value = serde_json::from_reader(boot.take(65536))?;
    if marker["token"].as_str() != Some(token) {
        bail!("Another transaction owns startup. It was left unchanged");
    }
    if !matches!(
        owned_call(
            socket,
            &executable,
            crate::Request::StopUpgrade {
                token: token.into()
            }
        )?,
        crate::Message::Ok
    ) {
        bail!("Unexpected owned rollback stop response");
    }
    wait_stopped(socket)
}
fn rollback_files_at(
    path: &Path,
    journal: &mut Journal,
    state: &Path,
    socket: &Path,
    after_exchange: impl FnOnce() -> Result<()>,
) -> Result<()> {
    let destination = journal.plan.installation.clone();
    if desktop::version(journal, &destination)?
        == semver::Version::parse(&journal.staged.release.version)?
    {
        let previous = candidate_path(path, journal)?;
        if desktop::version(journal, &previous)?
            >= semver::Version::parse(&journal.staged.release.version)?
        {
            bail!("Cannot verify previous application. Installed app and state were retained");
        }
        if !journal.plan.independent_server
            && !path
                .parent()
                .context("Missing transaction directory")?
                .join("checkpoint/complete.json")
                .is_file()
        {
            bail!("State checkpoint is incomplete. Installed app and state were retained");
        }
        if !journal.plan.independent_server {
            validated_checkpoint_files(&path.parent().unwrap().join("checkpoint"))?;
        }
        if !app_pids(&destination)?.is_empty() {
            bail!("Jam reopened during the upgrade. Its app and sessions were left unchanged");
        }
        if !journal.plan.independent_server {
            stop_owned_rollback_daemon(
                socket,
                &desktop::daemon_for_plan(journal, true)?,
                state,
                &journal.token,
                &journal.staged.release.version,
            )?;
            crash_recovery::preserve_interrupted_state(path, state)?;
        }
        // This durable intent must precede both namespace exchange and state
        // restoration. Recovery can finish either side of an interrupted swap.
        save_journal(path, journal, "recovering_previous")?;
        if !app_pids(&destination)?.is_empty()
            || (!journal.plan.independent_server && crash_recovery::daemon_present(socket)?)
        {
            bail!("Jam restarted during rollback. Existing app and sessions were left unchanged");
        }
        exchange(&destination, &previous)?;
        after_exchange()?;
        if !journal.plan.independent_server {
            restore_checkpoint_at(path, state)?;
        }
        save_journal(path, journal, "previous_restored")?;
    } else if journal.phase == "recovering_previous" {
        if !journal.plan.independent_server && crash_recovery::daemon_present(socket)? {
            bail!("A daemon started during rollback. Existing sessions were left unchanged");
        }
        if !journal.plan.independent_server
            && !path
                .parent()
                .context("Missing transaction directory")?
                .join("checkpoint/complete.json")
                .is_file()
        {
            bail!("State checkpoint is incomplete. Retained application and state");
        }
        if !journal.plan.independent_server {
            restore_checkpoint_at(path, state)?;
        }
        save_journal(path, journal, "previous_restored")?;
    }
    Ok(())
}
fn recover_previous(path: &Path, journal: &Journal) -> Result<()> {
    if desktop::desktop_release(&journal.staged.release) {
        let mut rollback = read_journal(path)?;
        rollback_files_at(
            path,
            &mut rollback,
            &crate::state_dir(),
            &crate::socket(),
            || Ok(()),
        )?;
        let mut restore = Command::new(desktop::cli_for(journal, false));
        restore.arg("__upgrade-restore").arg(path);
        if !path
            .parent()
            .context("Missing transaction directory")?
            .join("checkpoint/complete.json")
            .exists()
            || crash_recovery::daemon_present(&crate::socket())?
        {
            restore.arg("--preserve-intent");
        }
        run(&mut restore)?;
        if !journal.plan.app_pids.is_empty() {
            relaunch(journal)?;
        }
    }
    Ok(())
}
fn apply_inner(path: &Path, journal: &mut Journal) -> Result<()> {
    if ["complete", "complete_with_pending"].contains(&journal.phase.as_str()) {
        return Ok(());
    }

    if desktop::desktop_release(&journal.staged.release) {
        let destination = journal.plan.installation.clone();
        let installed = desktop::version(journal, &destination)?;
        if let Some(image) = &journal.plan.image {
            anyhow::ensure!(
                appimage::original_path(image, &destination)?,
                "The installed AppImage changed. Reopen Jam before updating"
            );
        }
        let requested = semver::Version::parse(&journal.staged.release.version)?;
        if installed > requested {
            bail!("A newer Jam is already installed. Refusing to replace it");
        }
        let candidate = candidate_path(path, journal)?;
        if installed < requested {
            if installed != semver::Version::parse(crate::RELEASE_VERSION)? {
                bail!("Installed version changed. Confirm the upgrade again");
            }
            // New sessions after consent require a fresh confirmation.
            revalidate_plan_targets(&mut journal.plan)?;
            let pids = app_pids(&destination)?;
            if pids.iter().any(|p| !journal.plan.app_pids.contains(p)) {
                bail!("Another Jam app started after confirmation. Confirm the upgrade again");
            }
            if let Some(image) = &journal.plan.image {
                use std::os::unix::fs::{OpenOptionsExt, PermissionsExt};
                let mut file = fs::OpenOptions::new()
                    .write(true)
                    .create_new(true)
                    .mode(0o600)
                    .open(&candidate)?;
                std::io::copy(&mut fs::File::open(&journal.staged.archive)?, &mut file)?;
                file.set_permissions(fs::Permissions::from_mode(
                    destination.metadata()?.permissions().mode() & 0o777,
                ))?;
                file.sync_all()?;
                drop(file);
                anyhow::ensure!(
                    appimage::prepare_payload(&candidate, &journal.staged.release.version)?
                        == image.next_daemon,
                    "Staged server changed"
                );
            } else {
                let extracted = unpack(&journal.staged)?;
                if candidate.exists() {
                    fs::remove_dir_all(&candidate)?;
                }
                let mut copy = if cfg!(target_os = "macos") {
                    Command::new("/usr/bin/ditto")
                } else {
                    let mut copy = Command::new("cp");
                    copy.args(["-a", "--reflink=auto", "--"]);
                    copy
                };
                run(copy.arg(extracted.join(desktop::BUNDLE)).arg(&candidate))?;
            }
            sync_tree(&candidate)?;
            fs::File::open(candidate.parent().unwrap())?.sync_all()?;
            if !journal.plan.independent_server {
                anyhow::ensure!(
                    crash_recovery::daemon_present(&crate::socket())? == journal.plan.local_running,
                    "Local server changed after confirmation. Review the upgrade again"
                );
            }
            save_journal(path, journal, "prepared")?;
            if journal.plan.local_running {
                let target = journal
                    .plan
                    .targets
                    .iter()
                    .find(|target| target.endpoint.is_empty())
                    .context("Missing local upgrade consent")?;
                let expected = desktop::daemon_for_plan(journal, false)?;
                if crate::protocol::local_daemon_executable(&crate::socket())? != expected {
                    bail!("Local daemon installation changed after consent. Left unchanged");
                }
                let reply = owned_call(
                    &crate::socket(),
                    &expected,
                    admission(target, &journal.token),
                )?;
                anyhow::ensure!(
                    matches!(reply, crate::Message::Ok),
                    "Unexpected upgrade admission reply"
                );
            }
            // Only stop the exact managed app processes approved in the plan.
            for pid in &pids {
                desktop::stop_installed_app(*pid, &destination)?;
            }
            let deadline = std::time::Instant::now() + Duration::from_secs(10);
            while !app_pids(&destination)?.is_empty() {
                if std::time::Instant::now() > deadline {
                    bail!("Jam did not quit. No files were replaced");
                }
                std::thread::sleep(Duration::from_millis(50));
            }
            if journal.plan.local_running {
                let expected = desktop::daemon_for_plan(journal, false)?;
                let reply = owned_call(
                    &crate::socket(),
                    &expected,
                    crate::Request::StopUpgrade {
                        token: journal.token.clone(),
                    },
                )?;
                anyhow::ensure!(
                    matches!(reply, crate::Message::Ok),
                    "Unexpected upgrade stop reply"
                );
                wait_stopped(&crate::socket())?;
            }
            if !journal.plan.independent_server {
                checkpoint(path)?;
            }
            if journal.plan.local_running {
                write_json(
                    &crate::state_dir().join(crate::server::UPGRADE_BOOT_FILE),
                    &serde_json::json!({"token":journal.token}),
                )?;
            }
            if let Some(image) = &journal.plan.image {
                anyhow::ensure!(
                    appimage::original_path(image, &destination)?,
                    "The AppImage changed during the upgrade. Its replacement was retained"
                );
                appimage::verify(&destination, &image.previous_version, KEY)?;
            }
            exchange(&destination, &candidate)?;
            save_journal(path, journal, "activated")?;
        }
        let cli = desktop::cli_for(journal, true);
        run(Command::new(&cli).arg("__upgrade-restore").arg(path))?;
        if !journal.plan.app_pids.is_empty() {
            relaunch(journal)?;
        }
        if candidate.exists() {
            if journal.plan.image.is_some() {
                fs::remove_file(candidate)?;
            } else {
                fs::remove_dir_all(candidate)?;
            }
        }
    } else {
        let extracted = unpack(&journal.staged)?;
        // systemd-run places this helper in its own cgroup, outside the daemon
        // being restarted, unlike setsid alone.
        let mut installer = Command::new("python3");
        installer
            .arg(extracted.join("install.py"))
            .arg(&extracted)
            .arg("--restart-active")
            .arg(format!("--transaction-token={}", journal.token))
            .arg(format!(
                "--checkpoint-path={}",
                path.parent()
                    .context("Missing transaction directory")?
                    .join("checkpoint")
                    .display()
            ));
        if journal.plan.local_running {
            use base64::Engine;
            let target = journal
                .plan
                .targets
                .iter()
                .find(|target| target.endpoint.is_empty())
                .context("Missing local consent")?;
            installer.arg(format!(
                "--approved-state={}",
                base64::engine::general_purpose::STANDARD
                    .encode(serde_json::to_vec(&admission(target, &journal.token))?)
            ));
        } else {
            installer.arg("--server-stopped");
        }
        run(&mut installer)?;
        let cli = journal
            .plan
            .installation
            .parent()
            .context("Missing server directory")?
            .join("current/jam");
        run(Command::new(cli).arg("__upgrade-restore").arg(path))?;
    }
    Ok(())
}
pub fn restore(path: &Path) -> Result<()> {
    restore_inner(path, false, false)
}
pub fn restore_local(path: &Path) -> Result<()> {
    restore_inner(path, true, false)
}
pub fn restore_preserving_intent(path: &Path) -> Result<()> {
    restore_inner(path, true, true)
}
fn restore_inner(path: &Path, local_only: bool, preserve_intent: bool) -> Result<()> {
    let mut journal = read_journal(path)?;
    if journal.plan.local_running {
        let activated = crate::RELEASE_VERSION == journal.staged.release.version;
        let expected = desktop::daemon_for_plan(&journal, activated)?;
        let local = journal
            .plan
            .targets
            .iter()
            .find(|t| t.endpoint.is_empty())
            .context("Missing approved local server")?;
        let (expected_build, expected_version) = if activated {
            (crate::SERVER_BUILD, Some(crate::RELEASE_VERSION))
        } else {
            (local.build.as_str(), local.version.as_deref())
        };
        if std::os::unix::net::UnixStream::connect(crate::socket()).is_err() {
            let log = fs::OpenOptions::new()
                .create(true)
                .append(true)
                .open(path.parent().unwrap().join("daemon.log"))?;
            let mut cmd = Command::new(&expected);
            cmd.stdin(Stdio::null())
                .stdout(log.try_clone()?)
                .stderr(log);
            use std::os::unix::process::CommandExt;
            unsafe {
                cmd.pre_exec(|| {
                    if libc::setsid() < 0 {
                        return Err(std::io::Error::last_os_error());
                    }
                    Ok(())
                });
            }
            cmd.spawn()?;
        }
        let deadline = std::time::Instant::now() + Duration::from_secs(15);
        loop {
            if let Ok(crate::Message::HostInfo {
                build,
                release_version,
                ..
            }) = crate::call_at(&crate::socket(), crate::Request::HostInfo)
            {
                if crate::protocol::local_daemon_executable(&crate::socket())? != expected {
                    bail!("Another installation owns the daemon socket. It was left unchanged");
                }
                if build != expected_build || release_version.as_deref() != expected_version {
                    bail!("Another daemon owns the socket. It was left unchanged");
                }
                break;
            }
            if std::time::Instant::now() > deadline {
                bail!("Updated local daemon did not become healthy");
            }
            std::thread::sleep(Duration::from_millis(100));
        }
    }
    let already_verified = [
        "local_verified",
        "complete",
        "complete_with_pending",
        "recovered",
    ]
    .contains(&journal.phase.as_str());
    let boot = crate::state_dir().join(crate::server::UPGRADE_BOOT_FILE);
    let held = if journal.plan.local_running && boot.exists() {
        let marker: serde_json::Value = serde_json::from_slice(&fs::read(&boot)?)?;
        if marker["token"] != journal.token {
            bail!("Upgrade boot ownership changed. Existing work was left unchanged");
        }
        true
    } else {
        false
    };
    if journal.plan.local_running
        && !already_verified
        && !held
        && crate::RELEASE_VERSION == journal.staged.release.version
    {
        bail!("Upgrade boot hold is missing. Recover the installation before resuming work");
    }
    save_journal(path, &mut journal, "local_verified")?;
    if held {
        let expected = desktop::daemon_for_plan(
            &journal,
            crate::RELEASE_VERSION == journal.staged.release.version,
        )?;
        if !matches!(
            owned_call(
                &crate::socket(),
                &expected,
                crate::Request::CommitUpgrade {
                    token: journal.token.clone()
                }
            )?,
            crate::Message::Ok
        ) {
            bail!("Unexpected owned upgrade commit response");
        }
    }
    if journal.plan.local_running
        && !preserve_intent
        && (!already_verified || held)
        && let Some(local) = journal.plan.targets.iter().find(|t| t.endpoint.is_empty())
    {
        for pane in &local.panes {
            crate::call_at(
                &crate::socket(),
                crate::Request::Restart { pane: pane.clone() },
            )?;
        }
    }
    #[cfg(target_os = "linux")]
    if !desktop::desktop_release(&journal.staged.release)
        && crate::RELEASE_VERSION == journal.staged.release.version
    {
        let source = journal.staged.directory.join("extracted");
        let mut command = Command::new("python3");
        command
            .arg(source.join("install.py"))
            .arg(&source)
            .arg(format!("--commit-transaction={}", journal.token));
        if !journal.plan.local_running {
            command.arg("--server-stopped");
        }
        run(&mut command)?;
    }
    if crate::RELEASE_VERSION != journal.staged.release.version {
        // Rollback restores only the previous local installation. Never update
        // remotes to a release whose local health check just failed.
        journal.error = Some("Previous Jam installation restored".into());
        return save_journal(path, &mut journal, "rolled_back");
    }
    if local_only {
        journal.error = Some(
            "Local installation recovered. Remote upgrades require a fresh confirmation.".into(),
        );
        return save_journal(path, &mut journal, "recovered");
    }
    let pending = restore_remotes(&journal);
    journal.error = (!pending.is_empty()).then(|| pending.join("\n"));
    let phase = if journal.error.is_some() {
        "complete_with_pending"
    } else {
        "complete"
    };
    save_journal(path, &mut journal, phase)
}
/// The Mac server is covered by the signed app ZIP hash, including when a
/// Linux client coordinates the rollout. Extract just that member.
fn mac_remote_payload(staged: &Staged) -> Result<PathBuf> {
    let asset = staged
        .release
        .assets
        .iter()
        .find(|a| a.platform == "macos" && a.arch == "aarch64")
        .context("Missing Mac release archive")?;
    let archive = staged.directory.join(&asset.name);
    verify_file(&archive, asset)?;
    let member = "Jam.app/Contents/Resources/remote/macos-aarch64.tar.gz";
    let path = staged
        .directory
        .join(format!("mac-server-{}.tar.gz", crate::id()));
    let file = fs::File::create_new(&path)?;
    let mut extract = if cfg!(target_os = "macos") {
        let mut cmd = Command::new("/usr/bin/unzip");
        cmd.arg("-p").arg(&archive).arg(member);
        cmd
    } else {
        let mut cmd = Command::new("python3");
        cmd.args(["-c", "import shutil, sys, zipfile; z = zipfile.ZipFile(sys.argv[1]); shutil.copyfileobj(z.open(sys.argv[2]), sys.stdout.buffer)"])
            .arg(&archive).arg(member);
        cmd
    };
    if let Err(error) = run(extract.stdout(file)) {
        let _ = fs::remove_file(&path);
        return Err(error.context("Could not extract the Mac server from the release"));
    }
    Ok(path)
}

fn restore_remotes(journal: &Journal) -> Vec<String> {
    let mut pending = vec![];
    let mut mac_payload: Option<PathBuf> = None;
    let mut image_servers = None;
    for target in &journal.plan.targets {
        if target.endpoint.is_empty() {
            continue;
        }
        let mut target = target.clone();
        let result = (|| -> Result<()> {
            let (_, current) = connect_remote_target(&target.endpoint, &target.name)?;
            let remote_version = current
                .version
                .as_deref()
                .context("Remote release is unknown. Explicit migration required")?;
            if semver::Version::parse(remote_version)?
                >= semver::Version::parse(&journal.staged.release.version)?
            {
                return Ok(());
            }
            revalidate_target(&mut target, &current)?;
            let arch = crate::remote::server_arch(&target.endpoint)?;
            let archive = if let Some(image) = &journal.plan.image {
                if image_servers.is_none() {
                    let verified = appimage::prepare_payload(
                        &journal.staged.archive,
                        &journal.staged.release.version,
                    )?;
                    anyhow::ensure!(verified == image.next_daemon, "Staged server changed");
                    image_servers = Some(
                        verified
                            .parent()
                            .unwrap()
                            .parent()
                            .unwrap()
                            .join("share/jam/servers"),
                    );
                }
                crate::server_control::artifact(image_servers.as_ref().unwrap(), &arch)?.0
            } else if arch == "macos-aarch64" {
                if mac_payload.is_none() {
                    mac_payload = Some(mac_remote_payload(&journal.staged)?);
                }
                mac_payload.as_ref().unwrap().clone()
            } else {
                let archive = journal
                    .staged
                    .directory
                    .join(format!("remote-{arch}.tar.gz"));
                let asset = journal
                    .staged
                    .release
                    .assets
                    .iter()
                    .find(|a| a.platform == "linux" && a.arch == arch)
                    .context("Missing remote release artifact")?;
                if !archive.is_file() {
                    bail!("Remote artifact was not staged. Run the upgrade again");
                }
                verify_file(&archive, asset)?;
                archive
            };
            crate::remote::install_release(
                &target.endpoint,
                &archive,
                &serde_json::to_value(admission(&target, &journal.token))?,
            )?;
            crate::remote::disconnect(&target.endpoint);
            let socket = crate::remote::connect(&target.endpoint)?;
            for pane in &target.panes {
                crate::call_at(&socket, crate::Request::Restart { pane: pane.clone() })?;
            }
            Ok(())
        })();
        if let Err(error) = result {
            pending.push(format!("{}: {error:#}", target.name));
        }
    }
    if let Some(path) = mac_payload {
        let _ = fs::remove_file(path);
    }
    if !journal.plan.offline.is_empty() {
        pending.push(format!(
            "Offline machines require confirmation when reachable: {}",
            journal.plan.offline.join(", ")
        ));
    }
    pending
}
/// Read progress without exposing provider data or requiring another network request.
pub fn status(path: &Path) -> Result<serde_json::Value> {
    let journal = journal_metadata(path)?;
    Ok(
        serde_json::json!({"version":journal.staged.release.version,"phase":journal.phase,"error":journal.error}),
    )
}
pub fn cli(check_only: bool, yes: bool, json: bool) -> Result<()> {
    let result = check()?;
    if check_only || !result.available {
        if json {
            println!("{}", serde_json::to_string(&result)?);
        } else if let Some(release) = &result.release {
            println!(
                "{} is available (installed {})",
                release.version, result.current
            );
        } else {
            println!("{} is up to date", result.current);
        }
        return Ok(());
    }
    if appimage::current().is_none() {
        managed(&std::env::current_exe()?)?;
    }
    let staged = stage(result.release.as_ref().unwrap())?;
    let plan = plan(&staged)?;
    eprintln!(
        "Upgrade Jam to {}. Restart {} app instance(s) and {} server(s).",
        staged.release.version,
        plan.app_pids.len(),
        plan.targets.len()
    );
    for target in &plan.targets {
        eprintln!(
            "  {}: {} running terminal(s)",
            target.name,
            target.panes.len()
        );
    }
    if !plan.offline.is_empty() {
        eprintln!("  Pending offline machines: {}", plan.offline.join(", "));
    }
    if !yes {
        use std::io::IsTerminal;
        if !std::io::stdin().is_terminal() {
            bail!(
                "Upgrade requires interruption confirmation. Use --yes to explicitly approve restarting running sessions"
            );
        }
        eprint!("Running shell jobs may end. Upgrade and restart now? [y/N] ");
        std::io::stderr().flush()?;
        let mut answer = String::new();
        std::io::stdin().read_line(&mut answer)?;
        if !["y", "yes"].contains(&answer.trim().to_ascii_lowercase().as_str()) {
            if json {
                println!("{}", serde_json::json!({"cancelled":true}));
            }
            return Ok(());
        }
    }
    let journal = launch(&staged, &plan)?;
    if json {
        println!("{}", serde_json::json!({"started":true,"journal":journal}));
    } else {
        println!("Upgrade started. Progress: {}", journal.display());
    }
    Ok(())
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn relaunch_keeps_an_existing_application_process() {
        let fixture = tempfile::tempdir().unwrap();
        let installation = fs::canonicalize(fixture.path())
            .unwrap()
            .join(desktop::BUNDLE);
        let executable = installation.join(desktop::APP);
        fs::create_dir_all(executable.parent().unwrap()).unwrap();
        fs::copy("/bin/sleep", &executable).unwrap();
        let journal: Journal = serde_json::from_value(serde_json::json!({
            "schema":1,"token":"unused","phase":"staged","error":null,"environment":{},
            "staged":{"directory":fixture.path(),"archive":fixture.path().join("unused.zip"),
                "release":{"schema":1,"version":"0.0.5","protocol":crate::VERSION,
                    "min_macos":"14.0","assets":[]}},
            "plan":{"installation":installation.clone(),"local_running":false,"targets":[],
                "offline":[],"app_pids":[]}
        }))
        .unwrap();
        let mut child = Command::new(&executable).arg("60").spawn().unwrap();
        let pid = child.id() as i32;
        let observed = app_pids(&installation);
        // This intentionally has no launchable Info.plist. An unnecessary
        // LaunchServices call fails rather than silently passing the test.
        let result = relaunch(&journal);
        let alive = child.try_wait();
        let _ = child.kill();
        child.wait().unwrap();
        assert_eq!(observed.unwrap(), vec![pid]);
        assert!(alive.unwrap().is_none());
        result.unwrap();
    }
    #[test]
    fn active_updater_rejects_another_launch_before_creating_a_journal() {
        use std::os::unix::fs::PermissionsExt;
        let fixture = tempfile::tempdir().unwrap();
        fs::set_permissions(fixture.path(), fs::Permissions::from_mode(0o700)).unwrap();
        let upgrades = fixture.path().join("upgrades");
        crate::server::private_dir(&upgrades).unwrap();
        let lock = installation_lock(&upgrades).unwrap();
        lock.lock_exclusive().unwrap();
        let output = Command::new(std::env::current_exe().unwrap())
            .args([
                "--exact",
                "upgrade::tests::launch_admission_child",
                "--ignored",
            ])
            .env("JAM_UPGRADE_ADMISSION_FIXTURE", "1")
            .env("JAM_STATE_DIR", fixture.path())
            .env("JAM_SOCKET", fixture.path().join("unused.sock"))
            .output()
            .unwrap();
        assert!(
            output.status.success(),
            "stdout: {}\nstderr: {}",
            String::from_utf8_lossy(&output.stdout),
            String::from_utf8_lossy(&output.stderr)
        );
        let entries: Vec<_> = fs::read_dir(&upgrades)
            .unwrap()
            .map(|entry| entry.unwrap().file_name())
            .collect();
        assert_eq!(
            entries,
            vec![std::ffi::OsString::from("install.lock")],
            "A rejected concurrent launch must not leave an unfinished journal"
        );
    }
    #[test]
    #[ignore = "controlled child with a private profile and no updater helper"]
    fn launch_admission_child() {
        assert_eq!(
            std::env::var("JAM_UPGRADE_ADMISSION_FIXTURE").as_deref(),
            Ok("1")
        );
        let staged = Staged {
            _lease: None,
            directory: crate::state_dir().join("must-not-be-read"),
            archive: crate::state_dir().join("must-not-be-read.zip"),
            release: Release {
                schema: 1,
                version: "0.0.3".into(),
                protocol: crate::VERSION.into(),
                min_macos: "14.0".into(),
                assets: vec![],
            },
        };
        let plan = Plan {
            image: None,
            installation: crate::state_dir().join("untouched"),
            local_running: false,
            independent_server: false,
            targets: vec![],
            offline: vec![],
            app_pids: vec![],
        };
        let error = launch(&staged, &plan).unwrap_err();
        assert!(
            format!("{error:#}").contains("Another Jam upgrade or recovery is running"),
            "{error:#}"
        );
    }
    use ed25519_dalek::{Signer, SigningKey};
    #[test]
    fn signed_manifest_rejects_tampering_and_unsafe_assets() {
        let key = SigningKey::from_bytes(&[7; 32]);
        let public = hex(&key.verifying_key().to_bytes());
        let mut release = Release {
            schema: 1,
            version: "0.0.2".into(),
            protocol: "jam/test".into(),
            min_macos: "14.0".into(),
            assets: vec![Asset {
                name: "Jam-v0.0.2-macos-arm64.zip".into(),
                platform: "macos".into(),
                arch: "aarch64".into(),
                sha256: "ab".repeat(32),
                size: 3,
            }],
        };
        let bytes = serde_json::to_vec(&release).unwrap();
        let signature = hex(&key.sign(&bytes).to_bytes());
        assert!(authenticate(&bytes, &signature, &public).is_ok());
        let mut damaged = bytes.clone();
        damaged[10] ^= 1;
        assert!(authenticate(&damaged, &signature, &public).is_err());
        release.assets[0].name = "../../bad.zip".into();
        let bytes = serde_json::to_vec(&release).unwrap();
        assert!(authenticate(&bytes, &hex(&key.sign(&bytes).to_bytes()), &public).is_err());
    }
    #[test]
    fn download_progress_counts_bytes_across_archives_and_only_finishes_on_the_last_byte() {
        let mut received = 0;
        let mut bytes = vec![];
        let samples = std::cell::RefCell::new(Vec::new());
        let report = |percent| samples.borrow_mut().push(percent);
        for size in [65_537, 34_462, 1] {
            copy_download(
                std::io::repeat(7).take(size),
                &mut bytes,
                &mut received,
                100_000,
                &report,
            )
            .unwrap();
        }
        assert_eq!(bytes, vec![7; 100_000]);
        assert_eq!(samples.into_inner(), [65, 99, 100]);
    }

    #[test]
    fn reopening_an_upgrade_reuses_only_matching_verified_downloads() {
        let directory = tempfile::tempdir().unwrap();
        let key = SigningKey::from_bytes(&[7; 32]);
        let public = hex(&key.verifying_key().to_bytes());
        let mut release = Release {
            schema: 1,
            version: "1.0.0".into(),
            protocol: "jam/test".into(),
            min_macos: "14.0".into(),
            assets: [
                ("macos", "aarch64", "Jam-v1.0.0-macos-arm64.zip"),
                ("linux", "aarch64", "jam-v1.0.0-linux-aarch64.tar.gz"),
                ("linux", "x86_64", "jam-v1.0.0-linux-x86_64.tar.gz"),
            ]
            .into_iter()
            .map(|(platform, arch, name)| Asset {
                name: name.into(),
                platform: platform.into(),
                arch: arch.into(),
                size: 4,
                sha256: hex(&Sha256::digest(b"good")),
            })
            .collect(),
        };
        let download = |release: &Release| -> Result<Staged> {
            let path = directory.path();
            let bytes = serde_json::to_vec(release)?;
            fs::write(path.join("manifest.sig"), hex(&key.sign(&bytes).to_bytes()))?;
            fs::write(path.join("manifest.json"), bytes)?;
            fs::create_dir_all(path.join("extracted"))?;
            let asset = release
                .assets
                .iter()
                .find(|a| a.platform == platform() && a.arch == std::env::consts::ARCH)
                .unwrap();
            let archive = path.join(&asset.name);
            fs::write(&archive, b"good")?;
            for a in release.assets.iter().filter(|a| a.platform == "linux") {
                fs::write(path.join(format!("remote-{}.tar.gz", a.arch)), b"good")?;
            }
            Ok(Staged {
                _lease: None,
                directory: path.to_owned(),
                release: release.clone(),
                archive,
            })
        };
        let mut cached = None;
        reuse_or_stage(&mut cached, &release, &public, download).unwrap();
        reuse_or_stage(&mut cached, &release, &public, |_| {
            panic!("re-downloaded a verified release")
        })
        .unwrap();
        fs::write(directory.path().join("remote-x86_64.tar.gz"), b"evil").unwrap();
        let mut downloads = 0;
        let mut counted = |r: &Release| {
            downloads += 1;
            download(r)
        };
        reuse_or_stage(&mut cached, &release, &public, &mut counted).unwrap();
        release.min_macos = "15.0".into();
        reuse_or_stage(&mut cached, &release, &public, &mut counted).unwrap();
        assert_eq!(downloads, 2);
    }
    #[test]
    fn archive_paths_and_checksums_are_verified() {
        assert!(safe_names("Jam.app/Contents/MacOS/Jam\n").is_ok());
        assert!(safe_names("../escape").is_err());
        assert!(safe_names("/absolute").is_err());
        assert!(safe_names("a/../../escape").is_err());
        let dir = tempfile::tempdir().unwrap();
        let file = dir.path().join("archive");
        fs::write(&file, b"good").unwrap();
        let asset = Asset {
            name: "unused".into(),
            platform: "macos".into(),
            arch: "aarch64".into(),
            size: 4,
            sha256: hex(&Sha256::digest(b"good")),
        };
        assert!(verify_file(&file, &asset).is_ok());
        fs::write(&file, b"evil").unwrap();
        assert!(verify_file(&file, &asset).is_err());
    }
    #[test]
    fn upgrade_probe_is_read_only_across_protocol_versions() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("socket");
        let listener = std::os::unix::net::UnixListener::bind(&path).unwrap();
        let server = std::thread::spawn(move || {
            let (mut stream, _) = listener.accept().unwrap();
            crate::write_frame(&mut stream, &crate::Message::Hello("jam/999:future".into()))
                .unwrap();
            assert!(matches!(
                crate::read_frame::<crate::Request>(&mut stream).unwrap(),
                crate::Request::HostInfo
            ));
            crate::write_frame(
                &mut stream,
                &crate::Message::HostInfo {
                    release_version: Some("9.0.0".into()),
                    home: "/tmp".into(),
                    protocol: "jam/999:future".into(),
                    build: "future".into(),
                    engine: "future".into(),
                    incarnation: "future".into(),
                },
            )
            .unwrap();
        });
        assert!(
            matches!(probe(&path,crate::Request::HostInfo).unwrap(),crate::Message::HostInfo{release_version:Some(v),..} if v=="9.0.0")
        );
        server.join().unwrap();
        assert!(
            probe(&path, crate::Request::Stop)
                .unwrap_err()
                .to_string()
                .contains("read-only")
        );
    }
    #[cfg(target_os = "macos")]
    #[test]
    fn whole_bundle_exchange_preserves_both_versions_and_rolls_back() {
        let dir = tempfile::tempdir().unwrap();
        let old = dir.path().join("Jam.app");
        let staged = dir.path().join("staged.app");
        fs::create_dir(&old).unwrap();
        fs::create_dir(&staged).unwrap();
        fs::write(old.join("version"), "old").unwrap();
        fs::write(staged.join("version"), "new").unwrap();
        exchange(&old, &staged).unwrap();
        assert_eq!(fs::read_to_string(old.join("version")).unwrap(), "new");
        assert_eq!(fs::read_to_string(staged.join("version")).unwrap(), "old");
        exchange(&old, &staged).unwrap();
        assert_eq!(fs::read_to_string(old.join("version")).unwrap(), "old");
        assert!(exchange(&old, &dir.path().join("missing")).is_err());
        assert_eq!(fs::read_to_string(old.join("version")).unwrap(), "old");
    }
    #[test]
    fn journals_reject_public_permissions_before_reading_commands() {
        use std::os::unix::fs::PermissionsExt;
        let dir = tempfile::tempdir().unwrap();
        let journal = dir.path().join("journal.json");
        fs::write(&journal, "{}").unwrap();
        fs::set_permissions(&journal, fs::Permissions::from_mode(0o644)).unwrap();
        assert!(
            read_journal(&journal)
                .unwrap_err()
                .to_string()
                .contains("private, owned")
        );
    }
    #[test]
    fn state_checkpoint_restores_old_layout_and_database_after_migration_failure() {
        let dir = tempfile::tempdir().unwrap();
        let state = dir.path().join("state");
        let transaction = dir.path().join("transaction");
        fs::create_dir(&state).unwrap();
        fs::create_dir(&transaction).unwrap();
        let journal = transaction.join("journal.json");
        fs::write(state.join("layout.json"), "old schema").unwrap();
        fs::write(state.join("coordination.sqlite"), "old db").unwrap();
        checkpoint_at(&journal, &state).unwrap();
        fs::write(state.join("layout.json"), "new unreadable schema").unwrap();
        fs::write(state.join("coordination.sqlite"), "new db").unwrap();
        fs::write(state.join("coordination.sqlite-wal"), "new wal").unwrap();
        restore_checkpoint_at(&journal, &state).unwrap();
        assert_eq!(
            fs::read_to_string(state.join("layout.json")).unwrap(),
            "old schema"
        );
        assert_eq!(
            fs::read_to_string(state.join("coordination.sqlite")).unwrap(),
            "old db"
        );
        assert!(!state.join("coordination.sqlite-wal").exists());
    }
    #[test]
    fn checkout_installation_cannot_be_overwritten() {
        let dir = tempfile::tempdir().unwrap();
        fs::write(dir.path().join("Cargo.toml"), b"workspace").unwrap();
        let exe = dir.path().join("jam");
        fs::write(&exe, b"bin").unwrap();
        assert!(
            managed(&exe)
                .unwrap_err()
                .to_string()
                .contains("Development checkouts")
        );
    }
}

pub mod crash_recovery;
pub mod retention;

pub fn recover_cli(yes: bool, json: bool) -> Result<()> {
    let pending = crash_recovery::pending()?;
    if pending.is_empty() {
        if json {
            println!("{}", serde_json::json!({"pending":[]}));
        } else {
            println!("No interrupted Jam upgrades");
        }
        return Ok(());
    }
    for item in &pending {
        eprintln!(
            "Interrupted upgrade to {}: {} ({})",
            item.version,
            item.phase,
            item.journal.display()
        );
    }
    if !yes {
        use std::io::IsTerminal;
        if !std::io::stdin().is_terminal() {
            bail!(
                "Recovery needs fresh confirmation. Use --yes to explicitly approve local recovery"
            );
        }
        eprint!("Recover local installations without replaying remote upgrades? [y/N] ");
        std::io::stderr().flush()?;
        let mut answer = String::new();
        std::io::stdin().read_line(&mut answer)?;
        if !["y", "yes"].contains(&answer.trim().to_ascii_lowercase().as_str()) {
            return Ok(());
        }
    }
    let journals = pending
        .iter()
        .map(|item| crash_recovery::launch_recovery(&item.journal))
        .collect::<Result<Vec<_>>>()?;
    if json {
        println!("{}", serde_json::json!({"recovering":journals}));
    } else {
        println!("Recovery started. Inspect the transaction journals for results.");
    }
    Ok(())
}

#[cfg(test)]
mod remote_tests;
