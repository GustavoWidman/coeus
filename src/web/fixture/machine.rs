//! one simulated machine: the systems it holds, the one it runs, and the
//! jobs in its lane. where a job goes, what the machine counts as deployed
//! and when it catches up are the engine's own rules.

use std::{collections::VecDeque, time::Duration};

use super::{
    flake::{System, commit},
    job::{Job, Part},
    past::{PAST, since},
    story::MACHINES,
    vitals,
};
use crate::{
    common::model::{
        DaemonState, FdaStatus, Follow, Freeze, FreezeId, FreezeReport, Generation, HostInfo,
        JobEvent, JobId, JobState, JobSummary, MachineView, Origin, Outcome, Pinned, Platform,
        Source, SystemInfo, Timestamp,
    },
    engine::{SystemFacts, follow, lane::Lane, tries},
    platform::running,
    web::view::VitalsView,
};

/// the ref machines follow, and the commit it points at
pub const FOLLOWED: &str = "deployed";
pub const RELEASE: &str = "2cbe6da";

#[derive(Debug)]
pub struct Machine {
    host: usize,
    /// the moment the timeline starts
    pub base: i64,
    pub info: HostInfo,
    pub reachable: bool,
    pub last_seen: i64,
    pub booted_at: i64,
    /// the generation of its system profile, and the one it booted, which
    /// macOS does not keep
    pub generation: u32,
    booted: Option<u32>,
    pub runs: System,
    reboot_required: bool,
    deployed: Option<Source>,
    paused: bool,
    /// whether it looked up the ref it follows, and so catches up with it
    /// whenever it is idle and behind. the story's machines wait to be told
    looks: bool,
    pub frozen: Option<Freeze>,
    pub lane: Lane,
    /// the jobs its lane holds
    pub live: Vec<Job>,
    /// the jobs it finished since the timeline started, newest first
    pub done: Vec<Job>,
    /// the generations made since, newest first
    made: Vec<(Generation, System)>,
    next_id: JobId,
    pub vitals: VitalsView,
}

impl Machine {
    /// machine `host` as the timeline starts at `base`, last heard from at
    /// `last_seen` unless it is reachable
    pub fn seed(host: usize, base: i64, version: &str, asleep: Option<i64>) -> Self {
        let (machine, shelf) = (&MACHINES[host], &PAST.machines[host]);
        let number = |which: fn(&Generation) -> bool| {
            let mut generations = shelf.generations.iter();
            generations.find(|made| which(made)).map(|made| made.number)
        };
        let current = number(|made| made.current).expect("it runs a generation");
        let booted = number(|made| made.booted);
        let runs = shelf.systems[&current].clone();
        Self {
            host,
            base,
            info: HostInfo {
                hostname: machine.name.parse().expect("a hostname"),
                platform: machine.platform,
                system: machine.system.to_owned(),
                version: version.to_owned(),
            },
            reachable: asleep.is_none(),
            last_seen: asleep.unwrap_or(base),
            booted_at: shelf.booted_at,
            generation: machine.generation,
            booted,
            reboot_required: booted.is_some_and(|booted| !runs.boots_like(&shelf.systems[&booted])),
            runs,
            deployed: Some(shelf.deployed.clone()),
            paused: false,
            looks: false,
            frozen: None,
            lane: Lane::Idle,
            live: Vec::new(),
            done: Vec::new(),
            made: Vec::new(),
            next_id: JobId(machine.job + 1),
            vitals: vitals::read(host, base, 0, shelf.booted_at, false),
        }
    }

    /// the number of its next job
    pub fn draw_id(&mut self) -> JobId {
        let id = self.next_id;
        self.next_id = id.next();
        id
    }

    pub fn job(&self, id: JobId) -> Option<&Job> {
        self.live
            .iter()
            .chain(&self.done)
            .find(|job| job.id() == id)
    }

    /// the job whose turn it is
    pub fn running(&self) -> Option<&Job> {
        self.job(self.lane.running()?)
    }

    /// takes job `id` from those its lane holds
    pub fn take(&mut self, id: JobId) -> Option<Job> {
        let at = self.live.iter().position(|job| job.id() == id)?;
        Some(self.live.swap_remove(at))
    }

    /// job `id` ended as `outcome`
    pub fn close(&mut self, mut job: Job, now: i64, outcome: Outcome) {
        job.event(now, JobEvent::Finished(outcome.clone()));
        let deploys = job.summary().action.deploys();
        if deploys && outcome == Outcome::Succeeded {
            self.land(&job, now);
        }
        self.done.insert(0, job);
        if deploys && matches!(outcome, Outcome::Succeeded | Outcome::UpToDate) {
            self.take_stock();
        }
    }

    /// the machine is where `job` took it
    fn land(&mut self, job: &Job, now: i64) {
        let JobSummary { source, action, .. } = job.summary();
        let system = job.system.clone().expect("what was activated was built");
        if action.sets_profile() {
            self.generation = match source {
                Source::Generation(number) => *number,
                _ => {
                    let made_at = job.view.phase_started_at.unwrap_or(Timestamp(now));
                    self.generation_of(&system, made_at)
                }
            };
        }
        if action.activates() {
            self.run(system);
            // the story does not dwell on the kernels it brings
            if job.part == Part::Ordered {
                let booted = self.booted.and_then(|booted| self.system(booted));
                self.reboot_required = booted.is_some_and(|booted| !self.runs.boots_like(booted));
            }
        }
    }

    fn run(&mut self, system: System) {
        if let Some(version) = system.version("coeusd") {
            self.info.version = version.to_owned();
        }
        self.runs = system;
    }

    /// the generation that holds `system`: nix makes none when the newest
    /// one already does
    fn generation_of(&mut self, system: &System, created_at: Timestamp) -> u32 {
        let newest = match self.made.first() {
            Some((newest, _)) => newest.number,
            None => MACHINES[self.host].generation,
        };
        let held = self.system(newest);
        if held.is_some_and(|held| held.toplevel == system.toplevel) {
            return newest;
        }
        let generation = Generation {
            number: newest + 1,
            toplevel: system.toplevel.clone(),
            created_at,
            current: false,
            booted: false,
        };
        self.made.insert(0, (generation, system.clone()));
        newest + 1
    }

    /// the system of generation `number`, if there is one
    pub fn system(&self, number: u32) -> Option<&System> {
        let made = self.made.iter().find(|(made, _)| made.number == number);
        made.map(|(_, system)| system)
            .or_else(|| PAST.machines[self.host].systems.get(&number))
    }

    /// what it boots next
    pub fn profile(&self) -> &System {
        self.system(self.generation).expect("a profile's system")
    }

    /// goes down at `now`
    pub fn go_down(&mut self, now: i64) {
        self.reachable = false;
        self.last_seen = now;
    }

    /// comes back at `now`, booted into its profile
    pub fn come_back(&mut self, now: i64) {
        self.reachable = true;
        self.last_seen = now;
        self.booted_at = now - self.base;
        self.run(self.profile().clone());
        if self.info.platform == Platform::NixOs {
            self.booted = Some(self.generation);
        }
        self.reboot_required = false;
        if let Some(id) = self.lane.running()
            && let Some(job) = self.live.iter_mut().find(|job| job.id() == id)
        {
            job.restart();
        }
        self.take_stock();
    }

    /// reads its vitals, or read them last before it went away
    pub fn measure(&mut self, now: i64) {
        let busy = self.running().is_some_and(Job::is_building);
        let at = match self.reachable {
            true => now,
            false => self.last_seen,
        };
        self.vitals = vitals::read(self.host, self.base, at - self.base, self.booted_at, busy);
    }

    /// where the ref it follows points
    pub fn latest(&self) -> Pinned {
        let rev = commit(RELEASE);
        Pinned {
            git_ref: FOLLOWED.to_owned(),
            committed_at: Timestamp(self.base + PAST.flake.committed_at(&rev)),
            rev,
        }
    }

    fn facts(&self) -> SystemFacts {
        let mut made = self.made.iter().map(|(made, _)| made.clone());
        let made = made.find(|made| made.number == self.generation);
        let switched_at = made.map(|made| made.created_at).or_else(|| {
            let mut before = PAST.machines[self.host].generations.iter();
            let made = before.find(|made| made.number == self.generation)?;
            Some(Timestamp(made.created_at.0 + self.base))
        });
        SystemFacts {
            current: Some(self.runs.toplevel.clone()),
            generation: Some(self.generation),
            pending_boot: self.runs.toplevel != self.profile().toplevel,
            switched_at,
            reboot_required: self.reboot_required,
        }
    }

    /// tells again what was deployed, and whether that holds off the ref
    fn take_stock(&mut self) {
        let recent = self.recent();
        let facts = self.facts();
        let deployed = follow::deployed(&recent, &facts);
        self.paused = follow::paused(&self.latest(), deployed.as_ref());
        self.deployed = deployed.and_then(|deployed| deployed.source.cloned());
    }

    /// looks up the ref it follows, from now on by itself
    pub fn look_up(&mut self) -> Pinned {
        self.looks = true;
        self.latest()
    }

    /// refuses orders from `now` on, unless it does already. once that ends
    /// it catches up by itself
    pub fn freeze(
        &mut self,
        by: Origin,
        reason: Option<String>,
        lasts: Duration,
        now: i64,
    ) -> FreezeReport {
        if let Some(freeze) = &self.frozen {
            return FreezeReport::Taken(freeze.clone());
        }
        let since = Timestamp(now);
        let freeze = Freeze {
            id: FreezeId(now as u64),
            by,
            reason: reason.filter(|reason| !reason.is_empty()),
            since,
            until: since.after(lasts),
        };
        self.looks = true;
        self.frozen = Some(freeze.clone());
        FreezeReport::Frozen(freeze)
    }

    /// what it deploys now to catch up by itself, if it is behind
    pub fn behind(&self, now: i64) -> Option<Source> {
        let still = self.frozen.is_some() || self.lane != Lane::Idle;
        if !self.looks || !self.reachable || still {
            return None;
        }
        let recent = self.recent();
        let facts = self.facts();
        let deployed = follow::deployed(&recent, &facts);
        let source = follow::behind(&self.latest(), deployed.as_ref())?;
        tries::may_try(&recent, &source, Timestamp(now)).then_some(source)
    }

    /// what its coeusd reports
    pub fn view(&self) -> MachineView {
        let waiting = self.lane.waiting().first().and_then(|id| self.job(id));
        let (running, next) = match (self.running(), waiting) {
            // one alone in the lane waits for its runner
            (Some(job), None) if job.summary().state == JobState::Queued => (None, Some(job)),
            lane => lane,
        };
        let facts = self.facts();
        MachineView {
            host: self.info.clone(),
            system: SystemInfo {
                current: facts.current,
                generation: facts.generation,
                pending_boot: facts.pending_boot,
                reboot_required: facts.reboot_required,
                deployed: self.deployed.clone(),
                follow: Some(Follow {
                    git_ref: FOLLOWED.to_owned(),
                    latest: Some(self.latest()),
                    paused: self.paused,
                }),
                fda: match self.info.platform {
                    Platform::Darwin => FdaStatus::Granted,
                    Platform::NixOs => FdaStatus::NotApplicable,
                },
                checked_at: Timestamp(self.base),
            },
            daemon: DaemonState::Serving,
            running: running.map(|job| job.view.clone()),
            next: next.map(|job| job.summary().clone()),
            recent: self.recent().into(),
            frozen: self.frozen.clone(),
        }
    }

    /// the newest jobs it finished, newest first
    fn recent(&self) -> VecDeque<JobSummary> {
        self.finished().take(MachineView::RECENT).collect()
    }

    /// the jobs it finished, newest first
    fn finished(&self) -> impl Iterator<Item = JobSummary> {
        let done = self.done.iter().map(|job| job.summary().clone());
        let before = PAST.machines[self.host].jobs.iter();
        done.chain(before.map(|job| since(self.base, &job.summary)))
    }

    /// every job it remembers, newest first
    pub fn history(&self) -> impl Iterator<Item = JobSummary> {
        let mut live: Vec<JobSummary> = self.live.iter().map(|job| job.summary().clone()).collect();
        live.sort_unstable_by_key(|job| std::cmp::Reverse(job.id));
        live.into_iter().chain(self.finished())
    }

    /// its generations, newest first
    pub fn generations(&self) -> Vec<Generation> {
        let before = PAST.machines[self.host].generations.iter();
        let before = before.map(|generation| Generation {
            created_at: Timestamp(generation.created_at.0 + self.base),
            ..generation.clone()
        });
        let made = self.made.iter().map(|(made, _)| made.clone());
        let mut generations: Vec<Generation> = made.chain(before).collect();
        let runs = Some(&self.runs.toplevel);
        let current = running(&generations, Some(self.generation), runs);
        for generation in &mut generations {
            generation.current = current == Some(generation.number);
            generation.booted = self.booted == Some(generation.number);
        }
        generations
    }
}
