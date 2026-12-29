//! Read a single previewed working file's status and its committed blob on the owning machine.
use anyhow::{Context, Result, ensure};
use serde::{Deserialize, Serialize};
use std::{path::Path, process::Command};

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum Change {
    New,
    Modified { blob: String },
}

fn command(path: &Path) -> Result<Command> {
    Ok(git_in(path.parent().context("Missing file directory")?))
}

fn git_in(directory: &Path) -> Command {
    let mut git = Command::new("git");
    git.args([
        "--no-optional-locks",
        "--literal-pathspecs",
        "-c",
        "core.fsmonitor=false",
        "-C",
    ])
    .arg(directory)
    .env("GIT_TERMINAL_PROMPT", "0");
    git
}

// A status pathspec can hide the source of a staged rename and report only an addition.
// Ask for paired rename records only for those ambiguous additions.
fn renamed_blob(path: &Path) -> Result<Option<String>> {
    let output = command(path)?
        .args([
            "diff",
            "--cached",
            "--raw",
            "-z",
            "--no-relative",
            "--no-abbrev",
            "--find-renames",
            "--diff-filter=R",
            "--no-ext-diff",
            "--no-textconv",
        ])
        .output()?;
    ensure!(output.status.success(), "Cannot inspect staged renames.");
    if output.stdout.is_empty() {
        return Ok(None);
    }
    let file = command(path)?
        .args(["ls-files", "-z", "--full-name", "--"])
        .arg(path.file_name().context("Missing filename")?)
        .output()?;
    let name = file
        .stdout
        .strip_suffix(&[0])
        .context("Missing staged path")?;
    let mut fields = output.stdout.split(|b| *b == 0);
    while let (Some(header), Some(_old), Some(new)) = (fields.next(), fields.next(), fields.next())
    {
        if new == name {
            let hash = header
                .split(|b| *b == b' ')
                .nth(2)
                .context("Missing rename source")?;
            return Ok(Some(std::str::from_utf8(hash)?.to_owned()));
        }
    }
    Ok(None)
}

pub(super) fn status(path: &Path) -> Result<Option<Change>> {
    let name = path.file_name().context("Missing filename")?;
    let result = command(path)?
        .args([
            "status",
            "--porcelain=v2",
            "-z",
            "--untracked-files=normal",
            "--ignore-submodules=all",
            "--",
        ])
        .arg(name)
        .output()?;
    if !result.status.success() || result.stdout.is_empty() {
        return Ok(None);
    }
    // Porcelain v2 puts the HEAD blob in field 7 for both ordinary and renamed paths.
    // Unmerged entries have different fields. Resolve HEAD directly in that case.
    let entry = &result.stdout;
    let blob = match entry.first() {
        Some(b'?') => return Ok(Some(Change::New)),
        Some(b'1' | b'2') => std::str::from_utf8(
            entry
                .split(|b| *b == b' ')
                .nth(6)
                .context("Missing HEAD blob")?,
        )?
        .to_owned(),
        Some(b'u') => {
            let entry = command(path)?
                .args(["ls-tree", "-z", "HEAD", "--"])
                .arg(name)
                .output()?;
            ensure!(entry.status.success(), "Cannot read HEAD");
            let header = entry
                .stdout
                .split(|b| *b == b'\t')
                .next()
                .unwrap_or_default();
            if header.is_empty() {
                return Ok(Some(Change::New));
            }
            std::str::from_utf8(header)?
                .split(' ')
                .nth(2)
                .context("Missing HEAD blob")?
                .to_owned()
        }
        _ => return Ok(None),
    };
    ensure!(
        [40, 64].contains(&blob.len()) && blob.bytes().all(|b| b.is_ascii_hexdigit()),
        "Invalid HEAD blob"
    );
    Ok(Some(if blob.bytes().all(|b| b == b'0') {
        renamed_blob(path)?.map_or(Change::New, |blob| Change::Modified { blob })
    } else {
        Change::Modified { blob }
    }))
}

pub(super) fn original(path: &Path, expected: &str) -> Result<Vec<u8>> {
    ensure!(
        matches!(status(path)?, Some(Change::Modified { blob }) if blob == expected),
        "The Git revision changed. Reopen the preview."
    );
    blob(path.parent().context("Missing file directory")?, expected)
}

pub(crate) const MAX_SIDE: usize = 16 * 1024 * 1024;
pub(crate) fn blob(directory: &Path, expected: &str) -> Result<Vec<u8>> {
    let size = git_in(directory)
        .args(["cat-file", "-s", expected])
        .output()?;
    ensure!(size.status.success(), "Cannot read the committed file.");
    let size: usize = std::str::from_utf8(&size.stdout)?.trim().parse()?;
    ensure!(
        size <= MAX_SIDE,
        "Split comparisons support files up to 16 MiB per side."
    );
    let data = git_in(directory)
        .args(["cat-file", "blob", expected])
        .output()?;
    ensure!(
        data.status.success() && data.stdout.len() == size,
        "Incomplete committed file."
    );
    ensure!(
        !data.stdout.contains(&0),
        "The committed version is a binary file."
    );
    Ok(data.stdout)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;

    #[test]
    fn compares_literal_paths_in_their_own_checkout() {
        let temp = tempfile::tempdir().unwrap();
        let run = |args: &[&str]| {
            assert!(
                Command::new("git")
                    .arg("-C")
                    .arg(temp.path())
                    .args([
                        "-c",
                        "user.name=Jam",
                        "-c",
                        "user.email=jam@example.invalid"
                    ])
                    .args(args)
                    .output()
                    .unwrap()
                    .status
                    .success()
            );
        };
        let dir = temp.path().join("src");
        fs::create_dir(&dir).unwrap();
        let file = dir.join("[example] - test.rs");
        fs::write(&file, "fn original() {}\n").unwrap();
        assert_eq!(status(&file).unwrap(), None);
        run(&["init", "-q"]);
        fs::write(temp.path().join(".gitignore"), "private.rs\n").unwrap();
        let ignored = dir.join("private.rs");
        fs::write(&ignored, "ignored").unwrap();
        assert_eq!(status(&ignored).unwrap(), None);
        assert_eq!(status(&file).unwrap(), Some(Change::New));
        run(&["add", "."]);
        assert_eq!(status(&file).unwrap(), Some(Change::New));
        run(&["commit", "-qm", "base"]);
        assert_eq!(status(&file).unwrap(), None);
        fs::write(&file, "fn staged() {}\n").unwrap();
        run(&["add", "."]);
        let Some(Change::Modified { blob }) = status(&file).unwrap() else {
            panic!()
        };
        fs::write(&file, "fn working() {}\n").unwrap();
        assert_eq!(original(&file, &blob).unwrap(), b"fn original() {}\n");
        assert!(original(&file, "HEAD").is_err());
        run(&["commit", "-qm", "new base"]);
        assert!(original(&file, &blob).is_err());
        run(&["mv", "src/[example] - test.rs", "renamed.rs"]);
        let renamed = temp.path().join("renamed.rs");
        let Some(Change::Modified { blob }) = status(&renamed).unwrap() else {
            panic!("staged rename must keep its committed side")
        };
        assert_eq!(original(&renamed, &blob).unwrap(), b"fn staged() {}\n");
    }
}
