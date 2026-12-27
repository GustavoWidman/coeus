//! six machines and a rollout, simulated: lab is building job 61 of a
//! deployment whose canary went first, desktop-nixos failed it, laptop-mac
//! sleeps through it and wakes to catch up, and then it all starts over.
//! seeded generators draw every number, so a moment of the timeline is the
//! same however it is reached, and the ones that pace the work are apart
//! from the ones that fill the logs.
//!
//! what people order goes into the lanes the story's jobs run in, so both wait
//! for each other, and into nothing else: a world seeded again knows only the
//! story.

use std::time::Duration;

use super::{
    job::{Job, Part, Plan, SECOND, Work},
    log::Log,
    machine::{FOLLOWED, Machine, RELEASE},
    past::{PAST, STAGGER, order, origin, since, source},
    story::MACHINES,
    vitals,
};
use crate::{
    common::model::{
        Action, Admission, CancelReport, Freeze, FreezeReport, Generation, Hostname, JobId,
        JobState, JobSummary, MachineView, Order, Origin, Outcome, Phase, Pinned, Placement,
        Rejection, Source, Timestamp,
    },
    ui::describe,
    web::view::{CommitView, VitalsView},
};

/// the simulation advances in steps this long, in milliseconds
pub const STEP: i64 = 50;
const MINUTE: f64 = 60_000.0;
const MIB: f64 = 1_048_576.0;
const ALTAR: usize = 0;
const DESKTOP: usize = 1;
const LAB: usize = 2;
const LAPTOP: usize = 3;
const ORACLE_1: usize = 4;
const ORACLE_2: usize = 5;

/// the run that rolls [RELEASE] out
const D1184: &str = "actions · deploy #1184";

/// what job 61 of lab takes, 112 builds and 640 downloads of which are done
/// as the timeline starts
const LAB_61: (Plan, Work) = (
    Plan::new(1.3, 4.1, 38.0, 3.4, 2.8),
    Work {
        builds: 388,
        downloads: 1530,
        bytes: 598.0 * MIB,
        build_rate: 9.5,
        download_rate: 70.0,
        lines: 620,
        pace: 9,
    },
);
const LAB_61_BUILT: u32 = 112;
const LAB_61_DOWNLOADED: u32 = 640;

const LAB_62: (Plan, Work) = (
    Plan::new(0.8, 3.2, 5.5, 2.6, 2.0),
    Work {
        builds: 4,
        downloads: 18,
        bytes: 41.0 * MIB,
        build_rate: 1.2,
        download_rate: 9.0,
        lines: 0,
        pace: 8,
    },
);

const ALTAR_43: (Plan, Work) = (
    Plan::new(1.0, 1.8, 7.0, 2.4, 1.8),
    Work {
        builds: 14,
        downloads: 162,
        bytes: 214.0 * MIB,
        build_rate: 1.6,
        download_rate: 22.0,
        lines: 110,
        pace: 33,
    },
);

const LAPTOP_37: (Plan, Work) = (
    Plan::new(1.4, 2.6, 8.0, 2.8, 2.0),
    Work {
        builds: 9,
        downloads: 248,
        bytes: 391.0 * MIB,
        build_rate: 1.2,
        download_rate: 28.0,
        lines: 90,
        pace: 11,
    },
);

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Verdict {
    Waiting,
    Running,
    Done,
    Failed,
    Unreachable,
    CatchingUp,
    CaughtUp,
}

/// what the `coeus deploy` running the rollout knows
#[derive(Debug)]
struct Rollout {
    source: Source,
    waves: Vec<(Vec<usize>, bool)>,
    wave: usize,
    verdicts: [Verdict; 6],
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Timer {
    StartWave,
    Wake,
    /// a machine that rebooted is back
    Back(usize),
    Restart,
}

#[derive(Debug)]
pub struct World {
    pub base: i64,
    pub now: i64,
    machines: Vec<Machine>,
    timers: Vec<(i64, Timer)>,
    rollout: Rollout,
    /// when the story ended and the fleet would start over
    pub ended: Option<i64>,
}

/// a job, wherever it sits, and its log
pub struct Found<'a> {
    pub summary: JobSummary,
    pub log: &'a Log,
    /// milliseconds the log's stamps are behind the clock
    pub behind: i64,
}

impl World {
    /// the fleet as the story starts at `base`
    pub fn seed(base: i64) -> Self {
        let ago = |minutes: f64| base - (minutes * MINUTE) as i64;
        let machines = (0..MACHINES.len()).map(|host| match host {
            LAPTOP => Machine::seed(host, base, "0.4.0", Some(ago(192.0))),
            _ => Machine::seed(host, base, "0.4.1", None),
        });
        let mut world = Self {
            base,
            now: base,
            machines: machines.collect(),
            timers: Vec::new(),
            rollout: Rollout {
                source: source(&format!("main@{RELEASE}")),
                waves: vec![
                    (vec![ORACLE_1], true),
                    (vec![LAB, ORACLE_2, DESKTOP], false),
                    (vec![ALTAR, LAPTOP], false),
                ],
                wave: 1,
                verdicts: [
                    Verdict::Waiting,
                    Verdict::Failed,
                    Verdict::Running,
                    Verdict::Waiting,
                    Verdict::Done,
                    Verdict::Done,
                ],
            },
            ended: None,
        };
        world.building(ago(4.6) + STAGGER * LAB as i64, ago(4.4), ago(0.7));
        for machine in &mut world.machines {
            machine.measure(base);
        }
        world
    }

    /// lab, three phases into job 61 and building, with job 62 queued
    fn building(&mut self, ordered: i64, started: i64, queued: i64) {
        const BATCHES: u32 = 200;
        let mut job = self.release(LAB, LAB_61);
        job.view.summary.ordered_at = Timestamp(ordered);

        let machine = &self.machines[LAB];
        let mut at = started;
        job.enter(Phase::Preparing, at, machine);
        for phase in [Phase::Preparing, Phase::Fetching, Phase::Evaluating] {
            at += (LAB_61.0.of(phase) * SECOND) as i64;
            job.advance(at, machine);
        }
        for batch in 1..=BATCHES {
            let nix = job.nix.as_mut().expect("nix builds");
            let progress = nix.progress();
            let copied = LAB_61_DOWNLOADED * batch / BATCHES - progress.downloads.done;
            let built = LAB_61_BUILT * batch / BATCHES - progress.builds.done;
            nix.copy(&mut job.log, copied);
            nix.build(&mut job.log, built);
            job.report(at + (self.base - at) * i64::from(batch) / i64::from(BATCHES));
        }
        job.elapsed = (self.base - at) as f64 / SECOND;
        self.admit(LAB, job, false);

        let snapshot = source("snapshot 3f9a1c0");
        let mut next = self.told(LAB, snapshot, origin("gustavo@altar"), LAB_62);
        next.view.summary.ordered_at = Timestamp(queued);
        self.admit(LAB, next, false);
    }

    /// `host`'s job of the rollout, ordered now
    fn release(&mut self, host: usize, takes: (Plan, Work)) -> Job {
        let (source, origin) = (self.rollout.source.clone(), origin(D1184));
        let mut job = self.told(host, source, origin, takes);
        job.part = Part::Rollout;
        job
    }

    /// a switch the story has `host` do, ordered now
    fn told(&mut self, host: usize, source: Source, origin: Origin, takes: (Plan, Work)) -> Job {
        let id = self.machines[host].draw_id();
        let label = match &origin {
            Origin::GitHub { .. } => D1184.to_owned(),
            _ => label(host, id),
        };
        let order = Order {
            id: order(&label),
            source,
            action: Action::Switch,
            options: Default::default(),
            origin,
            now: false,
        };
        Job::new(host, self.summary(id, order), Part::Story, takes)
    }

    /// job `id`, queued now for `order`
    fn summary(&self, id: JobId, order: Order) -> JobSummary {
        JobSummary {
            id,
            order: order.id,
            source: order.source,
            action: order.action,
            origin: order.origin,
            state: JobState::Queued,
            ordered_at: Timestamp(self.now),
            started_at: None,
            finished_at: None,
            toplevel: None,
            attempt: 1,
        }
    }

    /// puts `job` in `host`'s lane, which says what becomes of the others in
    /// it. `now` stops the running one, if it still can be
    fn admit(&mut self, host: usize, job: Job, now: bool) -> Admission {
        let (id, action) = (job.id(), job.summary().action);
        let machine = &mut self.machines[host];
        let phase = machine.running().and_then(Job::phase);
        let admitted = machine.lane.admit(id, action, now, phase);
        machine.live.push(job);
        let superseded = Outcome::Superseded { by: id };
        if let Some(running) = admitted.preempt {
            self.stop(host, running, superseded.clone());
        }
        if let Some(older) = admitted.replaced {
            self.close(host, older, superseded);
        }
        Admission {
            job: id,
            placement: admitted.placement,
        }
    }

    fn stop(&mut self, host: usize, id: JobId, outcome: Outcome) {
        let mut live = self.machines[host].live.iter_mut();
        if let Some(job) = live.find(|job| job.id() == id) {
            job.stop(outcome);
        }
    }

    /// moves the fleet [STEP] milliseconds on
    pub fn step(&mut self) {
        self.now += STEP;
        let seconds = STEP as f64 / SECOND;
        for host in 0..self.machines.len() {
            let machine = &mut self.machines[host];
            if !machine.reachable {
                continue;
            }
            machine.last_seen = self.now;
            let over = |freeze: &mut Freeze| self.now >= freeze.until.0;
            if machine.frozen.take_if(over).is_some() {
                self.catch_up(host);
            }
            let machine = &mut self.machines[host];
            let running = machine.lane.running();
            let Some(mut job) = running.and_then(|id| machine.take(id)) else {
                continue;
            };
            let ended = job.step(self.now, seconds, machine);
            let id = job.id();
            machine.live.push(job);
            if let Some(outcome) = ended {
                self.close(host, id, outcome);
            }
        }

        let mut at = 0;
        while at < self.timers.len() {
            if self.now >= self.timers[at].0 {
                let (_, timer) = self.timers.remove(at);
                self.fire(timer);
            } else {
                at += 1;
            }
        }
        if (self.now - self.base) % vitals::EVERY == 0 {
            for machine in &mut self.machines {
                machine.measure(self.now);
            }
        }
    }

    fn later(&mut self, seconds: f64, timer: Timer) {
        self.timers
            .push((self.now + (seconds * SECOND) as i64, timer));
    }

    /// job `id` of `host` ends as `outcome`, and the one waiting for it, if
    /// it ran, is next
    fn close(&mut self, host: usize, id: JobId, outcome: Outcome) {
        let machine = &mut self.machines[host];
        let Some(job) = machine.take(id) else {
            return;
        };
        let (part, follows) = (job.part, job.summary().origin == Origin::Follow);
        let lands = outcome.is_success();
        machine.close(job, self.now, outcome);
        if let Some(next) = machine.lane.finish(id)
            && let Some(job) = machine.live.iter_mut().find(|job| job.id() == next)
        {
            job.wait = 1.6;
        }
        self.catch_up(host);

        if part != Part::Rollout {
            return;
        }
        self.rollout.verdicts[host] = match (lands, follows) {
            (true, true) => Verdict::CaughtUp,
            (true, false) => Verdict::Done,
            (false, _) => Verdict::Failed,
        };
        match follows {
            true => self.later(14.0, Timer::Restart),
            false => self.check_wave(),
        }
    }

    /// `host` orders what it follows, if it looks and is behind
    fn catch_up(&mut self, host: usize) {
        let Some(source) = self.machines[host].behind(self.now) else {
            return;
        };
        let id = self.machines[host].draw_id();
        let order = Order {
            id: order(&label(host, id)),
            source,
            action: Action::Switch,
            options: Default::default(),
            origin: Origin::Follow,
            now: false,
        };
        self.enqueue(host, id, order);
    }

    /// makes `order` job `id` of `host`
    fn enqueue(&mut self, host: usize, id: JobId, order: Order) -> Admission {
        let plan = Plan::drawn(host, id.0, &order.source, order.action);
        let now = order.now;
        let summary = self.summary(id, order);
        let mut job = Job::new(host, summary, Part::Ordered, (plan, Work::default()));
        job.wait = 0.6;
        self.admit(host, job, now)
    }

    /// takes `order` on `host` as its engine would
    pub fn order(&mut self, host: usize, order: Order) -> Result<Admission, Rejection> {
        let machine = &mut self.machines[host];
        if let Some(job) = machine.history().find(|job| job.order == order.id) {
            return Ok(Admission {
                job: job.id,
                placement: Placement::Duplicate,
            });
        }
        if let Some(freeze) = &machine.frozen {
            return Err(Rejection::Frozen(freeze.clone()));
        }
        let platform = machine.info.platform;
        if !platform.supports(order.action) {
            return Err(Rejection::Unsupported {
                action: order.action,
                platform,
            });
        }
        match order.source {
            Source::Generation(number) if machine.system(number).is_none() => {
                return Err(Rejection::UnknownGeneration(number));
            }
            Source::Snapshot { .. } => return Err(Rejection::UnknownSnapshot),
            _ => {}
        }
        let id = machine.draw_id();
        Ok(self.enqueue(host, id, order))
    }

    /// withdraws job `id` of `host`, or has it stopped if it still can be
    pub fn cancel(&mut self, host: usize, id: JobId) -> CancelReport {
        let machine = &mut self.machines[host];
        if machine.lane.withdraw(id) {
            self.close(host, id, Outcome::Cancelled);
            return CancelReport::Withdrawn(id);
        }
        let Some(running) = machine.running().filter(|job| job.id() == id) else {
            return CancelReport::Nothing;
        };
        if running.phase().is_some_and(|phase| !phase.is_cancellable()) {
            return CancelReport::TooLate(id);
        }
        self.stop(host, id, Outcome::Cancelled);
        CancelReport::Stopping(id)
    }

    /// has `host` look up the ref it follows, and catch up if it is behind
    pub fn look_up(&mut self, host: usize) -> Pinned {
        let latest = self.machines[host].look_up();
        self.catch_up(host);
        latest
    }

    /// reboots `host`, unless it is frozen or a job is changing it
    pub fn reboot(&mut self, host: usize) -> Result<(), String> {
        /// seconds a machine is gone
        const AWAY: f64 = 20.0;
        let machine = &mut self.machines[host];
        if let Some(freeze) = &machine.frozen {
            return Err(describe::freeze(freeze, Timestamp(self.now)));
        }
        let phase = machine.running().and_then(Job::phase);
        if phase.is_some_and(|phase| !phase.is_cancellable()) {
            return Err("a job is activating, reboot after it finishes".into());
        }
        machine.go_down(self.now);
        self.later(AWAY, Timer::Back(host));
        Ok(())
    }

    /// has `host` refuse orders for as long as `lasts`
    pub fn freeze(
        &mut self,
        host: usize,
        by: Origin,
        reason: Option<String>,
        lasts: Duration,
    ) -> FreezeReport {
        self.machines[host].freeze(by, reason, lasts, self.now)
    }

    /// ends the freeze of `host`, which then catches up
    pub fn thaw(&mut self, host: usize) -> Option<Freeze> {
        let lifted = self.machines[host].frozen.take();
        self.catch_up(host);
        lifted
    }

    /// the commit `git_ref` points at, if the flake has it
    pub fn resolve(&self, git_ref: &str) -> Option<Pinned> {
        if git_ref == FOLLOWED {
            return Some(self.machines[0].latest());
        }
        let rev = PAST.flake.tip(git_ref)?;
        Some(Pinned {
            git_ref: git_ref.to_owned(),
            committed_at: Timestamp(self.base + PAST.flake.committed_at(&rev)),
            rev,
        })
    }

    fn check_wave(&mut self) {
        let wave = self.rollout.wave;
        let Some((hosts, ended)) = self.rollout.waves.get(wave) else {
            return;
        };
        let busy = hosts.iter().any(|host| {
            matches!(
                self.rollout.verdicts[*host],
                Verdict::Running | Verdict::Waiting | Verdict::CatchingUp
            )
        });
        if *ended || busy {
            return;
        }
        self.rollout.waves[wave].1 = true;
        if wave + 1 < self.rollout.waves.len() {
            self.rollout.wave += 1;
            self.later(1.8, Timer::StartWave);
        } else {
            self.later(6.0, Timer::Wake);
        }
    }

    fn fire(&mut self, timer: Timer) {
        match timer {
            Timer::StartWave => {
                let hosts = self.rollout.waves[self.rollout.wave].0.clone();
                for host in hosts {
                    let machine = &self.machines[host];
                    if !machine.reachable || machine.frozen.is_some() {
                        self.rollout.verdicts[host] = Verdict::Unreachable;
                        continue;
                    }
                    self.rollout.verdicts[host] = Verdict::Running;
                    let mut job = self.release(host, ALTAR_43);
                    job.wait = 0.6;
                    self.admit(host, job, false);
                }
                self.check_wave();
            }
            Timer::Wake => {
                let machine = &mut self.machines[LAPTOP];
                machine.reachable = true;
                machine.last_seen = self.now;
                self.rollout.verdicts[LAPTOP] = Verdict::CatchingUp;
                let latest = machine.latest().into();
                let mut job = self.told(LAPTOP, latest, Origin::Follow, LAPTOP_37);
                job.part = Part::Rollout;
                job.wait = 1.4;
                self.admit(LAPTOP, job, false);
                self.machines[LAPTOP].measure(self.now);
            }
            Timer::Back(host) => {
                let machine = &mut self.machines[host];
                machine.come_back(self.now);
                machine.measure(self.now);
                self.catch_up(host);
            }
            Timer::Restart => self.ended = Some(self.now),
        }
    }

    pub fn hosts(&self) -> impl Iterator<Item = &Hostname> {
        self.machines.iter().map(|machine| &machine.info.hostname)
    }

    /// whether `host` answers, and when it last did
    pub fn reachable(&self, host: usize) -> (bool, Timestamp) {
        let machine = &self.machines[host];
        (machine.reachable, Timestamp(machine.last_seen))
    }

    /// what `host` last read of itself
    pub fn vitals(&self, host: usize) -> &VitalsView {
        &self.machines[host].vitals
    }

    /// the flake's commits, newest first
    pub fn commits(&self) -> Vec<CommitView> {
        let mut commits = PAST.flake.list();
        for commit in &mut commits {
            commit.committed_at.0 += self.base;
        }
        commits
    }

    /// what `host`'s coeusd reports
    pub fn view(&self, host: usize) -> MachineView {
        self.machines[host].view()
    }

    /// the job `host` runs
    pub fn running(&self, host: usize) -> Option<JobId> {
        self.machines[host].lane.running()
    }

    /// the newest `limit` jobs `host` remembers
    pub fn history(&self, host: usize, limit: usize) -> Vec<JobSummary> {
        self.machines[host].history().take(limit).collect()
    }

    /// `host`'s generations, newest first
    pub fn generations(&self, host: usize) -> Vec<Generation> {
        self.machines[host].generations()
    }

    /// job `id` of `host`, wherever it sits, and its log
    pub fn job(&self, host: usize, id: u64) -> Option<Found<'_>> {
        if let Some(job) = self.machines[host].job(JobId(id)) {
            return Some(Found {
                summary: job.summary().clone(),
                log: &job.log,
                behind: 0,
            });
        }
        let mut before = PAST.machines[host].jobs.iter();
        let job = before.find(|job| job.summary.id.0 == id)?;
        Some(Found {
            summary: since(self.base, &job.summary),
            log: job.log(),
            behind: self.base,
        })
    }
}

/// what names the order of a job its machine told itself, or someone at a
/// terminal did
fn label(host: usize, id: JobId) -> String {
    format!("{} {id}", MACHINES[host].name)
}
