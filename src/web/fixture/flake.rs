//! the simulated fleet's flake: its commits, and the system each machine
//! gets from one of them

use std::collections::{BTreeMap, BTreeSet};

use sha2::{Digest, Sha256};

use super::{
    build::Flaw,
    rng::Rng,
    story::{COMMITS, MACHINES, MISNAMED, NO_MODULE, NO_TESTS},
};
use crate::{
    common::model::{
        ClosureDiff, CommitSha, PackageChange, Platform, Source, StorePath, Timestamp,
    },
    web::view::CommitView,
};

const MIB: f64 = 1_048_576.0;
/// the branch the fleet deploys from
const MAIN: &str = "main";

struct Commit {
    /// milliseconds before the timeline starts, negative
    at: i64,
    rev: CommitSha,
    branch: &'static str,
    subject: &'static str,
    /// the nixpkgs it moves to
    pin: Option<&'static str>,
    changes: Vec<Change>,
    /// it builds the same systems as the commit before
    idle: bool,
}

struct Change {
    machines: Vec<usize>,
    name: &'static str,
    before: Option<&'static str>,
    after: Option<&'static str>,
    mib: f64,
}

/// what a machine runs, or would
#[derive(Clone, Debug)]
pub struct System {
    pub toplevel: StorePath,
    pub drv: StorePath,
    /// the nixpkgs commit it is built from
    pub pin: &'static str,
    /// each package's version, and what its changes added up to in MiB
    packages: BTreeMap<&'static str, (Option<&'static str>, f64)>,
}

pub struct Flake {
    commits: Vec<Commit>,
}

impl Flake {
    pub fn new() -> Self {
        let mut commits: Vec<Commit> = Vec::new();
        for line in COMMITS.lines().filter(|line| !line.is_empty()) {
            let Some(change) = line.strip_prefix("  ") else {
                let fields: Vec<&'static str> = line.split('|').map(str::trim).collect();
                let [when, rev, branch, subject] = fields[..] else {
                    panic!("a commit has four fields: {line}");
                };
                commits.push(Commit {
                    at: moment(when),
                    rev: commit(rev),
                    branch,
                    subject,
                    pin: None,
                    changes: Vec::new(),
                    idle: false,
                });
                continue;
            };
            let commit = commits.last_mut().expect("a change follows its commit");
            if change == "nothing" {
                commit.idle = true;
            } else if let Some(pin) = change.strip_prefix("nixpkgs ") {
                commit.pin = Some(pin);
            } else {
                commit.changes.extend(changes(change));
            }
        }
        Self { commits }
    }

    /// every commit, newest first
    pub fn list(&self) -> Vec<CommitView> {
        let view = |commit: &Commit| CommitView {
            rev: commit.rev.to_string(),
            subject: commit.subject.to_owned(),
            author: match commit.branch {
                MAIN => "Gustavo",
                _ => "github-actions[bot]",
            }
            .to_owned(),
            committed_at: Timestamp(commit.at),
        };
        self.commits.iter().rev().map(view).collect()
    }

    /// when `rev` was committed
    pub fn committed_at(&self, rev: &CommitSha) -> i64 {
        self.find(rev).at
    }

    fn find(&self, rev: &CommitSha) -> &Commit {
        let commits = &mut self.commits.iter();
        commits
            .find(|commit| commit.rev == *rev)
            .unwrap_or_else(|| panic!("{rev} is no commit of the flake"))
    }

    /// whether `source` can be fetched
    pub fn holds(&self, source: &Source) -> bool {
        match source {
            Source::Git { rev, .. } => self.commits.iter().any(|commit| commit.rev == *rev),
            _ => true,
        }
    }

    /// the newest commit of branch `name`
    pub fn tip(&self, name: &str) -> Option<CommitSha> {
        let mut commits = self.commits.iter().rev();
        let tip = commits.find(|commit| commit.branch == name)?;
        Some(tip.rev)
    }

    /// why `system`, which `source` makes, cannot be built
    pub fn flaw(&self, source: &Source, system: &System) -> Option<Flaw> {
        let misnamed = |rev: &CommitSha| MISNAMED.iter().any(|short| commit(short) == *rev);
        let has = |(name, version)| system.version(name) == Some(version);
        match source {
            Source::Git { rev, .. } if misnamed(rev) => Some(Flaw::Input),
            _ if has(NO_TESTS) => Some(Flaw::Tests),
            _ if has(NO_MODULE) => Some(Flaw::Module),
            _ => None,
        }
    }

    /// the system `toplevel` of a generation older than any commit
    pub fn older(&self, host: usize, toplevel: StorePath) -> System {
        System {
            drv: format!("{toplevel}.drv").parse().expect("a store path"),
            toplevel,
            pin: "ce01daf",
            packages: self.first(host),
        }
    }

    /// the system `source` makes of machine `host`, a working tree being
    /// what was committed by `at` with a change of its own
    pub fn system(&self, host: usize, source: &Source, at: i64) -> System {
        let (until, branch, own) = match source {
            Source::Git { rev, .. } => {
                let commit = self.find(rev);
                (commit.at, (commit.branch != MAIN).then_some(commit), None)
            }
            Source::Snapshot { label, .. } => (at, None, Some(label.as_str())),
            Source::Generation(_) => panic!("a generation is built already"),
        };
        let main = self
            .commits
            .iter()
            .filter(|commit| commit.branch == MAIN && commit.at <= until);
        let commits: Vec<&Commit> = main.chain(branch).collect();

        let mut packages = self.first(host);
        for change in commits.iter().flat_map(|commit| &commit.changes) {
            if change.machines.contains(&host)
                && let Some((version, mib)) = packages.get_mut(change.name)
                && *version != change.after
            {
                *version = change.after;
                *mib += change.mib;
            }
        }
        let pin = commits.iter().rev().find_map(|commit| commit.pin);
        let pin = pin.expect("the first commit pins nixpkgs");
        let built = commits.iter().rev().find(|commit| !commit.idle);
        let built = built
            .map(|commit| commit.rev.to_string())
            .unwrap_or_default();

        let machine = &MACHINES[host];
        let mut rng = Rng::of(&format!("{} {built} {}", machine.name, own.unwrap_or("")));
        let name = match machine.platform {
            Platform::NixOs => format!("nixos-system-{}", machine.name),
            Platform::Darwin => "darwin-system".to_owned(),
        };
        let mut path = |suffix: &str| {
            format!("/nix/store/{}-{name}-25.11.{pin}{suffix}", rng.hash())
                .parse()
                .expect("a store path")
        };
        System {
            toplevel: path(""),
            drv: path(".drv"),
            pin: pin.split_once('.').map_or(pin, |(_, rev)| rev),
            packages,
        }
    }

    /// the packages `host` had before any commit changed them
    fn first(&self, host: usize) -> BTreeMap<&'static str, (Option<&'static str>, f64)> {
        let mut packages = BTreeMap::new();
        let main = self.commits.iter().filter(|commit| commit.branch == MAIN);
        let branches = self.commits.iter().filter(|commit| commit.branch != MAIN);
        for change in main.chain(branches).flat_map(|commit| &commit.changes) {
            if change.machines.contains(&host) {
                packages.entry(change.name).or_insert((change.before, 0.0));
            }
        }
        packages
    }
}

impl System {
    pub fn version(&self, package: &str) -> Option<&'static str> {
        self.packages.get(package)?.0
    }

    /// whether a machine that booted `other` runs this system's kernel
    pub fn boots_like(&self, other: &Self) -> bool {
        let same = |kernel| self.version(kernel) == other.version(kernel);
        same("linux") && same("linux-zen")
    }

    /// what changes from this system to `other`, by name
    pub fn diff(&self, other: &Self) -> ClosureDiff {
        let names: BTreeSet<&str> = self
            .packages
            .keys()
            .chain(other.packages.keys())
            .copied()
            .collect();
        let of = |system: &Self, name: &str| {
            let known = system.packages.get(name);
            known.copied().unwrap_or((None, 0.0))
        };
        let versions = |version: Option<&str>| version.into_iter().map(str::to_owned).collect();
        let changes = names.into_iter().filter_map(|name| {
            let ((before, from), (after, to)) = (of(self, name), of(other, name));
            (before != after).then(|| PackageChange {
                name: name.to_owned(),
                before: versions(before),
                after: versions(after),
                size_delta: ((to - from) * MIB) as i64,
            })
        });
        ClosureDiff {
            changes: changes.collect(),
        }
    }
}

/// `lab+oracle-1: linux 6.12.8 > 6.12.9 0.4; openssl ...`
fn changes(line: &'static str) -> impl Iterator<Item = Change> {
    let (machines, packages) = line.split_once(": ").expect("machines: packages");
    let named = |machine: &super::story::Machine| match machines {
        "all" => true,
        "mac" => machine.platform == Platform::Darwin,
        "nixos" => machine.platform == Platform::NixOs,
        "servers" => machine.platform == Platform::NixOs && machine.name != "desktop-nixos",
        names => names.split('+').any(|name| name == machine.name),
    };
    let machines: Vec<usize> = (0..MACHINES.len())
        .filter(|at| named(&MACHINES[*at]))
        .collect();
    assert!(!machines.is_empty(), "a change is of some machine: {line}");

    packages.split("; ").map(move |package| {
        let fields: Vec<&'static str> = package.split(' ').collect();
        let [name, before, ">", after, mib] = fields[..] else {
            panic!("package before > after MiB: {package}");
        };
        let version = |version: &'static str| (version != "-").then_some(version);
        Change {
            machines: machines.clone(),
            name,
            before: version(before),
            after: version(after),
            mib: mib.parse().expect("a size in MiB"),
        }
    })
}

/// a commit named by its short hash; the rest is made up, the same each time
pub fn commit(short: &str) -> CommitSha {
    let digest = Sha256::digest(short.as_bytes());
    let rest: String = digest.iter().map(|byte| format!("{byte:02x}")).collect();
    format!("{short}{}", &rest[..40 - short.len()])
        .parse()
        .expect("forty hex digits")
}

/// `11-16 12:01` or `11-17 11:50:48`, in milliseconds after the timeline
/// starts at 12:00 on 11-17
pub fn moment(text: &str) -> i64 {
    let number = |text: &str| text.parse::<i64>().expect("a number");
    let (day, time) = text.split_once(' ').expect("a day and a time");
    let (month, day) = day.split_once('-').expect("month-day");
    let time: Vec<i64> = time.split(':').map(number).collect();
    let seconds = time[0] * 3_600 + time[1] * 60 + time.get(2).copied().unwrap_or(0);
    let days = match number(month) {
        10 => number(day) - 31 - 17,
        11 => number(day) - 17,
        _ => panic!("the story is told of october and november: {text}"),
    };
    (days * 86_400 + seconds - 12 * 3_600) * 1_000
}
