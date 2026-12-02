//! Git plumbing: history, snapshots, and per-interval changes.
//!
//! All commands go through the `git` binary: it is already required to build a
//! film, and it keeps the crate free of a libgit2 dependency.

use std::path::{Path, PathBuf};
use std::process::Command;

use anyhow::{Context, bail};

#[derive(Debug, Clone)]
pub struct Commit {
    pub sha: String,
    pub short: String,
    /// ISO 8601 author date (`%aI`).
    pub date: String,
    pub timestamp: i64,
    pub author: String,
    pub subject: String,
}

/// One file touched between two frames, as `git diff --numstat` reports it.
#[derive(Debug, Clone)]
pub struct FileChange {
    pub path: String,
    pub added: u32,
    pub deleted: u32,
}

pub fn run(dir: &Path, args: &[&str]) -> anyhow::Result<String> {
    let out = Command::new("git")
        .arg("-C")
        .arg(dir)
        .args([
            "-c",
            "core.quotepath=false",
            "-c",
            "advice.detachedHead=false",
        ])
        .args(args)
        .output()
        .with_context(|| format!("failed to run git {}", args.join(" ")))?;
    if !out.status.success() {
        bail!(
            "git {} failed in {}: {}",
            args.join(" "),
            dir.display(),
            String::from_utf8_lossy(&out.stderr).trim()
        );
    }
    Ok(String::from_utf8_lossy(&out.stdout).into_owned())
}

/// Absolute repository root (the directory a film is built for).
pub fn toplevel(dir: &Path) -> anyhow::Result<PathBuf> {
    let out = run(dir, &["rev-parse", "--show-toplevel"])?;
    Ok(PathBuf::from(out.trim()))
}

/// First-parent history of `rev`, oldest first. Merge commits are kept: they
/// are part of the story even when their own diff is empty.
pub fn history(repo: &Path, rev: &str) -> anyhow::Result<Vec<Commit>> {
    let format = "--format=%H%x1f%h%x1f%aI%x1f%at%x1f%an%x1f%s%x1e";
    let out = run(
        repo,
        &[
            "log",
            "--first-parent",
            "--reverse",
            "--date-order",
            "--no-color",
            format,
            rev,
        ],
    )?;
    let mut commits = Vec::new();
    for record in out.split('\u{1e}') {
        let record = record.trim_start_matches(['\n', '\r']);
        if record.is_empty() {
            continue;
        }
        let mut fields = record.split('\u{1f}');
        let mut next = || fields.next().unwrap_or_default();
        let sha = next().to_string();
        if sha.is_empty() {
            continue;
        }
        let short = next().to_string();
        let date = next().to_string();
        let timestamp = next().parse::<i64>().unwrap_or(0);
        let author = next().to_string();
        let subject = next().to_string();
        commits.push(Commit {
            sha,
            short,
            date,
            timestamp,
            author,
            subject,
        });
    }
    Ok(commits)
}

/// Indices of the commits to analyse: all of them, or `max` of them spread
/// evenly, always keeping the first (birth) and the last (today).
pub fn sample(len: usize, max: usize) -> Vec<usize> {
    if len == 0 {
        return Vec::new();
    }
    if max == 0 || len <= max {
        return (0..len).collect();
    }
    if max == 1 {
        // A single frame can only be one moment: show the current state.
        return vec![len - 1];
    }
    let mut picks: Vec<usize> = (0..max).map(|k| k * (len - 1) / (max - 1)).collect();
    picks.dedup();
    if picks.last() != Some(&(len - 1)) {
        picks.push(len - 1);
    }
    picks
}

/// Files changed between two commits (net diff, renames split into a delete
/// and an add). Binary files report zero lines.
pub fn changes_between(repo: &Path, base: &str, head: &str) -> anyhow::Result<Vec<FileChange>> {
    let out = run(
        repo,
        &[
            "diff",
            "--numstat",
            "-z",
            "--no-renames",
            "--no-color",
            base,
            head,
        ],
    )?;
    let mut changes = Vec::new();
    for record in out.split('\0') {
        if record.is_empty() {
            continue;
        }
        let mut parts = record.splitn(3, '\t');
        let added = parts.next().unwrap_or_default();
        let deleted = parts.next().unwrap_or_default();
        let Some(path) = parts.next() else {
            continue;
        };
        changes.push(FileChange {
            path: path.to_string(),
            added: added.parse().unwrap_or(0),
            deleted: deleted.parse().unwrap_or(0),
        });
    }
    Ok(changes)
}

/// A detached worktree used to replay commits. Removed on drop (the git
/// registration too), so an interrupted run leaves at most a stale directory
/// that `git worktree prune` can forget.
pub struct Snapshot {
    repo: PathBuf,
    dir: PathBuf,
}

impl Snapshot {
    pub fn new(repo: &Path, sha: &str) -> anyhow::Result<Self> {
        let dir = std::env::temp_dir().join(format!(
            "modelfilm-{}-{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .map(|d| d.as_nanos())
                .unwrap_or(0)
        ));
        let dir_str = dir
            .to_str()
            .context("temporary directory is not valid UTF-8")?;
        // A previous run killed before its Drop can leave a registration.
        let _ = run(repo, &["worktree", "prune"]);
        run(repo, &["worktree", "add", "--detach", dir_str, sha])?;
        Ok(Snapshot {
            repo: repo.to_path_buf(),
            dir,
        })
    }

    pub fn path(&self) -> &Path {
        &self.dir
    }

    pub fn checkout(&self, sha: &str) -> anyhow::Result<()> {
        run(&self.dir, &["checkout", "-q", "--detach", sha])?;
        Ok(())
    }
}

impl Drop for Snapshot {
    fn drop(&mut self) {
        let dir_str = self.dir.to_string_lossy().into_owned();
        let _ = run(&self.repo, &["worktree", "remove", "--force", &dir_str]);
        if self.dir.exists() {
            let _ = std::fs::remove_dir_all(&self.dir);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn samples_keep_the_ends() {
        assert_eq!(sample(10, 0), (0..10).collect::<Vec<_>>());
        assert_eq!(sample(10, 4), vec![0, 3, 6, 9]);
        assert_eq!(sample(10, 1), vec![9]);
        assert_eq!(sample(3, 10), vec![0, 1, 2]);
        assert_eq!(sample(1, 4), vec![0]);
    }

    #[test]
    fn parses_numstat_zero_records() {
        // Mirrors `git diff --numstat -z`: `add\tdel\tpath\0`.
        let record = "3\t1\tsrc/A.java";
        let mut parts = record.splitn(3, '\t');
        assert_eq!(parts.next(), Some("3"));
        assert_eq!(parts.next(), Some("1"));
        assert_eq!(parts.next(), Some("src/A.java"));
    }
}
