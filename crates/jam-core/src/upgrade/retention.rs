//! Reclaim superseded downloads while keeping durable upgrade history readable.
use super::*;
use std::collections::{BTreeMap, BTreeSet};
use std::os::unix::fs::OpenOptionsExt;

#[derive(Debug, Serialize)]
pub struct Cleanup {
    pub stages: Vec<PathBuf>,
    pub dry_run: bool,
}

pub fn cleanup(dry_run: bool) -> Result<Cleanup> {
    let directory = crate::state_dir().join("upgrades");
    if !directory.try_exists()? {
        return Ok(Cleanup {
            stages: vec![],
            dry_run,
        });
    }
    crash_recovery::private_directory(&directory)?;
    let lock = installation_lock(&directory)?;
    lock.try_lock_exclusive()
        .context("Another Jam upgrade or recovery is running")?;
    // A standalone or stale development binary cannot establish which installed
    // release this profile needs to keep. Validate the managed CLI under the lock.
    managed_installation()?;
    sweep_locked(&directory, crate::RELEASE_VERSION, KEY, dry_run)
}

pub(super) fn sweep_after_apply(root: &Path, path: &Path, key: &str) -> Result<()> {
    let installed = read_journal_with_key(path, key)?;
    if matches!(
        installed.phase.as_str(),
        "complete" | "complete_with_pending"
    ) {
        sweep_locked(root, &installed.staged.release.version, key, false)?;
    }
    Ok(())
}

fn named(path: &Path, prefix: &str) -> bool {
    path.file_name()
        .and_then(|n| n.to_str())
        .and_then(|n| n.strip_prefix(prefix))
        .is_some_and(|s| uuid::Uuid::parse_str(s).is_ok_and(|id| id.to_string() == s))
}

// Jam has used both UUIDs and tempfile's six-character random suffix.
fn is_stage(path: &Path) -> bool {
    named(path, "stage-")
        || path
            .file_name()
            .and_then(|n| n.to_str())
            .and_then(|n| n.strip_prefix("stage-"))
            .is_some_and(|s| s.len() == 6 && s.bytes().all(|b| b.is_ascii_alphanumeric()))
}

fn stage_release(stage: &Path, key: &str) -> Result<Release> {
    for file in ["manifest.json", "manifest.sig"] {
        ensure_regular(&stage.join(file))?;
    }
    authenticate(
        &fs::read(stage.join("manifest.json"))?,
        &fs::read_to_string(stage.join("manifest.sig"))?,
        key,
    )
}

fn ensure_regular(path: &Path) -> Result<()> {
    anyhow::ensure!(
        fs::symlink_metadata(path)?.is_file(),
        "Expected a regular file at {}",
        path.display()
    );
    Ok(())
}

// Old Jam versions authenticate even terminal journals using staged.directory.
// Relocate the two signed files before atomically updating that journal. A crash
// at any point leaves at least one valid copy, and a retry is idempotent.
fn archive_manifest(journal_path: &Path, mut journal: Journal, key: &str) -> Result<()> {
    let dir = journal_path
        .parent()
        .context("Missing transaction directory")?
        .join("release-metadata");
    crate::server::private_dir(&dir)?;
    crash_recovery::private_directory(&dir)?;
    for name in ["manifest.json", "manifest.sig"] {
        let destination = dir.join(name);
        let source = journal.staged.directory.join(name);
        ensure_regular(&source)?;
        let mut file = tempfile::NamedTempFile::new_in(&dir)?;
        std::io::copy(&mut fs::File::open(source)?, &mut file)?;
        file.as_file().sync_all()?;
        file.persist(destination)?;
    }
    fs::File::open(&dir)?.sync_all()?;
    journal.staged.directory = dir;
    journal.staged.archive = journal.staged.directory.join(
        journal
            .staged
            .archive
            .file_name()
            .context("Missing release archive name")?,
    );
    journal.staged.verify_manifest(key)?;
    write_json(journal_path, &journal)
}

fn releasable(phase: &str) -> bool {
    matches!(phase, "complete" | "rolled_back" | "abandoned")
}

fn sweep_locked(root: &Path, current: &str, key: &str, dry_run: bool) -> Result<Cleanup> {
    crash_recovery::private_directory(root)?;
    let current = semver::Version::parse(current)?;
    let mut protected = BTreeSet::new();
    let mut completed = BTreeMap::<PathBuf, Vec<(PathBuf, Journal)>>::new();
    let mut candidates = Vec::new();
    let mut retired = Vec::new();
    // Read every journal before retiring anything. Unknown or unreadable
    // transaction state cannot safely prove that a stage is unused.
    for entry in fs::read_dir(root)? {
        let path = entry?.path();
        if named(&path, "retired-stage-") && path.symlink_metadata()?.is_dir() {
            retired.push(path);
            continue;
        }
        if is_stage(&path) {
            if path.symlink_metadata()?.is_dir() {
                candidates.push(path);
            }
            continue;
        }
        if !named(&path, "apply-") {
            continue;
        }
        let journal_path = path.join("journal.json");
        crash_recovery::transaction_at(&journal_path, root)?;
        let journal = read_journal_with_key(&journal_path, key)?;
        let stage = &journal.staged.directory;
        if stage == &path.join("release-metadata") && releasable(&journal.phase) {
            continue;
        }
        anyhow::ensure!(
            stage.parent() == Some(root) && is_stage(stage),
            "Unexpected stage reference in {}",
            journal_path.display()
        );
        if !crash_recovery::terminal(&journal.phase) {
            bail!(
                "Upgrade {} is still {}; stages retained",
                journal.staged.release.version,
                journal.phase
            );
        }
        if releasable(&journal.phase) && !appimage::portable(&journal.staged.release) {
            completed
                .entry(stage.clone())
                .or_default()
                .push((journal_path, journal));
        } else {
            // Includes unresolved remotes and local-only repairs that require fresh consent.
            protected.insert(stage.clone());
        }
    }
    let mut stages = Vec::new();
    // A previous sweep may have been interrupted while deleting a retired
    // tree. No journal points into these trees; the rename followed the
    // durable metadata updates while holding the same installation lock.
    for path in retired {
        crash_recovery::private_directory(&path)?;
        if !dry_run {
            fs::remove_dir_all(&path)?;
            fs::File::open(root)?.sync_all()?;
        }
        stages.push(path);
    }
    candidates.sort();
    for stage in candidates {
        if protected.contains(&stage) {
            continue;
        }
        // Older downloads may predate private staging directories. Leave
        // them alone without preventing cleanup of other verified stages.
        if crash_recovery::private_directory(&stage).is_err() {
            continue;
        }
        let lock = fs::OpenOptions::new()
            .read(true)
            .custom_flags(libc::O_NOFOLLOW | libc::O_DIRECTORY)
            .open(&stage)?;
        match FileExt::try_lock_exclusive(&lock) {
            Ok(()) => (),
            Err(e) if e.kind() == std::io::ErrorKind::WouldBlock => continue,
            Err(e) => return Err(e.into()),
        }
        // Unjournaled legacy downloads are eligible only if their signed
        // release is positively identified as older than the installed one.
        let Ok(release) = stage_release(&stage, key) else {
            continue;
        };
        if semver::Version::parse(&release.version)? >= current {
            continue;
        }
        if !dry_run {
            for (path, journal) in completed.remove(&stage).unwrap_or_default() {
                archive_manifest(&path, journal, key)?;
            }
            let retired = root.join(format!("retired-stage-{}", crate::id()));
            anyhow::ensure!(
                !retired.try_exists()?,
                "Retirement directory already exists"
            );
            fs::rename(&stage, &retired)?;
            fs::File::open(root)?.sync_all()?;
            fs::remove_dir_all(retired)?;
            fs::File::open(root)?.sync_all()?;
        }
        stages.push(stage);
    }
    Ok(Cleanup { stages, dry_run })
}

#[cfg(test)]
mod tests {
    use super::*;
    use ed25519_dalek::{Signer, SigningKey};
    use std::os::unix::fs::symlink;

    struct Fixture {
        dir: tempfile::TempDir,
        signer: SigningKey,
        key: String,
    }
    impl Fixture {
        fn new() -> Self {
            let dir = tempfile::Builder::new()
                .permissions(std::os::unix::fs::PermissionsExt::from_mode(0o700))
                .tempdir()
                .unwrap();
            let signer = SigningKey::from_bytes(&[11; 32]);
            let key = hex(signer.verifying_key().as_bytes());
            Self { dir, signer, key }
        }
        fn stage(&self, version: &str) -> Staged {
            let directory = self.dir.path().join(format!("stage-{}", crate::id()));
            crate::server::private_dir(&directory).unwrap();
            let release = Release {
                schema: 1,
                version: version.into(),
                protocol: crate::VERSION.into(),
                min_macos: "14.0".into(),
                assets: vec![],
            };
            let bytes = serde_json::to_vec(&release).unwrap();
            fs::write(
                directory.join("manifest.sig"),
                hex(&self.signer.sign(&bytes).to_bytes()),
            )
            .unwrap();
            fs::write(directory.join("manifest.json"), bytes).unwrap();
            let archive = directory.join("test.zip");
            fs::write(&archive, b"payload").unwrap();
            Staged {
                directory,
                archive,
                release,
                _lease: None,
            }
        }
        fn record(&self, stage: &Staged, phase: &str) -> PathBuf {
            let dir = self.dir.path().join(format!("apply-{}", crate::id()));
            crate::server::private_dir(&dir).unwrap();
            let journal = dir.join("journal.json");
            let plan = Plan {
                image: None,
                installation: self.dir.path().join("Jam.app"),
                local_running: false,
                independent_server: false,
                targets: vec![],
                offline: vec![],
                app_pids: vec![],
            };
            write_json(
                &journal,
                &Journal {
                    schema: 1,
                    token: crate::id(),
                    plan,
                    staged: stage.clone(),
                    phase: phase.into(),
                    error: None,
                    environment: Default::default(),
                },
            )
            .unwrap();
            fs::write(dir.join("checkpoint-marker"), b"keep").unwrap();
            journal
        }
        fn sweep(&self, dry_run: bool) -> Result<Cleanup> {
            sweep_locked(self.dir.path(), "1.2.0", &self.key, dry_run)
        }
    }

    #[test]
    fn current_staging_format_is_cleaned_and_unrecognized_directories_survive() {
        let f = Fixture::new();
        let mut stage = f.stage("1.0.0");
        let target = stage_directory(f.dir.path()).unwrap().keep();
        fs::rename(&stage.directory, &target).unwrap();
        stage.directory = target.clone();
        stage.archive = target.join("test.zip");
        let journal = f.record(&stage, "complete");
        let other = f.dir.path().join("stage-untouched");
        crate::server::private_dir(&other).unwrap();
        for name in ["manifest.json", "manifest.sig"] {
            fs::copy(target.join(name), other.join(name)).unwrap();
        }
        assert_eq!(f.sweep(false).unwrap().stages, [target]);
        assert!(other.join("manifest.json").is_file());
        assert!(read_journal_with_key(&journal, &f.key).is_ok());
    }

    #[test]
    fn obsolete_and_duplicate_stages_retire_once_and_history_still_authenticates() {
        let f = Fixture::new();
        let historical = f.stage("1.0.0");
        let journals = [
            f.record(&historical, "complete"),
            f.record(&historical, "complete"),
        ];
        let orphan = f.stage("1.0.0");
        let current = f.stage("1.2.0");
        let future = f.stage("1.3.0");
        let pending = f.stage("1.1.0");
        f.record(&pending, "complete");
        f.record(&pending, "complete_with_pending");
        let leased = f.stage("1.1.0");
        let lease = fs::File::open(&leased.directory).unwrap();
        FileExt::lock_shared(&lease).unwrap();
        let symlink_path = f.dir.path().join(format!("stage-{}", crate::id()));
        symlink(&current.directory, &symlink_path).unwrap();
        let preview = f.sweep(true).unwrap();
        assert_eq!(preview.stages.len(), 2);
        assert!(
            preview.stages.contains(&historical.directory)
                && preview.stages.contains(&orphan.directory)
        );
        assert!(historical.archive.exists() && orphan.archive.exists());
        assert_eq!(
            read_journal_with_key(&journals[0], &f.key)
                .unwrap()
                .staged
                .directory,
            historical.directory
        );
        assert_eq!(f.sweep(false).unwrap().stages, preview.stages);
        for path in journals {
            let saved = read_journal_with_key(&path, &f.key).unwrap();
            assert_eq!(saved.phase, "complete");
            assert!(saved.staged.directory.starts_with(path.parent().unwrap()));
            assert!(path.parent().unwrap().join("checkpoint-marker").is_file());
        }
        assert!(!historical.directory.exists() && !orphan.directory.exists());
        assert!(
            current.archive.exists()
                && future.archive.exists()
                && pending.archive.exists()
                && leased.archive.exists()
                && symlink_path.is_symlink()
        );
        assert!(f.sweep(false).unwrap().stages.is_empty());
        drop(lease);
        assert_eq!(f.sweep(false).unwrap().stages, [leased.directory]);
    }

    #[test]
    fn post_upgrade_sweep_waits_for_local_success_and_keeps_remote_retry_assets() {
        let f = Fixture::new();
        let old = f.stage("1.0.0");
        let current = f.stage("1.1.0");
        let pending = f.record(&current, "local_verified");
        sweep_after_apply(f.dir.path(), &pending, &f.key).unwrap();
        assert!(old.archive.is_file());
        let mut journal = read_journal_with_key(&pending, &f.key).unwrap();
        save_journal(&pending, &mut journal, "complete_with_pending").unwrap();
        sweep_after_apply(f.dir.path(), &pending, &f.key).unwrap();
        assert!(!old.directory.exists());
        assert!(current.archive.is_file());
        assert_eq!(
            read_journal_with_key(&pending, &f.key)
                .unwrap()
                .staged
                .directory,
            current.directory
        );
    }

    #[test]
    fn completes_interrupted_retirement_without_following_links() {
        let f = Fixture::new();
        let other = f.stage("2.0.0");
        let retired = f.dir.path().join(format!("retired-stage-{}", crate::id()));
        crate::server::private_dir(&retired).unwrap();
        symlink(&other.directory, retired.join("link")).unwrap();
        assert_eq!(
            f.sweep(false).unwrap().stages,
            std::slice::from_ref(&retired)
        );
        assert!(!retired.exists() && other.archive.exists());
    }
    #[test]
    fn interrupted_rollback_or_unreadable_history_prevents_any_cleanup() {
        let f = Fixture::new();
        let active = f.stage("1.0.0");
        let obsolete = f.stage("0.9.0");
        let path = f.record(&active, "recovering_previous");
        assert!(f.sweep(false).is_err());
        assert!(active.archive.is_file() && obsolete.archive.is_file());
        fs::write(path, b"incomplete journal").unwrap();
        assert!(f.sweep(false).is_err());
        assert!(active.archive.is_file() && obsolete.archive.is_file());
    }
}
