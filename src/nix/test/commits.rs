use std::{
    fs,
    os::unix::fs::PermissionsExt,
    path::{Path, PathBuf},
    time::{Duration, Instant},
};

use crate::{
    common::model::{Commit, CommitSha},
    nix::{GitCache, commits::nix_cache},
    testing::GitFlake,
};

const UNKNOWN: &str = "caf4e2b9a1d6c3e8f0b2a4c6d8e0f1a3b5c7d9e1";

/// a directory of clones laid out as nix's `gitv3`
struct Clones(tempfile::TempDir);

impl Clones {
    fn new() -> Self {
        Self(tempfile::tempdir().unwrap())
    }

    fn add(&self, name: &str, repo: &GitFlake, args: &[&str]) -> PathBuf {
        let clone = self.0.path().join(name);
        // over file://, since a plain path ignores `--depth`
        let url = format!("file://{}", repo.dir.path().display());
        let target = clone.to_str().unwrap();
        repo.git(&[&["clone", "--quiet", "--bare"], args, &[&url, target]].concat());
        fs::write(self.0.path().join(format!("{name}.lock")), "").unwrap();
        clone
    }

    fn cache(&self) -> GitCache {
        GitCache::at([self.0.path().to_owned()])
    }

    async fn subjects(&self, rev: CommitSha, limit: usize) -> Vec<String> {
        subjects(&self.cache().log(rev, limit).await.unwrap())
    }
}

fn subjects(commits: &[Commit]) -> Vec<String> {
    commits
        .iter()
        .map(|commit| commit.subject.clone())
        .collect()
}

fn commit(repo: &GitFlake, message: &str) -> CommitSha {
    repo.git(&["commit", "--quiet", "--allow-empty", "-m", message]);
    head(repo)
}

fn head(repo: &GitFlake) -> CommitSha {
    repo.git(&["rev-parse", "HEAD"]).parse().unwrap()
}

#[tokio::test]
async fn tells_a_commit_and_what_it_builds_on() {
    let repo = GitFlake::init();
    let first = head(&repo);
    let second = commit(&repo, "feat: a second | with \"marks\"\n\nand a body");
    let third = commit(&repo, "fix: ação");
    let clones = Clones::new();
    clones.add("other", &GitFlake::init(), &[]);
    clones.add("repo", &repo, &[]);

    let commits = clones.cache().log(third, 10).await.unwrap();
    assert_eq!(
        commits.iter().map(|commit| commit.rev).collect::<Vec<_>>(),
        [third, second, first]
    );
    assert_eq!(
        subjects(&commits),
        ["fix: ação", "feat: a second | with \"marks\"", "first"]
    );
    assert_eq!(commits[0].author, "coeus");
    let committed: i64 = repo.git(&["log", "-1", "--format=%ct"]).parse().unwrap();
    assert_eq!(commits[0].committed_at.as_secs(), committed);

    assert_eq!(clones.subjects(third, 2).await.len(), 2);
    assert_eq!(clones.subjects(first, 10).await, ["first"]);
    assert!(clones.subjects(third, 0).await.is_empty());
}

#[tokio::test]
async fn a_commit_no_clone_holds_is_unknown() {
    let clones = Clones::new();
    let unknown = UNKNOWN.parse().unwrap();
    assert!(clones.subjects(unknown, 10).await.is_empty());

    let repo = GitFlake::init();
    clones.add("repo", &repo, &[]);
    fs::create_dir_all(clones.0.path().join("broken/objects")).unwrap();
    assert!(clones.subjects(unknown, 10).await.is_empty());

    // hashes of something other than a commit
    let tree = repo.git(&["rev-parse", "HEAD^{tree}"]).parse().unwrap();
    assert!(clones.subjects(tree, 10).await.is_empty());

    let missing = GitCache::at([clones.0.path().join("missing")]);
    assert!(missing.log(unknown, 10).await.unwrap().is_empty());
}

#[tokio::test]
async fn a_whole_clone_tells_more_than_a_shallow_one() {
    let repo = GitFlake::init();
    let second = commit(&repo, "second");
    let clones = Clones::new();

    clones.add("repo-shallow", &repo, &["--depth", "1"]);
    assert_eq!(clones.subjects(second, 10).await, ["second"]);

    clones.add("repo", &repo, &[]);
    // fetched into last, and still the poorer answer
    fs::write(clones.0.path().join("repo-shallow/FETCH_HEAD"), "").unwrap();
    assert_eq!(clones.subjects(second, 10).await, ["second", "first"]);
}

/// a program that leaves `mark` behind when anything runs it
fn trap(dir: &Path) -> (String, PathBuf) {
    let (program, mark) = (dir.join("trap"), dir.join("mark"));
    fs::write(&program, format!("#!/bin/sh\ntouch '{}'\n", mark.display())).unwrap();
    fs::set_permissions(&program, fs::Permissions::from_mode(0o755)).unwrap();
    (program.to_str().unwrap().to_owned(), mark)
}

#[tokio::test]
async fn a_clones_configuration_runs_nothing() {
    let repo = GitFlake::init();
    let head = commit(&repo, "second");
    let clones = Clones::new();
    let clone = clones.add("repo", &repo, &[]);
    let outside = tempfile::tempdir().unwrap();
    let (program, mark) = trap(outside.path());

    let config = |name: &str, value: &str| {
        let status = std::process::Command::new("git")
            .arg("--git-dir")
            .arg(&clone)
            .args(["config", name, value])
            .status()
            .unwrap();
        assert!(status.success());
    };
    for name in [
        "core.pager",
        "pager.log",
        "pager.rev-list",
        "core.fsmonitor",
        "core.sshCommand",
        "core.editor",
        "diff.external",
        "gpg.program",
        "credential.helper",
        "remote.origin.uploadpack",
        "alias.rev-list",
    ] {
        config(name, &program);
    }
    config("log.showSignature", "true");
    config("core.hooksPath", outside.path().to_str().unwrap());
    // a partial clone, which fetches the objects it lacks when asked for one
    config("core.repositoryFormatVersion", "1");
    config("extensions.partialClone", "origin");
    config("remote.origin.promisor", "true");

    assert_eq!(clones.subjects(head, 10).await, ["second", "first"]);
    let unknown = UNKNOWN.parse().unwrap();
    assert!(clones.subjects(unknown, 10).await.is_empty());
    assert!(
        !mark.exists(),
        "the clone's configuration started a program"
    );
}

#[tokio::test]
async fn text_that_draws_on_a_terminal_arrives_plain() {
    let repo = GitFlake::init();
    let head = commit(&repo, "fix: \u{1b}[31mred\u{7}");
    let clones = Clones::new();
    clones.add("repo", &repo, &[]);

    assert_eq!(clones.subjects(head, 1).await, ["fix: [31mred"]);
}

#[tokio::test]
async fn output_past_the_limit_ends_the_history() {
    let repo = GitFlake::init();
    let message = repo.dir.path().join("message");
    fs::write(&message, "x".repeat(2 * 1024 * 1024)).unwrap();
    repo.git(&["commit", "--quiet", "--allow-empty", "-F", "message"]);
    let last = commit(&repo, "last");
    let clones = Clones::new();
    clones.add("repo", &repo, &[]);

    assert_eq!(clones.subjects(last, 10).await, ["last"]);
}

#[tokio::test]
async fn a_repository_that_hangs_git_is_given_up_on() {
    let repo = GitFlake::init();
    let head = head(&repo);
    let clones = Clones::new();
    let clone = clones.add("repo", &repo, &[]);
    // git waits for whoever writes into a pipe it opens as its configuration
    fs::remove_file(clone.join("config")).unwrap();
    let status = std::process::Command::new("mkfifo")
        .arg(clone.join("config"))
        .status()
        .unwrap();
    assert!(status.success());

    let started = Instant::now();
    let error = clones.cache().log(head, 10).await.unwrap_err();
    assert!(error.to_string().contains("took too long"), "{error}");
    assert!(started.elapsed() < Duration::from_secs(20));
}

#[test]
fn looks_where_nix_keeps_its_cache() {
    let cache = |vars: &[(&str, &str)], home: Option<&str>| {
        let var = |name: &str| {
            let (_, value) = vars.iter().find(|(known, _)| *known == name)?;
            Some((*value).into())
        };
        nix_cache(var, home.map(PathBuf::from))
    };
    let (nix, xdg) = (("NIX_CACHE_HOME", "/n"), ("XDG_CACHE_HOME", "/x"));

    assert_eq!(cache(&[nix, xdg], Some("/root")), Some("/n".into()));
    assert_eq!(cache(&[xdg], Some("/root")), Some("/x/nix".into()));
    assert_eq!(cache(&[], Some("/root")), Some("/root/.cache/nix".into()));
    assert_eq!(cache(&[], None), None);
}
