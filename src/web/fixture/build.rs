//! what building one of the fleet's systems takes, from what it changes, and
//! what stops the ones that cannot be built

use super::{
    nix::{Derivation, Todo},
    packages::{self, Amount, failed_tests, unknown_kernel},
    rng::Rng,
    story::Machine,
};
use crate::common::model::{ClosureDiff, Phase, Platform};

/// the share of its builds a system that cannot be built gets done
pub const BREAKS_AT: f64 = 0.62;

/// why a system cannot be built
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Flaw {
    /// evaluation misses one of the flake's inputs
    Input,
    /// a python package fails its tests
    Tests,
    /// zfs has no module for the kernel
    Module,
}

impl Flaw {
    /// the phase a job fails in because of it
    pub const fn shows_in(self) -> Phase {
        match self {
            Self::Input => Phase::Evaluating,
            Self::Tests | Self::Module => Phase::Building,
        }
    }
}

/// the build that fails, and what needed it, each needing the one before
#[derive(Debug)]
pub struct Broken {
    pub derivation: Derivation,
    pub needed: Vec<Derivation>,
}

/// the packages `diff` brings, as derivations name them
pub fn packages(diff: &ClosureDiff) -> Vec<String> {
    let brought = diff.changes.iter().filter_map(|change| {
        let version = change.after.first()?;
        Some(format!("{}-{version}", change.name))
    });
    brought.collect()
}

/// how much there is to build and fetch for a system that changes `diff`,
/// whose builders print `lines` lines
pub fn amount(rng: &mut Rng, diff: &ClosureDiff, darwin: bool, lines: usize) -> Amount {
    let changed = |names: &[&str]| {
        let mut changes = diff.changes.iter();
        changes.any(|change| names.contains(&change.name.as_str()))
    };
    // a kernel or a library everything links to moves most of a system
    let whole = changed(&["linux", "linux-zen", "systemd", "openssl"]);
    let some = changed(&["nix", "git", "curl", "python3.12-pgspecial"]);
    let (builds, paths) = match (whole, some, darwin) {
        (true, _, _) => ((190, 420), (700, 1_480)),
        (_, true, true) => ((26, 58), (120, 260)),
        (_, true, false) => ((120, 210), (240, 520)),
        _ => ((7, 34), (0, 22)),
    };
    let paths = rng.between(paths.0, paths.1) as usize;
    Amount {
        builds: rng.between(builds.0, builds.1) as usize,
        paths,
        bytes: (paths as f64 * rng.within(0.24, 0.52) * 1_048_576.0) as u64,
        lines,
    }
}

/// what nix has to do to build `system` for `machine`, and the build that
/// stops it when the system has a `flaw`
pub fn todo(
    rng: &mut Rng,
    amount: Amount,
    packages: &[String],
    system: Derivation,
    machine: &Machine,
    flaw: Option<Flaw>,
) -> (Todo, Option<Broken>) {
    let (name, between, lines): (_, &[&str], _) = match flaw {
        Some(Flaw::Tests) => (
            "python3.12-pgspecial-2.1.3",
            &["python3.12-pgcli-4.1.0", "system-path"],
            failed_tests(rng, machine.system),
        ),
        Some(Flaw::Module) => (
            "zfs-kernel-2.2.7-6.13",
            &[
                "linux-zen-6.13-modules",
                "linux-zen-6.13-modules-shrunk",
                "initrd-linux-zen-6.13",
            ],
            unknown_kernel(rng, "linux-zen-6.13"),
        ),
        Some(Flaw::Input) | None => ("", &[], Vec::new()),
    };
    let breaks = !name.is_empty();
    let packages: Vec<&str> = packages
        .iter()
        .map(String::as_str)
        .filter(|package| !breaks || !name.starts_with(package))
        .collect();
    let darwin = machine.platform == Platform::Darwin;
    let mut todo = packages::todo(rng, amount, &packages, system, darwin);
    if !breaks {
        return (todo, None);
    }

    let derivation = Derivation::new(rng, name, lines);
    let system = todo.joining.pop().expect("a system is joined last");
    let named = |name: &&str| Derivation::new(rng, *name, Vec::new());
    let mut needed: Vec<Derivation> = between.iter().map(named).collect();
    needed.push(system);
    todo.joining
        .retain(|part| needed.iter().all(|other| other.name != part.name));
    todo.joining.push(derivation.clone());
    todo.joining.extend(needed.iter().cloned());
    (todo, Some(Broken { derivation, needed }))
}
