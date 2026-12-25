//! the weeks before the timeline starts, told from the [story](super::story):
//! every machine's finished jobs with their logs, and the generations they
//! left. times count from the moment the timeline starts, so they are
//! negative.

use std::sync::{LazyLock, OnceLock};

use sha2::{Digest, Sha256};

use super::{
    flake::{Flake, System, commit, moment},
    log::Log,
    nix::{Derivation, Realise},
    packages::{self, Amount, failed_tests, unknown_kernel},
    rng::Rng,
    runner,
    story::{MACHINES, ORDERS},
};
use crate::{
    common::model::{
        Action, AttachFrame, ClosureDiff, Failure, Generation, JobEvent, JobId, JobState,
        JobSummary, OrderId, Origin, Outcome, Phase, Platform, Progress, Source, StorePath,
        Timestamp,
    },
    nix::LogFold,
};

const SECOND: f64 = 1_000.0;
/// a deploy orders its next wave this long after the last one ended
const PAUSE: i64 = 18_000;
/// the machines of a wave are ordered this far apart
pub const STAGGER: i64 = 120;
/// generations from before any job a machine remembers
const OLDER: u32 = 3;

pub struct Past {
    pub flake: Flake,
    /// in inventory order
    pub machines: Vec<Shelf>,
}

/// what one machine did
pub struct Shelf {
    /// the jobs it finished, newest first
    pub jobs: Vec<Ran>,
    /// newest first
    pub generations: Vec<Generation>,
    pub system: System,
    /// what it runs, which is not `system` until a boot
    pub current: StorePath,
    pub deployed: Source,
    pub booted_at: i64,
}

/// a job that ended before the timeline starts
pub struct Ran {
    pub summary: JobSummary,
    host: usize,
    ending: Ending,
    /// what the machine ran, and what it was to run
    diff: ClosureDiff,
    drv: Option<StorePath>,
    pin: Option<&'static str>,
    /// the system a failed activation goes back to, and its generation when
    /// the job moved the profile
    back: (String, Option<u32>),
    log: OnceLock<Log>,
}

/// how a job of the story ends
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Ending {
    Succeeded,
    UpToDate,
    Cancelled,
    Interrupted,
    Superseded,
    /// evaluation, the build of a package, or a unit fails
    NoInput,
    NoTests,
    NoKernel,
    NoGreeter,
    NoDaemon,
}

impl Ending {
    fn named(text: &str) -> Self {
        match text {
            "" => Self::Succeeded,
            "up to date" => Self::UpToDate,
            "cancelled" => Self::Cancelled,
            "interrupted" => Self::Interrupted,
            "superseded" => Self::Superseded,
            "failed coeus" => Self::NoInput,
            "failed pgspecial" => Self::NoTests,
            "failed zfs" => Self::NoKernel,
            "rolled back greetd" => Self::NoGreeter,
            "rolled back coeusd" => Self::NoDaemon,
            _ => panic!("no job ends like {text}"),
        }
    }
}

/// a job as an order names it
struct Item {
    host: usize,
    seconds: i64,
    boot: bool,
    ending: Ending,
    started: Option<i64>,
}

impl Item {
    /// `oracle-2 71 boot failed zfs @11:56:37`
    fn parse(text: &str, day: &str) -> Self {
        let (text, started) = match text.split_once(" @") {
            Some((text, time)) => (text, Some(moment(&format!("{day} {time}")))),
            None => (text, None),
        };
        let (name, rest) = text.split_once(' ').expect("a machine and its seconds");
        let (seconds, rest) = rest.split_once(' ').unwrap_or((rest, ""));
        let (boot, ending) = match rest.strip_prefix("boot") {
            Some(ending) => (true, ending.trim_start()),
            None => (false, rest),
        };
        Self {
            host: place(name),
            seconds: seconds.parse().expect("seconds"),
            boot,
            ending: Ending::named(ending),
            started,
        }
    }
}

/// a machine on its way through the story
struct Walk {
    jobs: Vec<Ran>,
    system: System,
    deployed: Source,
    /// the systems of its generations and when each was made, oldest first
    made: Vec<(System, i64)>,
    /// which of them is the profile's, after what it was before
    at: Vec<usize>,
    /// each of them the profile came to, and when
    profile: Vec<(usize, i64)>,
    /// when its last job ended
    free: i64,
}

/// the one past every simulated fleet has
pub static PAST: LazyLock<Past> = LazyLock::new(Past::new);

impl Past {
    fn new() -> Self {
        let flake = Flake::new();
        let mut walks: Vec<Walk> = (0..MACHINES.len())
            .map(|at| Walk::new(&flake, at))
            .collect();
        for line in ORDERS.lines().filter(|line| !line.is_empty()) {
            place_order(&flake, &mut walks, line);
        }
        let machines = walks
            .into_iter()
            .enumerate()
            .map(|(at, walk)| walk.shelve(at))
            .collect();
        Self { flake, machines }
    }
}

/// orders one line of [ORDERS], wave after wave
fn place_order(flake: &Flake, walks: &mut [Walk], line: &'static str) {
    let fields: Vec<&'static str> = line.split('|').map(str::trim).collect();
    let [when, action, source, origin, machines] = fields[..] else {
        panic!("an order has five fields: {line}");
    };
    let action = match action {
        "switch" => Action::Switch,
        "boot" => Action::Boot,
        "test" => Action::Test,
        "build" => Action::Build,
        _ => panic!("no action {action}"),
    };
    let day = when.split_once(' ').expect("a day and a time").0;
    let mut ordered = moment(when);
    for (wave, items) in machines.split(" > ").enumerate() {
        let mut ended = ordered;
        for item in items.split(", ") {
            let item = Item::parse(item, day);
            let at = match wave {
                0 => ordered,
                _ => ordered + STAGGER * item.host as i64,
            };
            let action = if item.boot { Action::Boot } else { action };
            let walk = &mut walks[item.host];
            walk.run(flake, &item, at, action, source, origin);
            ended = ended.max(walk.free);
        }
        ordered = ended + PAUSE;
    }
}

impl Walk {
    fn new(flake: &Flake, host: usize) -> Self {
        let source = source("main@9f41d7c");
        let first = flake.system(host, &source, i64::MIN);
        Self {
            jobs: Vec::new(),
            system: first,
            deployed: source,
            made: Vec::new(),
            at: Vec::new(),
            profile: Vec::new(),
            free: i64::MIN,
        }
    }

    /// runs a job ordered at `ordered`, as soon as the one before it ended
    fn run(
        &mut self,
        flake: &Flake,
        item: &Item,
        ordered: i64,
        action: Action,
        named: &'static str,
        placed: &'static str,
    ) {
        let host = item.host;
        // the order that takes the place of a job still waiting
        if let Some(waits) = self.jobs.last_mut()
            && waits.ending == Ending::Superseded
        {
            waits.summary.finished_at.get_or_insert(Timestamp(ordered));
        }
        let mut rng = Rng::of(&format!("{} {ordered}", MACHINES[host].name));
        let started = item.started.unwrap_or_else(|| {
            let ready = ordered + rng.within(2_200.0, 5_200.0) as i64;
            ready.max(self.free.saturating_add(1_600))
        });
        let finished = started + item.seconds * 1_000;

        let back = named == "back";
        let earlier = self.at.len().checked_sub(2).map(|at| self.at[at]);
        let source = match earlier.filter(|_| back) {
            // numbered once the machine's last generation is
            Some(earlier) => Source::Generation(earlier as u32),
            None => source(named),
        };
        let system = match earlier.filter(|_| back) {
            Some(earlier) => self.made[earlier].0.clone(),
            None => flake.system(host, &source, ordered),
        };
        let evaluated = !matches!(item.ending, Ending::Superseded | Ending::NoInput);
        let waited = item.ending == Ending::Superseded;
        let (diff, pin) = (self.system.diff(&system), system.pin);

        self.jobs.push(Ran {
            summary: JobSummary {
                id: JobId(0),
                order: OrderId(0),
                source: source.clone(),
                action,
                origin: origin(placed),
                // until the walk is over and the log can be written
                state: JobState::Queued,
                ordered_at: Timestamp(ordered),
                started_at: (!waited).then_some(Timestamp(started)),
                finished_at: (!waited).then_some(Timestamp(finished)),
                toplevel: evaluated.then(|| system.toplevel.clone()),
                attempt: 1,
            },
            host,
            ending: item.ending,
            diff,
            drv: evaluated.then(|| system.drv.clone()),
            pin: (pin != self.system.pin).then_some(pin),
            back: (
                self.system.toplevel.name().to_owned(),
                // numbered with the source, once the last generation is
                self.at
                    .last()
                    .filter(|_| action.sets_profile())
                    .map(|at| *at as u32),
            ),
            log: OnceLock::new(),
        });
        if waited {
            return;
        }
        self.free = finished;

        let made = match item.ending {
            Ending::Succeeded | Ending::NoGreeter => action.sets_profile() && !back,
            _ => false,
        };
        if made {
            self.made.push((system.clone(), finished - 6_000));
        }
        if item.ending != Ending::Succeeded || action == Action::Build {
            return;
        }
        self.system = system;
        if action.sets_profile() {
            self.deployed = source;
            match back {
                true => _ = self.at.pop(),
                false => self.at.push(self.made.len() - 1),
            }
            let at = self.at.last().expect("a machine has a generation");
            self.profile.push((*at, finished));
        }
    }

    /// numbers the jobs and generations back from the machine's last ones
    fn shelve(mut self, host: usize) -> Shelf {
        let machine = &MACHINES[host];
        let first = machine.generation + 1 - self.made.len() as u32;
        let known = self.jobs.len() as u64;
        assert!(machine.job >= known, "{} ran {known} jobs", machine.name);
        for (at, job) in self.jobs.iter_mut().enumerate() {
            job.summary.id = JobId(machine.job - known + 1 + at as u64);
            if let Source::Generation(number) = &mut job.summary.source {
                *number += first;
            }
            if let (_, Some(number)) = &mut job.back {
                *number += first;
            }
            job.summary.order = order(&label(&job.summary, host));
        }
        for at in 0..self.jobs.len() {
            let outcome = match self.jobs[at].ending {
                Ending::Superseded => Outcome::Superseded {
                    by: self.jobs[at + 1].summary.id,
                },
                _ => self.jobs[at].outcome(),
            };
            self.jobs[at].summary.state = JobState::Finished(outcome);
        }

        let booted_at = moment(machine.booted);
        let mut profile = self.profile.iter().rev();
        let at_boot = profile.find(|(_, at)| *at < booted_at);
        let at_boot = at_boot.map(|(made, _)| *made);
        // booting is what makes a system that waits for it the running one
        let waits = self
            .jobs
            .last()
            .is_some_and(|job| job.summary.action == Action::Boot);
        let profile = self.at.last().copied();
        let current = match waits {
            true => at_boot,
            false => profile,
        };
        let mut generations: Vec<Generation> = (0..OLDER)
            .map(|back| (first - OLDER + back, i64::from(OLDER - back)))
            .map(|(number, days)| Generation {
                number,
                toplevel: older(host, number),
                created_at: Timestamp(moment("10-18 21:30") - days * 86_400_000),
                current: false,
                booted: false,
            })
            .collect();
        for (at, (system, made)) in self.made.iter().enumerate() {
            generations.push(Generation {
                number: first + at as u32,
                toplevel: system.toplevel.clone(),
                created_at: Timestamp(*made),
                current: current == Some(at),
                // macOS does not keep the system it booted
                booted: machine.platform == Platform::NixOs && at_boot == Some(at),
            });
        }
        generations.reverse();
        self.jobs.reverse();

        let running = current.map(|at| &self.made[at].0.toplevel);
        Shelf {
            current: running.unwrap_or(&self.system.toplevel).clone(),
            jobs: self.jobs,
            generations,
            system: self.system,
            deployed: self.deployed,
            booted_at,
        }
    }
}

/// the system of a generation no job is known to have made
fn older(host: usize, number: u32) -> StorePath {
    let machine = &MACHINES[host];
    let name = match machine.platform {
        Platform::NixOs => format!("nixos-system-{}", machine.name),
        Platform::Darwin => "darwin-system".to_owned(),
    };
    let hash = Rng::of(&format!("{name} {number}")).hash();
    format!("/nix/store/{hash}-{name}-25.05.20260920.ce01daf")
        .parse()
        .expect("a store path")
}

impl Ran {
    /// the job's log, written when someone first reads it
    pub fn log(&self) -> &Log {
        self.log.get_or_init(|| {
            let mut log = self.write();
            if let (JobState::Finished(outcome), Some(finished)) =
                (&self.summary.state, self.summary.finished_at)
            {
                log.event(finished.0, JobEvent::Finished(outcome.clone()));
            }
            log
        })
    }

    /// how the job ended, in the words its runner finds in the log
    fn outcome(&self) -> Outcome {
        match self.ending {
            Ending::Succeeded => Outcome::Succeeded,
            Ending::UpToDate => Outcome::UpToDate,
            Ending::Cancelled => Outcome::Cancelled,
            Ending::Interrupted => Outcome::Interrupted,
            Ending::Superseded => panic!("only the next job tells what took its place"),
            Ending::NoInput => Outcome::Failed(fold(&self.write()).failure(Phase::Evaluating)),
            Ending::NoTests | Ending::NoKernel => {
                Outcome::Failed(fold(&self.write()).failure(Phase::Building))
            }
            Ending::NoGreeter => {
                let mut log = Log::default();
                let platform = MACHINES[self.host].platform;
                runner::activate(&mut log, platform, &self.diff, 0, Some(GREETER));
                Outcome::RolledBack(Failure {
                    phase: Phase::Activating,
                    message: self.refusal(),
                    tail: fold(&log).tail().map(str::to_owned).collect(),
                })
            }
            Ending::NoDaemon => Outcome::RolledBack(Failure::new(Phase::Verifying, UNHEALTHY)),
        }
    }

    /// what a runner says of an activation that failed
    fn refusal(&self) -> String {
        let system = self.summary.toplevel.as_ref();
        let system = system.expect("what is activated was evaluated");
        let program = runner::activator(system, MACHINES[self.host].platform);
        format!("{program} failed with exit status: 4")
    }

    /// everything the runner and what it ran wrote, but for the outcome
    fn write(&self) -> Log {
        let mut log = Log::default();
        let (Some(started), Some(finished)) = (self.summary.started_at, self.summary.finished_at)
        else {
            return log;
        };
        let machine = &MACHINES[self.host];
        let mut rng = Rng::of(&format!("{} job {}", machine.name, self.summary.id));
        let plan = self.plan(&mut rng, (finished.0 - started.0) as f64 / SECOND);
        let mut at = started.0;
        let mut pass = |seconds: f64| {
            at += (seconds * SECOND) as i64;
            at
        };

        log.event(started.0, runner::started(self.version(), 1));
        let mut now = pass(plan.preparing);
        let rollback = matches!(self.summary.source, Source::Generation(_));
        if !rollback {
            log.event(now, JobEvent::Phase(Phase::Fetching));
            runner::fetch(&mut log, &self.summary.source, self.pin);
            now = pass(plan.fetching);
            log.event(now, JobEvent::Phase(Phase::Evaluating));
            runner::evaluate(&mut log, machine.name, machine.platform);
            now = pass(plan.evaluating);
        }
        if self.ending == Ending::NoInput {
            runner::misses_input(&mut log, &mut rng, machine.name, machine.platform);
            return log;
        }
        let (Some(toplevel), Some(drv)) = (&self.summary.toplevel, &self.drv) else {
            return log;
        };
        log.event(
            now,
            JobEvent::Evaluated {
                drv: drv.clone(),
                toplevel: toplevel.clone(),
            },
        );
        if self.ending == Ending::UpToDate {
            log.event(
                now,
                JobEvent::Note("the machine already runs this system".into()),
            );
            return log;
        }

        if !rollback {
            log.event(now, JobEvent::Phase(Phase::Building));
            let built = self.build(&mut log, &mut rng, now, plan.building);
            now = pass(plan.building);
            if !built {
                return log;
            }
        }
        log.event(now, JobEvent::Diff(self.diff.clone()));
        if self.summary.action == Action::Build {
            return log;
        }

        log.event(now, JobEvent::Phase(Phase::Activating));
        let refused = (self.ending == Ending::NoGreeter).then_some(GREETER);
        let generation = self.summary.id.0 as u32;
        runner::activate(&mut log, machine.platform, &self.diff, generation, refused);
        now = pass(plan.activating);
        if refused.is_some() {
            log.event(now, self.going_back(&self.refusal()));
            runner::activate(&mut log, machine.platform, &self.diff, generation, None);
            return log;
        }
        if self.summary.action.activates() {
            log.event(now, JobEvent::Phase(Phase::Verifying));
            now = pass(plan.verifying);
        }
        if self.ending == Ending::NoDaemon {
            log.event(now, self.going_back(UNHEALTHY));
            runner::activate(&mut log, machine.platform, &self.diff, generation, None);
        }
        log
    }

    fn going_back(&self, why: &str) -> JobEvent {
        let to = match &self.back {
            (system, Some(generation)) => format!("generation {generation} ({system})"),
            (system, None) => system.clone(),
        };
        JobEvent::Note(format!("{why}: going back to {to}"))
    }

    fn version(&self) -> &'static str {
        let at = self.summary.ordered_at.0;
        let releases = [
            ("11-17 11:55", "0.4.1"),
            ("11-16 12:10", "0.4.0"),
            ("11-11 20:45", "0.3.6"),
            ("11-05 23:20", "0.3.5"),
            ("10-27 14:10", "0.3.4"),
        ];
        let out = releases.iter().find(|(when, _)| moment(when) <= at);
        out.map_or("0.3.3", |(_, version)| version)
    }

    /// how long each phase took, of the seconds there were
    fn plan(&self, rng: &mut Rng, seconds: f64) -> Plan {
        let machine = &MACHINES[self.host];
        let darwin = machine.platform == Platform::Darwin;
        let mut plan = Plan {
            preparing: rng.within(0.7, 1.5),
            fetching: rng.within(1.6, 3.8),
            evaluating: machine.evaluates * rng.within(0.88, 1.12),
            building: 0.0,
            activating: rng.within(3.2, 6.4) - if darwin { 1.4 } else { 0.0 },
            verifying: rng.within(2.0, 2.6),
        };
        let activates = self.summary.action != Action::Build;
        match self.ending {
            Ending::NoInput | Ending::UpToDate => {
                plan.evaluating = (seconds - plan.preparing - plan.fetching).max(1.0);
                return plan;
            }
            Ending::Succeeded | Ending::NoGreeter if activates => {}
            Ending::NoDaemon => plan.verifying = 60.0,
            _ => (plan.activating, plan.verifying) = (0.0, 0.0),
        }
        if !self.summary.action.activates() {
            plan.verifying = 0.0;
        }
        if matches!(self.summary.source, Source::Generation(_)) {
            plan.activating = seconds - plan.preparing - plan.verifying;
            return plan;
        }
        let around =
            plan.preparing + plan.fetching + plan.evaluating + plan.activating + plan.verifying;
        plan.building = (seconds - around).max(0.5);
        let scale = (seconds / (around + plan.building)).min(1.0);
        for phase in [
            &mut plan.preparing,
            &mut plan.fetching,
            &mut plan.evaluating,
            &mut plan.building,
            &mut plan.activating,
            &mut plan.verifying,
        ] {
            *phase *= scale;
        }
        plan
    }

    /// nix builds the system, for `seconds` from `at`, and says whether it
    /// was built
    fn build(&self, log: &mut Log, rng: &mut Rng, at: i64, seconds: f64) -> bool {
        const STEPS: u32 = 240;
        let (Some(toplevel), Some(drv)) = (&self.summary.toplevel, &self.drv) else {
            return false;
        };
        let machine = &MACHINES[self.host];
        let amount = self.amount(rng, seconds);
        let changed = |change: &crate::common::model::PackageChange| {
            let version = change.after.first()?;
            Some(format!("{}-{version}", change.name))
        };
        let packages: Vec<String> = self.diff.changes.iter().filter_map(changed).collect();
        let mut packages: Vec<&str> = packages.iter().map(String::as_str).collect();
        if packages.is_empty() && amount.lines > 1_000 {
            packages = vec!["linux-6.12.7", "zfs-kernel-2.2.6-6.12.7", "systemd-256.8"];
        }
        let broken = match self.ending {
            Ending::NoTests => Some((
                "python3.12-pgspecial-2.1.3",
                failed_tests(rng, machine.system),
            )),
            Ending::NoKernel => Some((
                "zfs-kernel-2.2.7-6.13",
                unknown_kernel(rng, "linux-zen-6.13"),
            )),
            _ => None,
        };
        packages.retain(|name| {
            broken
                .as_ref()
                .is_none_or(|(broken, _)| !broken.starts_with(name))
        });

        let system = runner::joined(toplevel, drv);
        let darwin = machine.platform == Platform::Darwin;
        let mut todo = packages::todo(rng, amount, &packages, system, darwin);
        let broken = broken.map(|(name, lines)| {
            let broken = Derivation::new(rng, name, lines);
            let between: &[&str] = match self.ending {
                Ending::NoTests => &["python3.12-pgcli-4.1.0", "system-path"],
                _ => &[
                    "linux-zen-6.13-modules",
                    "linux-zen-6.13-modules-shrunk",
                    "initrd-linux-zen-6.13",
                ],
            };
            let system = todo.joining.pop().expect("a system is joined last");
            let named = |name: &&str| Derivation::new(rng, *name, Vec::new());
            let mut needed: Vec<Derivation> = between.iter().map(named).collect();
            needed.push(system);
            todo.joining
                .retain(|part| needed.iter().all(|other| other.name != part.name));
            todo.joining.push(broken.clone());
            todo.joining.extend(needed.iter().cloned());
            (broken, needed)
        });

        let (builds, paths) = (todo.builds() as f64, todo.paths.len() as f64);
        // where the work stood when it ended
        let reached = match self.ending {
            Ending::Succeeded | Ending::NoGreeter | Ending::NoDaemon => 1.0,
            Ending::NoTests | Ending::NoKernel => 0.62,
            _ => 0.45,
        };
        let mut nix = Realise::start(log, todo, Rng::of(toplevel.as_str()));
        let mut told = Progress::default();
        let mut report = |log: &mut Log, at: i64, progress: &Progress| {
            if told != *progress {
                told = progress.clone();
                log.event(at, JobEvent::Progress(told.clone()));
            }
        };
        report(log, at, nix.progress());
        for step in 1..=STEPS {
            let share = f64::from(step) / f64::from(STEPS) * reached;
            // paths arrive in the first half, while the builds go on
            let copied = ((share * 2.0).min(1.0) * paths) as u32;
            let built = (share * builds) as u32;
            let progress = nix.progress();
            let copied = copied.saturating_sub(progress.downloads.done);
            let built = built.saturating_sub(progress.builds.done);
            nix.copy(log, copied);
            nix.build(log, built);
            let passed = seconds * SECOND * f64::from(step) / f64::from(STEPS);
            report(log, at + passed as i64, nix.progress());
        }

        let ended = at + (seconds * SECOND) as i64;
        if let Some((broken, needed)) = broken {
            let progress = nix.fail(log, &broken, &needed);
            report(log, ended, &progress);
            return false;
        }
        if reached < 1.0 {
            return false;
        }
        let progress = nix.finish(log);
        report(log, ended, &progress);
        true
    }

    /// how much a system took to build that was built in `seconds`
    fn amount(&self, rng: &mut Rng, seconds: f64) -> Amount {
        let changed = |names: &[&str]| {
            let mut changes = self.diff.changes.iter();
            changes.any(|change| names.contains(&change.name.as_str()))
        };
        let darwin = MACHINES[self.host].platform == Platform::Darwin;
        // a kernel or a library everything links to moves most of a system
        let whole = changed(&["linux", "linux-zen", "systemd", "openssl"]);
        let some = changed(&["nix", "git", "curl", "python3.12-pgspecial"]);
        let (builds, paths) = match (whole, some, darwin) {
            (true, _, _) => ((190, 420), (700, 1_480)),
            (_, true, true) => ((26, 58), (120, 260)),
            (_, true, false) => ((120, 210), (240, 520)),
            _ => ((7, 34), (0, 22)),
        };
        // a kernel's own build prints a line for each file of it
        let long = seconds > 1_800.0 && self.summary.action != Action::Build;
        let paths = rng.between(paths.0, paths.1) as usize;
        Amount {
            builds: rng.between(builds.0, builds.1) as usize,
            paths,
            bytes: (paths as f64 * rng.within(0.24, 0.52) * 1_048_576.0) as u64,
            lines: match long {
                true => 19_400,
                false => (seconds * 1.6).clamp(14.0, 900.0) as usize,
            },
        }
    }
}

/// what a runner makes of what nix and other programs wrote to `log`
fn fold(log: &Log) -> LogFold {
    let mut fold = LogFold::new();
    for frame in &log.frames {
        if let AttachFrame::Nix(bytes) = frame {
            for line in String::from_utf8_lossy(bytes).lines() {
                fold.feed(line);
            }
        }
    }
    fold
}

const GREETER: &str = "greetd.service";
const UNHEALTHY: &str = "coeusd does not answer 60s after activating";

/// seconds each phase took
struct Plan {
    preparing: f64,
    fetching: f64,
    evaluating: f64,
    building: f64,
    activating: f64,
    verifying: f64,
}

pub fn place(name: &str) -> usize {
    let machine = MACHINES.iter().position(|machine| machine.name == name);
    machine.unwrap_or_else(|| panic!("no machine {name}"))
}

/// what names the order a finished job is of: the run that placed it, the
/// moment a person did, since that can name several machines, or the job
fn label(job: &JobSummary, host: usize) -> String {
    match &job.origin {
        Origin::GitHub {
            workflow,
            run_id,
            attempt,
            ..
        } => match attempt {
            1 => format!("actions · {workflow} #{run_id}"),
            attempt => format!("actions · {workflow} #{run_id}, attempt {attempt}"),
        },
        Origin::User { .. } => format!("{} at {}", job.origin, job.ordered_at.0),
        Origin::Follow => format!("{} {}", MACHINES[host].name, job.id),
    }
}

/// an order named by what placed it
pub fn order(label: &str) -> OrderId {
    let digest = Sha256::digest(label.as_bytes());
    let (id, _) = digest.split_at(8);
    OrderId(u64::from_be_bytes(id.try_into().expect("eight bytes")))
}

/// `main@2cbe6da` or `snapshot 3f9a1c0`
pub fn source(label: &str) -> Source {
    if let Some((git_ref, short)) = label.split_once('@') {
        return Source::Git {
            rev: commit(short),
            git_ref: Some(git_ref.to_owned()),
        };
    }
    let label = label.strip_prefix("snapshot ").expect("a snapshot");
    let digest = Sha256::digest(label.as_bytes());
    let encoded = base64::Engine::encode(&base64::engine::general_purpose::STANDARD, digest);
    Source::Snapshot {
        nar_hash: format!("sha256-{encoded}").parse().expect("an SRI hash"),
        label: label.to_owned(),
    }
}

/// `actions · deploy #1158, attempt 2`, `catch-up` or `gustavo@altar`
pub fn origin(label: &str) -> Origin {
    if let Some(run) = label.strip_prefix("actions · ") {
        let (workflow, run) = run.split_once(" #").expect("workflow #run");
        let (run, attempt) = run.split_once(", attempt ").unwrap_or((run, "1"));
        return Origin::GitHub {
            repository: runner::REPOSITORY.to_owned(),
            workflow: workflow.to_owned(),
            run_id: run.parse().expect("a run number"),
            attempt: attempt.parse().expect("an attempt"),
        };
    }
    if label == "catch-up" {
        return Origin::Follow;
    }
    let (user, host) = label.split_once('@').expect("user@host");
    Origin::User {
        user: user.to_owned(),
        host: host.to_owned(),
    }
}
