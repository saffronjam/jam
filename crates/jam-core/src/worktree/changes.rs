//! The sidebar counts HEAD-to-working-tree changes without rename detection,
//! plus non-ignored untracked files. List paths first, read only a selected pair.
use super::{git, git_bytes};
use anyhow::{Context, Result, ensure};
use base64::{Engine, engine::general_purpose::STANDARD};
use rustix::fs::{Mode, OFlags, openat};
use std::{
    fs::File,
    io::Read,
    path::{Component, Path, PathBuf},
};

fn root(path: &Path) -> Result<PathBuf> {
    let dir = git(path, &["rev-parse", "--show-toplevel"])?;
    Ok(PathBuf::from(dir.strip_suffix('\n').unwrap_or(&dir)))
}

fn paths<'a>(root: &Path, only: Option<&'a str>) -> Result<Vec<String>> {
    let mut files = Vec::new();
    let mut list = |mut args: Vec<&'a str>| -> Result<()> {
        args.push("--");
        if let Some(name) = only {
            args.push(name);
        }
        let bytes = git_bytes(root, &args)?;
        for name in bytes.split(|&b| b == 0).filter(|s| !s.is_empty()) {
            files.push(
                std::str::from_utf8(name)
                    .context("A changed filename is not UTF-8.")?
                    .to_owned(),
            );
        }
        Ok(())
    };
    if git(root, &["rev-parse", "--verify", "HEAD^{commit}"]).is_ok() {
        list(vec![
            "--literal-pathspecs",
            "diff",
            "--name-only",
            "-z",
            "--no-ext-diff",
            "--no-textconv",
            "--no-renames",
            "HEAD",
        ])?;
    } else {
        list(vec!["--literal-pathspecs", "ls-files", "-z", "--cached"])?;
    }
    list(vec![
        "--literal-pathspecs",
        "ls-files",
        "-z",
        "--others",
        "--exclude-standard",
    ])?;
    files.sort_unstable();
    files.dedup();
    Ok(files)
}

pub(crate) fn list(path: &Path) -> Result<Vec<String>> {
    paths(&root(path)?, None)
}

// Never follow a symlink, including one substituted for a parent directory
// between listing the checkout and opening the selected file.
fn working_file(root: &Path, name: &str) -> Result<Vec<u8>> {
    let mut file = File::open(root)?;
    let mut components = Path::new(name).components().peekable();
    while let Some(part) = components.next() {
        let Component::Normal(part) = part else {
            anyhow::bail!("Invalid Git path.")
        };
        let mut flags = OFlags::RDONLY | OFlags::NOFOLLOW | OFlags::CLOEXEC | OFlags::NONBLOCK;
        if components.peek().is_some() {
            flags |= OFlags::DIRECTORY;
        }
        file = match openat(&file, part, flags, Mode::empty()) {
            Ok(fd) => fd.into(),
            Err(rustix::io::Errno::NOENT) => return Ok(Vec::new()),
            Err(_) => {
                anyhow::bail!("Cannot open this file. Links and special files cannot be compared.")
            }
        };
    }
    ensure!(
        file.metadata()?.is_file(),
        "Only regular files can be compared."
    );
    let mut data = Vec::new();
    let limit = crate::file_preview::git::MAX_SIDE;
    file.take(limit as u64 + 1).read_to_end(&mut data)?;
    ensure!(
        data.len() <= limit,
        "Split comparisons support files up to 16 MiB per side."
    );
    Ok(data)
}

pub(crate) fn comparison(path: &Path, name: &str) -> Result<crate::Message> {
    let root = root(path)?;
    ensure!(
        !name.is_empty()
            && Path::new(name)
                .components()
                .all(|c| matches!(c, Component::Normal(_))),
        "Invalid Git path."
    );
    ensure!(
        paths(&root, Some(name))?.iter().any(|file| file == name),
        "This file is no longer changed. Reopen the changes list."
    );
    let working = working_file(&root, name)?;
    let original = if git(&root, &["rev-parse", "--verify", "HEAD^{commit}"]).is_ok() {
        let entry = git_bytes(
            &root,
            &["--literal-pathspecs", "ls-tree", "-z", "HEAD", "--", name],
        )?;
        if entry.is_empty() {
            vec![]
        } else {
            let header = std::str::from_utf8(entry.split(|b| *b == b'\t').next().unwrap())?;
            let [mode, "blob", hash] = header.split(' ').collect::<Vec<_>>()[..] else {
                anyhow::bail!("Only regular files can be compared.");
            };
            ensure!(mode.starts_with("100"), "Links cannot be compared.");
            crate::file_preview::git::blob(&root, hash)?
        }
    } else {
        vec![]
    };
    for data in [&original, &working] {
        ensure!(
            !data.contains(&0) && std::str::from_utf8(data).is_ok(),
            "Only UTF-8 text files can be compared."
        );
    }
    // Base64 bounds JSON framing even for control-heavy text.
    Ok(crate::Message::GitComparison {
        original: STANDARD.encode(original),
        working: STANDARD.encode(working),
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::{fs, os::unix::fs::symlink};

    #[test]
    fn compares_literal_checkout_paths_including_new_and_removed_files() -> Result<()> {
        let dir = tempfile::tempdir()?;
        let root = dir.path();
        git(root, &["init", "-b", "main"])?;
        fs::create_dir(root.join("sub"))?;
        fs::write(root.join(".gitignore"), "private\n")?;
        fs::write(root.join("private"), "ignored")?;
        fs::write(root.join("sub/[a]*.md"), "old")?;
        fs::write(root.join("deleted"), "gone")?;
        git(root, &["add", "."])?;
        assert_eq!(list(root)?.len(), 3);
        let pair = |name| -> Result<_> {
            let crate::Message::GitComparison { original, working } = comparison(root, name)?
            else {
                unreachable!()
            };
            Ok((STANDARD.decode(original)?, STANDARD.decode(working)?))
        };
        assert_eq!(pair("deleted")?, (vec![], b"gone".to_vec()));
        git(
            root,
            &[
                "-c",
                "user.name=Jam",
                "-c",
                "user.email=demo@example.org",
                "commit",
                "-m",
                "base",
            ],
        )?;
        fs::remove_file(root.join("deleted"))?;
        fs::write(root.join("sub/[a]*.md"), "staged")?;
        git(root, &["add", "-u"])?;
        fs::write(root.join("sub/[a]*.md"), "working")?;
        fs::write(root.join("new\nfile"), "first")?;
        assert_eq!(
            list(&root.join("sub"))?,
            ["deleted", "new\nfile", "sub/[a]*.md"]
        );
        assert_eq!(pair("deleted")?, (b"gone".to_vec(), vec![]));
        assert_eq!(pair("sub/[a]*.md")?, (b"old".to_vec(), b"working".to_vec()));
        assert_eq!(pair("new\nfile")?, (vec![], b"first".to_vec()));
        symlink(root.join("private"), root.join("link"))?;
        fs::write(root.join("binary"), [0u8, 1])?;
        for path in [
            "private",
            ".git/config",
            ".gitignore",
            "sub",
            "*",
            "../private",
            "/etc/passwd",
            "link",
            "binary",
        ] {
            assert!(pair(path).is_err(), "{path}");
        }
        Ok(())
    }
}
