use std::{
    env,
    ffi::OsString,
    io,
    path::{Path, PathBuf},
    process::Stdio,
    sync::Arc,
    time::{Duration, SystemTime},
};

use eyre::{Result, WrapErr, eyre};
use tokio::{io::AsyncReadExt, process::Command, sync::Semaphore, task::spawn_blocking, time};

use crate::common::model::{Commit, CommitSha, Platform, Timestamp};

/// the bare clones nix keeps of the git repositories it fetched. a deployed
/// commit came through one of them, so its history is there without asking
/// the forge. clones of this share its one turn.
#[derive(Clone, Debug)]
pub struct GitCache {
    dirs: Arc<[PathBuf]>,
    turn: Arc<Semaphore>,
}

impl GitCache {
    /// a repository is whatever someone pushed, so finding a commit may take
    /// no longer than this, waiting for other lookups included
    const DEADLINE: Duration = Duration::from_secs(5);
    /// the most git may print; what it prints past it is never read
    const OUTPUT: u64 = 1024 * 1024;
    /// hash, commit time, author and subject, each ended by a NUL, which none
    /// of them can hold
    const FORMAT: &str = "--format=%H%x00%ct%x00%an%x00%s%x00";

    /// where nix keeps them for this user
    pub fn of_nix() -> Self {
        // runners start with this home, whatever the daemon's own environment
        let runners = rustix::process::geteuid().is_root().then(|| {
            Path::new(match Platform::current() {
                Platform::NixOs => "/root",
                Platform::Darwin => "/var/root",
            })
            .join(".cache/nix")
        });
        let own = nix_cache(|name| env::var_os(name), env::home_dir());

        let mut dirs: Vec<PathBuf> = own.into_iter().chain(runners).collect();
        dirs.dedup();
        Self::at(dirs.into_iter().map(|dir| dir.join("gitv3")))
    }

    /// the clones directly inside of each of `dirs`
    pub fn at(dirs: impl IntoIterator<Item = PathBuf>) -> Self {
        Self {
            dirs: dirs.into_iter().collect(),
            turn: Arc::new(Semaphore::new(1)),
        }
    }

    /// `rev` and the commits it builds on, newest first, at most `limit`;
    /// empty when no clone holds it. a shallow clone tells only as much of the
    /// history as it has.
    pub async fn log(&self, rev: CommitSha, limit: usize) -> Result<Vec<Commit>> {
        if limit == 0 {
            return Ok(Vec::new());
        }

        time::timeout(Self::DEADLINE, self.search(rev, limit))
            .await
            .wrap_err_with(|| eyre!("looking up commit {} took too long", rev.short()))?
    }

    async fn search(&self, rev: CommitSha, limit: usize) -> Result<Vec<Commit>> {
        // however many ask, one git at a time reads the disk
        let _turn = self.turn.acquire().await?;

        let dirs = self.dirs.clone();
        let clones = spawn_blocking(move || clones(&dirs)).await??;
        for clone in clones {
            let commits = history(&clone, rev, limit).await?;
            if commits.first().is_some_and(|commit| commit.rev == rev) {
                return Ok(commits);
            }
        }
        Ok(Vec::new())
    }
}

/// nix's cache directory, found the way nix finds it
pub(super) fn nix_cache(
    var: impl Fn(&str) -> Option<OsString>,
    home: Option<PathBuf>,
) -> Option<PathBuf> {
    let dir = |name| var(name).filter(|dir| !dir.is_empty()).map(PathBuf::from);

    dir("NIX_CACHE_HOME")
        .or_else(|| Some(dir("XDG_CACHE_HOME")?.join("nix")))
        .or_else(|| Some(home?.join(".cache/nix")))
}

/// every clone, those with a whole history first, then the last fetched into
fn clones(dirs: &[PathBuf]) -> io::Result<Vec<PathBuf>> {
    let mut clones = Vec::new();
    for dir in dirs {
        let entries = match dir.read_dir() {
            Ok(entries) => entries,
            Err(error) if error.kind() == io::ErrorKind::NotFound => continue,
            Err(error) => return Err(error),
        };
        for entry in entries {
            let entry = entry?;
            let path = entry.path();
            // nix keeps a lock file next to each clone
            if !path.join("objects").is_dir() {
                continue;
            }
            let fetched = entry
                .metadata()
                .and_then(|metadata| metadata.modified())
                .unwrap_or(SystemTime::UNIX_EPOCH);
            clones.push((
                path.join("shallow").exists(),
                std::cmp::Reverse(fetched),
                path,
            ));
        }
    }

    clones.sort();
    Ok(clones.into_iter().map(|(.., path)| path).collect())
}

/// what git tells of `rev` in one clone, nothing if it is not there
async fn history(clone: &Path, rev: CommitSha, limit: usize) -> Result<Vec<Commit>> {
    let mut git = command(clone, rev, limit)
        .spawn()
        .wrap_err("failed to run git")?;
    let stdout = git.stdout.take().expect("git's stdout is piped");

    let mut output = Vec::new();
    stdout
        .take(GitCache::OUTPUT)
        .read_to_end(&mut output)
        .await?;
    // it has either ended or still prints what nobody will read
    let _ = git.kill().await;

    Ok(parse(&output))
}

/// git in a clone whose configuration may say anything. `rev-list` is the
/// plumbing beneath `git log`: it reads none of the `log.*`, `pager.*` and
/// `gpg.*` settings that start programs, and runs no hooks.
fn command(clone: &Path, rev: CommitSha, limit: usize) -> Command {
    let mut command = Command::new("git");
    command
        .arg("--git-dir")
        .arg(clone)
        .args(["--no-pager", "rev-list", "--no-commit-header"])
        .args([GitCache::FORMAT, "--encoding=UTF-8"])
        .arg(format!("--max-count={limit}"))
        .arg(rev.to_string())
        .arg("--")
        .env_clear()
        .envs(env::var_os("PATH").map(|path| ("PATH", path)))
        .env("LC_ALL", "C")
        .env("GIT_CONFIG_NOSYSTEM", "1")
        .env("GIT_CONFIG_GLOBAL", "/dev/null")
        // a replacement would answer with another commit's text
        .env("GIT_NO_REPLACE_OBJECTS", "1")
        // a partial clone would fetch what it lacks. gits too old for the
        // first are refused every transport by the second
        .env("GIT_NO_LAZY_FETCH", "1")
        .env("GIT_ALLOW_PROTOCOL", "none")
        .env("GIT_TERMINAL_PROMPT", "0")
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .kill_on_drop(true);
    command
}

/// the commits in what git printed, up to the first that is cut short
fn parse(output: &[u8]) -> Vec<Commit> {
    let output = String::from_utf8_lossy(output);
    let mut fields: Vec<&str> = output.split('\0').collect();
    // the end of the last commit's line, or a field cut short
    fields.pop();

    let (commits, _) = fields.as_chunks::<4>();
    commits
        .iter()
        .map_while(|[rev, committed_at, author, subject]| {
            Some(Commit {
                rev: rev.trim_start().parse().ok()?,
                subject: printable(subject),
                author: printable(author),
                committed_at: Timestamp(committed_at.parse::<i64>().ok()?.checked_mul(1000)?),
            })
        })
        .collect()
}

/// `text` without control characters, which could draw on a terminal
fn printable(text: &str) -> String {
    text.chars().filter(|char| !char.is_control()).collect()
}
