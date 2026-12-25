use std::{
    cmp::Reverse,
    fs,
    path::{Path, PathBuf},
    time::UNIX_EPOCH,
};

use eyre::{Result, eyre};

use crate::common::model::{Generation, Platform, StorePath, Timestamp};

/// what the system profile and `/run` say about the machine right now
#[derive(Clone, Debug, PartialEq, Eq, Default)]
pub struct SystemFacts {
    pub current: Option<StorePath>,
    pub generation: Option<u32>,
    /// the profile points somewhere other than the running system
    pub pending_boot: bool,
    /// when the profile's current generation was made, the best record of
    /// when the machine last switched, whoever did it
    pub switched_at: Option<Timestamp>,
    /// the running system boots a different kernel than the booted one
    pub reboot_required: bool,
}

/// where a machine keeps its systems: the system profile with its numbered
/// generations, and the running and booted systems under `/run`. read through
/// symlinks only, those that name a system inside of a generation included.
#[derive(Clone, Debug)]
pub struct SystemRoot {
    root: PathBuf,
    profiles: PathBuf,
    run: PathBuf,
}

impl Default for SystemRoot {
    fn default() -> Self {
        Self::at(Path::new("/"))
    }
}

impl SystemRoot {
    /// what decides whether a machine needs a reboot to run its current system
    const BOOT_FILES: [&'static str; 3] = ["kernel", "initrd", "kernel-modules"];

    pub fn at(root: &Path) -> Self {
        Self {
            root: root.to_owned(),
            profiles: root.join("nix/var/nix/profiles"),
            run: root.join("run"),
        }
    }

    pub fn profile(&self) -> PathBuf {
        self.profiles.join("system")
    }

    pub fn generation_link(&self, number: u32) -> PathBuf {
        self.profiles.join(format!("system-{number}-link"))
    }

    /// the running system, or the generation it is inside of
    pub fn current(&self) -> Option<StorePath> {
        Some(self.outermost(self.activated()?))
    }

    /// the system the machine booted, or the generation it is inside of,
    /// NixOS only
    pub fn booted(&self) -> Option<StorePath> {
        Some(self.outermost(resolve(&self.run.join("booted-system"))?))
    }

    /// the running system itself, also when it is inside of a generation
    pub fn activated(&self) -> Option<StorePath> {
        resolve(&self.run.join("current-system"))
    }

    /// the system the profile points at, the next boot's default
    pub fn profile_system(&self) -> Option<StorePath> {
        resolve(&self.profile())
    }

    /// the profile's generation number, from its `system-<n>-link` target
    pub fn generation(&self) -> Option<u32> {
        let target = fs::read_link(self.profile()).ok()?;
        generation_number(target.file_name()?.to_str()?)
    }

    pub fn generation_system(&self, number: u32) -> Result<StorePath> {
        resolve(&self.generation_link(number))
            .ok_or_else(|| eyre!("generation {number} of the system profile does not exist"))
    }

    pub fn facts(&self, platform: Platform) -> SystemFacts {
        let current = self.current();
        let profile = self.profile_system();

        SystemFacts {
            pending_boot: profile.is_some() && profile != current,
            reboot_required: platform == Platform::NixOs && self.boots_differently(),
            generation: self.generation(),
            switched_at: self.generation().and_then(|number| self.made_at(number)),
            current,
        }
    }

    fn made_at(&self, number: u32) -> Option<Timestamp> {
        let modified = self
            .generation_link(number)
            .symlink_metadata()
            .ok()?
            .modified()
            .ok()?;
        let millis = modified.duration_since(UNIX_EPOCH).ok()?.as_millis();
        Some(Timestamp(millis as i64))
    }

    /// every generation of the system profile, newest first
    pub fn generations(&self) -> Result<Vec<Generation>> {
        let mut generations: Vec<Generation> = fs::read_dir(&self.profiles)?
            .filter_map(|entry| {
                let entry = entry.ok()?;
                let number = generation_number(entry.file_name().to_str()?)?;
                let toplevel = resolve(&entry.path())?;
                let modified = entry.path().symlink_metadata().ok()?.modified().ok()?;
                let millis = modified.duration_since(UNIX_EPOCH).ok()?.as_millis();

                Some(Generation {
                    number,
                    created_at: Timestamp(i64::try_from(millis).ok()?),
                    current: false,
                    booted: false,
                    toplevel,
                })
            })
            .collect();

        generations.sort_unstable_by_key(|generation| Reverse(generation.number));

        let profile = self.generation();
        let current = running(&generations, profile, self.current().as_ref());
        let booted = running(&generations, profile, self.booted().as_ref());
        for generation in &mut generations {
            generation.current = current == Some(generation.number);
            generation.booted = booted == Some(generation.number);
        }

        Ok(generations)
    }

    /// the generation that holds `system` inside of it, the profile's own
    /// before the newest, or else `system` itself
    fn outermost(&self, system: StorePath) -> StorePath {
        let toplevels = self.toplevels();
        if toplevels.contains(&system) {
            return system;
        }

        toplevels
            .into_iter()
            .find(|toplevel| self.contains(toplevel, &system))
            .unwrap_or(system)
    }

    /// the generations' systems, the profile's own first, then newest first
    fn toplevels(&self) -> Vec<StorePath> {
        let profile = self.generation();
        let mut numbers: Vec<u32> = fs::read_dir(&self.profiles)
            .into_iter()
            .flatten()
            .filter_map(|entry| generation_number(entry.ok()?.file_name().to_str()?))
            .collect();
        numbers.sort_unstable_by_key(|&number| (Some(number) != profile, Reverse(number)));

        numbers
            .into_iter()
            .filter_map(|number| resolve(&self.generation_link(number)))
            .collect()
    }

    /// whether `toplevel` links to `system` as one of its specialisations or
    /// as its Epitaph half, what the machine runs on that kernel
    fn contains(&self, toplevel: &StorePath, system: &StorePath) -> bool {
        let toplevel = self.root.join(toplevel.as_str().trim_start_matches('/'));
        let specialisations = fs::read_dir(toplevel.join("specialisation"))
            .into_iter()
            .flatten()
            .filter_map(|entry| Some(entry.ok()?.path()));

        specialisations
            .chain([toplevel.join("epitaph")])
            .any(|link| resolve(&link).as_ref() == Some(system))
    }

    fn boots_differently(&self) -> bool {
        let booted = self.run.join("booted-system");
        let current = self.run.join("current-system");

        booted.exists()
            && Self::BOOT_FILES.iter().any(|file| {
                fs::read_link(booted.join(file)).ok() != fs::read_link(current.join(file)).ok()
            })
    }
}

/// which of `generations`, newest first, runs `system`. deploying a commit
/// again makes a new generation of the same system, so several can hold it:
/// the profile's own generation is the one when it does, or else the newest.
pub(crate) fn running(
    generations: &[Generation],
    profile: Option<u32>,
    system: Option<&StorePath>,
) -> Option<u32> {
    let system = system?;
    let mut holding = generations
        .iter()
        .filter(|generation| generation.toplevel == *system)
        .map(|generation| generation.number);
    let newest = holding.next()?;

    Some(match profile {
        Some(profile) if profile == newest || holding.any(|number| number == profile) => profile,
        _ => newest,
    })
}

/// `system-10-link` is generation 10
fn generation_number(name: &str) -> Option<u32> {
    name.strip_prefix("system-")?
        .strip_suffix("-link")?
        .parse()
        .ok()
}

/// follows a chain of symlinks to the store path it ends in, without reading
/// the store path itself
fn resolve(link: &Path) -> Option<StorePath> {
    let mut path = link.to_owned();

    for _ in 0..8 {
        let target = fs::read_link(&path).ok()?;
        let target = match target.is_absolute() {
            true => target,
            false => path.parent()?.join(target),
        };

        if let Ok(store_path) = target.to_str()?.parse() {
            return Some(store_path);
        }
        path = target;
    }

    None
}
