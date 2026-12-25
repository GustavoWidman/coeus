//! six machines and a rollout, simulated: lab is building job 61 of a
//! deployment whose canary went first, desktop-nixos failed it, laptop-mac
//! sleeps through it and wakes to catch up, and then it all starts over.
//! seeded generators draw every number, so a moment of the timeline is the
//! same however it is reached, and the ones that pace the work are apart
//! from the ones that fill the logs.

use super::{
    flake::{System, commit},
    log::Log,
    nix::Realise,
    packages::{self, Amount},
    past::{PAST, STAGGER, Shelf, order, origin, source},
    rng::Rng,
    runner,
    story::MACHINES,
    vitals,
};
use crate::{
    common::model::{
        Action, ClosureDiff, DaemonState, FdaStatus, Follow, Generation, HostInfo, Hostname,
        JobEvent, JobId, JobState, JobSummary, JobView, MachineView, Origin, Outcome, Phase,
        Pinned, Platform, Source, Stamped, StorePath, SystemInfo, Timestamp,
    },
    web::view::{CommitView, VitalsView},
};

/// the simulation advances in steps this long, in milliseconds
pub const STEP: i64 = 50;
const SECOND: f64 = 1_000.0;
const MINUTE: f64 = 60_000.0;
const MIB: f64 = 1_048_576.0;
/// a runner records progress this often, in milliseconds
const PROGRESS: i64 = 250;

const ALTAR: usize = 0;
const DESKTOP: usize = 1;
const LAB: usize = 2;
const LAPTOP: usize = 3;
const ORACLE_1: usize = 4;
const ORACLE_2: usize = 5;

const PHASES: [Phase; 6] = [
    Phase::Preparing,
    Phase::Fetching,
    Phase::Evaluating,
    Phase::Building,
    Phase::Activating,
    Phase::Verifying,
];
const BUILDING: usize = 3;
const VERIFYING: usize = 5;

/// the commit the deployment rolls out, and the run that does
const RELEASE: &str = "2cbe6da";
const D1184: &str = "actions · deploy #1184";

/// how much a job builds and downloads, and how fast, per second
#[derive(Clone, Copy, Debug)]
struct Work {
    builds: u32,
    downloads: u32,
    bytes: f64,
    build_rate: f64,
    download_rate: f64,
    /// lines the builders print between them
    lines: usize,
    /// seeds the generator that paces it, and so decides how long it takes
    pace: u32,
}

/// seconds each phase takes; building takes as long as its work
type Plan = [f64; 6];

const fn plan(
    preparing: f64,
    fetching: f64,
    evaluating: f64,
    activating: f64,
    verifying: f64,
) -> Plan {
    [preparing, fetching, evaluating, 0.0, activating, verifying]
}

/// what job 61 of lab takes, 112 builds and 640 downloads of which are done
/// as the timeline starts
const LAB_61: (Plan, Work) = (
    plan(1.3, 4.1, 38.0, 3.4, 2.8),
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
    plan(0.8, 3.2, 5.5, 2.6, 2.0),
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
    plan(1.0, 1.8, 7.0, 2.4, 1.8),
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
    plan(1.4, 2.6, 8.0, 2.8, 2.0),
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

#[derive(Debug)]
struct Job {
    view: JobView,
    host: usize,
    /// seconds a queued job waits before its runner takes it
    wait: f64,
    plan: Plan,
    work: Work,
    /// index into [PHASES] while running
    phase: usize,
    /// seconds spent in the phase
    elapsed: f64,
    /// the system it builds, once evaluation named it, and what it changes
    system: Option<System>,
    diff: ClosureDiff,
    pace: Rng,
    nix: Option<Realise>,
    built: f64,
    downloaded: f64,
    /// part of the rollout
    rollout: bool,
    log: Log,
}

impl Job {
    fn new(host: usize, summary: JobSummary, (plan, work): (Plan, Work)) -> Self {
        Self {
            view: JobView::queued(summary),
            host,
            wait: 1.2,
            plan,
            work,
            phase: 0,
            elapsed: 0.0,
            system: None,
            diff: ClosureDiff::default(),
            pace: Rng::new(work.pace),
            nix: None,
            built: 0.0,
            downloaded: 0.0,
            rollout: false,
            log: Log::default(),
        }
    }

    fn summary(&self) -> &JobSummary {
        &self.view.summary
    }

    /// records what the runner tells, which is all the daemon knows of a job
    fn event(&mut self, at: i64, event: JobEvent) {
        self.view.apply(&Stamped {
            at: Timestamp(at),
            event: event.clone(),
        });
        self.log.event(at, event);
    }

    /// enters `phase` at `at`, coming from the one before it. `base` is the
    /// moment the timeline starts, and `machine` what the job runs on
    fn enter(&mut self, phase: usize, at: i64, base: i64, machine: &Machine) {
        let platform = machine.info.platform;
        let host = MACHINES[self.host].name;
        self.phase = phase;
        self.elapsed = 0.0;
        match PHASES[phase] {
            // a runner prepares from the moment it starts, and does not say so
            Phase::Preparing => {
                let version = &machine.info.version;
                return self.event(at, runner::started(version, 1));
            }
            Phase::Building => {
                let source = &self.view.summary.source;
                let system = PAST.flake.system(self.host, source, at - base);
                self.diff = machine.system.diff(&system);
                let evaluated = JobEvent::Evaluated {
                    drv: system.drv.clone(),
                    toplevel: system.toplevel.clone(),
                };
                self.event(at, evaluated);
                self.system = Some(system);
            }
            Phase::Activating => self.event(at, JobEvent::Diff(self.diff.clone())),
            _ => {}
        }

        self.event(at, JobEvent::Phase(PHASES[phase]));
        match PHASES[phase] {
            Phase::Fetching => {
                let source = &self.view.summary.source;
                let pin = PAST.flake.system(self.host, source, at - base).pin;
                let pin = (pin != machine.system.pin).then_some(pin);
                runner::fetch(&mut self.log, source, pin);
            }
            Phase::Evaluating => runner::evaluate(&mut self.log, host, platform),
            Phase::Building => self.start_work(at, platform),
            Phase::Activating => {
                let generation = machine.generation + 1;
                runner::activate(&mut self.log, platform, &self.diff, generation, None);
            }
            Phase::Preparing | Phase::Verifying => {}
        }
    }

    /// nix says how much there is to build and download
    fn start_work(&mut self, at: i64, platform: Platform) {
        let system = self.system.as_ref().expect("evaluation comes first");
        let mut rng = Rng::of(system.toplevel.as_str());
        let changed = self.diff.changes.iter().filter_map(|change| {
            let version = change.after.first()?;
            Some(format!("{}-{version}", change.name))
        });
        let mut packages: Vec<String> = changed.collect();
        if self.host == LAB && self.rollout {
            packages.extend(REBUILT.map(str::to_owned));
        }
        let packages: Vec<&str> = packages.iter().map(String::as_str).collect();
        let amount = Amount {
            builds: self.work.builds as usize,
            paths: self.work.downloads as usize,
            bytes: self.work.bytes as u64,
            lines: self.work.lines,
        };
        let joined = runner::joined(&system.toplevel, &system.drv);
        let darwin = platform == Platform::Darwin;
        let todo = packages::todo(&mut rng, amount, &packages, joined, darwin);
        self.nix = Some(Realise::start(&mut self.log, todo, rng));
        self.report(at);
    }

    /// records the progress so far, if it moved
    fn report(&mut self, at: i64) {
        if let Some(nix) = &self.nix
            && *nix.progress() != self.view.progress
        {
            let progress = nix.progress().clone();
            self.event(at, JobEvent::Progress(progress));
        }
    }

    /// builds and downloads for `seconds` more, up to `now`, and says
    /// whether that was all
    fn build(&mut self, now: i64, seconds: f64) -> bool {
        let Some(nix) = &mut self.nix else {
            return true;
        };
        let (download, build) = (self.pace.next(), self.pace.next());
        let more = |left: &mut f64| {
            let whole = left.floor();
            *left -= whole;
            whole as u32
        };
        if nix.progress().downloads.done < self.work.downloads {
            self.downloaded += seconds * self.work.download_rate * (0.4 + download * 1.2);
            nix.copy(&mut self.log, more(&mut self.downloaded));
        }
        if nix.progress().builds.done < self.work.builds {
            self.built += seconds * self.work.build_rate * (0.3 + build * 1.4);
            nix.build(&mut self.log, more(&mut self.built));
        }

        let done = nix.is_done();
        if done {
            nix.end(&mut self.log);
        }
        if done || now % PROGRESS == 0 {
            self.report(now);
        }
        done
    }
}

/// what lab builds beside the packages the release changes, because it needs
/// one of them
const REBUILT: [&str; 6] = [
    "nginx-1.26.2",
    "postgresql-17.2",
    "curl-8.11.1",
    "git-2.47.1",
    "gnupg-2.4.7",
    "util-linux-2.40.2",
];

#[derive(Debug)]
struct Machine {
    info: HostInfo,
    reachable: bool,
    last_seen: i64,
    generation: u32,
    /// what it was last deployed, and what it runs
    system: System,
    current: StorePath,
    deployed: Source,
    pending_boot: bool,
    reboot_required: bool,
    paused: bool,
    /// the running job, or the next one while its runner starts
    job: Option<Job>,
    next: Option<Job>,
    /// the jobs it finished since the timeline started, newest first
    done: Vec<Job>,
    /// the generations made since, newest first
    made: Vec<Generation>,
    vitals: VitalsView,
}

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

/// `job` as of a timeline that starts at `base`, instead of at 0
fn since(base: i64, job: &JobSummary) -> JobSummary {
    let moved = |at: Timestamp| Timestamp(at.0 + base);
    JobSummary {
        ordered_at: moved(job.ordered_at),
        started_at: job.started_at.map(moved),
        finished_at: job.finished_at.map(moved),
        ..job.clone()
    }
}

impl World {
    /// the fleet as the story starts at `base`
    pub fn seed(base: i64) -> Self {
        let ago = |minutes: f64| base - (minutes * MINUTE) as i64;
        let machines = PAST.machines.iter().enumerate().map(|(at, shelf)| {
            let machine = &MACHINES[at];
            Machine {
                info: HostInfo {
                    hostname: machine.name.parse().expect("a hostname"),
                    platform: machine.platform,
                    system: machine.system.to_owned(),
                    version: if at == LAPTOP { "0.4.0" } else { "0.4.1" }.to_owned(),
                },
                reachable: at != LAPTOP,
                last_seen: if at == LAPTOP { ago(192.0) } else { base },
                generation: machine.generation,
                system: shelf.system.clone(),
                current: shelf.current.clone(),
                deployed: shelf.deployed.clone(),
                pending_boot: at == ORACLE_2,
                reboot_required: at == ORACLE_1,
                paused: false,
                job: None,
                next: None,
                done: Vec::new(),
                made: Vec::new(),
                vitals: vitals::read(at, base, 0, shelf.booted_at, false),
            }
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
        (0..MACHINES.len()).for_each(|host| world.measure(host));
        world
    }

    /// lab, three phases into job 61 and building, with job 62 queued
    fn building(&mut self, ordered: i64, started: i64, queued: i64) {
        const BATCHES: u32 = 200;
        let mut job = self.release(LAB, 61, LAB_61);
        job.view.summary.ordered_at = Timestamp(ordered);

        let machine = &self.machines[LAB];
        let mut at = started;
        for phase in 0..=BUILDING {
            job.enter(phase, at, self.base, machine);
            at += (job.plan[phase] * SECOND) as i64;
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
        self.machines[LAB].job = Some(job);

        let snapshot = source("snapshot 3f9a1c0");
        let mut next = self.ordered(LAB, 62, snapshot, origin("gustavo@altar"), LAB_62);
        next.view.summary.ordered_at = Timestamp(queued);
        self.machines[LAB].next = Some(next);
    }

    /// `host`'s job of the rollout, ordered now
    fn release(&self, host: usize, id: u64, takes: (Plan, Work)) -> Job {
        let (source, origin) = (self.rollout.source.clone(), origin(D1184));
        let mut job = self.ordered(host, id, source, origin, takes);
        job.rollout = true;
        job
    }

    /// a queued switch, ordered now
    fn ordered(
        &self,
        host: usize,
        id: u64,
        source: Source,
        origin: Origin,
        takes: (Plan, Work),
    ) -> Job {
        let label = match &origin {
            Origin::GitHub { .. } => D1184.to_owned(),
            _ => format!("{} #{id}", MACHINES[host].name),
        };
        let summary = JobSummary {
            id: JobId(id),
            order: order(&label),
            source,
            action: Action::Switch,
            origin,
            state: JobState::Queued,
            ordered_at: Timestamp(self.now),
            started_at: None,
            finished_at: None,
            toplevel: None,
            attempt: 1,
        };
        Job::new(host, summary, takes)
    }

    /// moves the fleet [STEP] milliseconds on
    pub fn step(&mut self) {
        self.now += STEP;
        let seconds = STEP as f64 / SECOND;
        for host in 0..self.machines.len() {
            if self.machines[host].reachable {
                self.machines[host].last_seen = self.now;
            }
            let Some(mut job) = self.machines[host].job.take() else {
                continue;
            };
            let machine = &self.machines[host];
            if job.summary().state == JobState::Queued {
                job.wait -= seconds;
                if job.wait <= 0.0 {
                    job.enter(0, self.now, self.base, machine);
                }
                self.machines[host].job = Some(job);
                continue;
            }

            job.elapsed += seconds;
            let over = match job.phase {
                BUILDING => job.build(self.now, seconds),
                phase => job.elapsed >= job.plan[phase],
            };
            if over && job.phase == VERIFYING {
                self.finish(job);
                continue;
            }
            if over {
                job.enter(job.phase + 1, self.now, self.base, machine);
            }
            self.machines[host].job = Some(job);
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
            (0..self.machines.len()).for_each(|host| self.measure(host));
        }
    }

    /// `host` reads its vitals, or read them last before it went away
    fn measure(&mut self, host: usize) {
        let machine = &mut self.machines[host];
        let mut running = machine.job.iter();
        let busy = running.any(|job| job.phase == BUILDING);
        let at = match machine.reachable {
            true => self.now - self.base,
            false => machine.last_seen - self.base,
        };
        let booted_at = PAST.machines[host].booted_at;
        machine.vitals = vitals::read(host, self.base, at, booted_at, busy);
    }

    fn later(&mut self, seconds: f64, timer: Timer) {
        self.timers
            .push((self.now + (seconds * SECOND) as i64, timer));
    }

    /// a job ends well, and its system is the machine's
    fn finish(&mut self, mut job: Job) {
        let host = job.host;
        job.event(self.now, JobEvent::Finished(Outcome::Succeeded));

        let machine = &mut self.machines[host];
        let system = job.system.clone().expect("what was activated was built");
        machine.generation += 1;
        for generation in &mut machine.made {
            generation.current = false;
        }
        machine.made.insert(
            0,
            Generation {
                number: machine.generation,
                toplevel: system.toplevel.clone(),
                created_at: job.view.phase_started_at.unwrap_or(Timestamp(self.now)),
                current: true,
                booted: false,
            },
        );
        machine.current = system.toplevel.clone();
        machine.system = system;
        machine.deployed = job.summary().source.clone();
        if machine.info.platform == Platform::Darwin {
            machine.info.version = "0.4.1".to_owned();
        }
        machine.paused = matches!(job.summary().source, Source::Snapshot { .. });

        let rollout = job.rollout;
        let follow = job.summary().origin == Origin::Follow;
        machine.done.insert(0, job);
        machine.job = machine.next.take().map(|mut next| {
            next.wait = 1.6;
            next
        });

        if rollout && follow {
            self.rollout.verdicts[host] = Verdict::CaughtUp;
            self.later(14.0, Timer::Restart);
        } else if rollout {
            self.rollout.verdicts[host] = Verdict::Done;
            self.check_wave();
        }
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
                    if !self.machines[host].reachable {
                        self.rollout.verdicts[host] = Verdict::Unreachable;
                        continue;
                    }
                    self.rollout.verdicts[host] = Verdict::Running;
                    let mut job = self.release(host, 43, ALTAR_43);
                    job.wait = 0.6;
                    self.machines[host].job = Some(job);
                }
                self.check_wave();
            }
            Timer::Wake => {
                let machine = &mut self.machines[LAPTOP];
                machine.reachable = true;
                machine.last_seen = self.now;
                self.rollout.verdicts[LAPTOP] = Verdict::CatchingUp;
                let latest = source(&format!("deployed@{RELEASE}"));
                let mut job = self.ordered(LAPTOP, 37, latest, Origin::Follow, LAPTOP_37);
                job.rollout = true;
                job.wait = 1.4;
                self.machines[LAPTOP].job = Some(job);
                self.measure(LAPTOP);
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
        let machine = &self.machines[host];
        let (running, next) = match &machine.job {
            Some(job) if job.summary().state == JobState::Queued => (None, Some(job)),
            job => (job.as_ref(), machine.next.as_ref()),
        };
        let latest = commit(RELEASE);
        MachineView {
            host: machine.info.clone(),
            system: SystemInfo {
                current: Some(machine.current.clone()),
                generation: Some(machine.generation),
                pending_boot: machine.pending_boot,
                reboot_required: machine.reboot_required,
                deployed: Some(machine.deployed.clone()),
                follow: Some(Follow {
                    git_ref: "deployed".to_owned(),
                    latest: Some(Pinned {
                        git_ref: "deployed".to_owned(),
                        committed_at: Timestamp(self.base + PAST.flake.committed_at(&latest)),
                        rev: latest,
                    }),
                    paused: machine.paused,
                }),
                fda: match machine.info.platform {
                    Platform::Darwin => FdaStatus::Granted,
                    Platform::NixOs => FdaStatus::NotApplicable,
                },
                checked_at: Timestamp(self.base),
            },
            daemon: DaemonState::Serving,
            running: running.map(|job| job.view.clone()),
            next: next.map(|job| job.summary().clone()),
            recent: self.finished(host).take(MachineView::RECENT).collect(),
        }
    }

    /// the jobs `host` finished, newest first
    fn finished(&self, host: usize) -> impl Iterator<Item = JobSummary> {
        let done = self.machines[host].done.iter();
        let done = done.map(|job| job.summary().clone());
        let before = PAST.machines[host].jobs.iter();
        done.chain(before.map(|job| since(self.base, &job.summary)))
    }

    /// the newest `limit` jobs `host` remembers
    pub fn history(&self, host: usize, limit: usize) -> Vec<JobSummary> {
        let machine = &self.machines[host];
        let live = machine.next.iter().chain(&machine.job);
        live.map(|job| job.summary().clone())
            .chain(self.finished(host))
            .take(limit)
            .collect()
    }

    /// `host`'s generations, newest first
    pub fn generations(&self, host: usize) -> Vec<Generation> {
        let made = &self.machines[host].made;
        let Shelf { generations, .. } = &PAST.machines[host];
        let before = generations.iter().map(|generation| Generation {
            created_at: Timestamp(generation.created_at.0 + self.base),
            current: generation.current && made.is_empty(),
            ..generation.clone()
        });
        made.iter().cloned().chain(before).collect()
    }

    /// job `id` of `host`, wherever it sits, and its log
    pub fn job(&self, host: usize, id: u64) -> Option<Found<'_>> {
        let machine = &self.machines[host];
        let live = machine.job.iter().chain(&machine.next);
        let mut live = live.chain(&machine.done);
        if let Some(job) = live.find(|job| job.summary().id.0 == id) {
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
