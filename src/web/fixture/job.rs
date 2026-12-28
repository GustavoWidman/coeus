//! a simulated job on its way through a runner's phases, writing the log a
//! runner writes. the story's jobs and the ones people order are the same
//! thing, but for who said how long they take.

use super::{
    build::{self, Broken},
    flake::System,
    log::Log,
    machine::Machine,
    nix::{Realise, Todo},
    past::PAST,
    rng::Rng,
    runner,
    story::MACHINES,
};
use crate::{
    common::model::{
        Action, ClosureDiff, JobEvent, JobId, JobState, JobSummary, JobView, Outcome, Phase,
        Platform, Source, Stamped, Timestamp,
    },
    runner::is_up_to_date,
};

pub const SECOND: f64 = 1_000.0;
/// a runner records progress this often, in milliseconds
const PROGRESS: i64 = 250;
/// seconds a runner takes to stop once asked
const STOPS: f64 = 1.2;

const PHASES: [Phase; 6] = [
    Phase::Preparing,
    Phase::Fetching,
    Phase::Evaluating,
    Phase::Building,
    Phase::Activating,
    Phase::Verifying,
];

/// how much a job builds and downloads, and how fast, per second
#[derive(Clone, Copy, Debug, Default)]
pub struct Work {
    pub builds: u32,
    pub downloads: u32,
    pub bytes: f64,
    pub build_rate: f64,
    pub download_rate: f64,
    /// lines the builders print between them
    pub lines: usize,
    /// seeds the generator that paces it, and so decides how long it takes
    pub pace: u32,
}

impl Work {
    /// what `diff` takes to build, at the rates that take about `seconds`
    fn within(seconds: f64, rng: &mut Rng, diff: &ClosureDiff, darwin: bool) -> Self {
        let amount = build::amount(rng, diff, darwin, (seconds * 8.0) as usize);
        Self {
            builds: amount.builds as u32,
            downloads: amount.paths as u32,
            bytes: amount.bytes as f64,
            build_rate: amount.builds as f64 / seconds,
            // paths arrive first, while the builds go on
            download_rate: amount.paths as f64 / (seconds * 0.6),
            lines: amount.lines,
            pace: rng.between(0, 1 << 20),
        }
    }
}

/// seconds each phase takes. building takes as long as the job's [Work], or,
/// where that is not given, about what the plan says
#[derive(Clone, Copy, Debug)]
pub struct Plan([f64; 6]);

impl Plan {
    /// a plan whose building takes as long as the work given with it
    pub const fn new(
        preparing: f64,
        fetching: f64,
        evaluating: f64,
        activating: f64,
        verifying: f64,
    ) -> Self {
        Self([preparing, fetching, evaluating, 0.0, activating, verifying])
    }

    /// what job `id` of machine `host` takes when people order it: long
    /// enough to watch, and short enough to wait for
    pub fn drawn(host: usize, id: u64, source: &Source, action: Action) -> Self {
        /// seconds a preview takes before it is over
        const PREVIEW: f64 = 14.5;
        let machine = &MACHINES[host];
        let mut rng = Rng::of(&format!("{} takes {id}", machine.name));
        let mut plan = Self::new(
            rng.within(0.8, 1.3),
            rng.within(1.6, 2.6),
            machine.evaluates * rng.within(0.4, 0.5),
            rng.within(3.0, 4.6),
            rng.within(1.6, 2.4),
        );
        if source.builds() {
            plan.0[Phase::Building as usize] = match action {
                Action::Build => (PREVIEW - plan.0[..3].iter().sum::<f64>()).max(2.0),
                _ => rng.within(13.0, 22.0),
            };
        }
        plan
    }

    pub const fn of(&self, phase: Phase) -> f64 {
        self.0[phase as usize]
    }
}

/// who a job is of
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Part {
    /// the deployment the story is about
    Rollout,
    /// the story, beside that deployment
    Story,
    /// whoever watches it
    Ordered,
}

#[derive(Debug)]
pub struct Job {
    pub view: JobView,
    pub part: Part,
    host: usize,
    /// seconds before a runner takes it, once it is its turn
    pub wait: f64,
    /// the seconds left until its runner stops, and how it ends then
    stopping: Option<(f64, Outcome)>,
    plan: Plan,
    work: Work,
    /// the phase its runner is in
    phase: Phase,
    /// seconds spent in the phase
    pub elapsed: f64,
    /// the system it takes the machine to, once evaluation named it, and
    /// what that changes
    pub system: Option<System>,
    diff: ClosureDiff,
    pace: Rng,
    pub nix: Option<Realise>,
    /// what stops nix, when the system cannot be built
    broken: Option<Broken>,
    built: f64,
    downloaded: f64,
    pub log: Log,
}

impl Job {
    pub fn new(host: usize, summary: JobSummary, part: Part, (plan, work): (Plan, Work)) -> Self {
        Self {
            view: JobView::queued(summary),
            part,
            host,
            wait: 1.2,
            stopping: None,
            plan,
            work,
            phase: Phase::Preparing,
            elapsed: 0.0,
            system: None,
            diff: ClosureDiff::default(),
            pace: Rng::new(work.pace),
            nix: None,
            broken: None,
            built: 0.0,
            downloaded: 0.0,
            log: Log::default(),
        }
    }

    pub fn id(&self) -> JobId {
        self.view.summary.id
    }

    pub fn summary(&self) -> &JobSummary {
        &self.view.summary
    }

    /// the phase it is in, `None` before its runner starts
    pub fn phase(&self) -> Option<Phase> {
        self.summary().state.phase()
    }

    /// records what the runner tells, which is all the daemon knows of a job
    pub fn event(&mut self, at: i64, event: JobEvent) {
        self.view.apply(&Stamped {
            at: Timestamp(at),
            event: event.clone(),
        });
        self.log.event(at, event);
    }

    /// asks its runner to stop, and so end as `outcome`. one asked before
    /// keeps to that
    pub fn stop(&mut self, outcome: Outcome) {
        self.stopping.get_or_insert((STOPS, outcome));
    }

    /// its runner went down with the machine, so another takes the job up
    /// from its start
    pub fn restart(&mut self) {
        if self.phase().is_some() {
            self.wait = 1.6;
            self.nix = None;
            self.broken = None;
            (self.built, self.downloaded) = (0.0, 0.0);
        }
    }

    /// works for `seconds` more, up to `now`, and says how the job ended if
    /// it did
    pub fn step(&mut self, now: i64, seconds: f64, machine: &Machine) -> Option<Outcome> {
        if let Some((left, outcome)) = &mut self.stopping {
            *left -= seconds;
            if *left > 0.0 {
                return None;
            }
            let outcome = outcome.clone();
            if self.phase().is_none() {
                self.enter(Phase::Preparing, now, machine);
            }
            return Some(outcome);
        }
        if self.wait > 0.0 {
            self.wait -= seconds;
            if self.wait <= 0.0 {
                self.enter(Phase::Preparing, now, machine);
            }
            return None;
        }

        self.elapsed += seconds;
        let over = match self.phase {
            Phase::Building => self.build(now, seconds),
            phase => self.elapsed >= self.plan.of(phase),
        };
        match over {
            true => self.advance(now, machine),
            false => None,
        }
    }

    /// leaves its phase at `at` for the next one, or for how it ends
    pub fn advance(&mut self, at: i64, machine: &Machine) -> Option<Outcome> {
        if let Some(outcome) = self.leave(at, machine) {
            return Some(outcome);
        }
        let mut later = PHASES.into_iter().filter(|phase| *phase > self.phase);
        match later.find(|phase| self.goes_through(*phase)) {
            Some(next) => {
                self.enter(next, at, machine);
                None
            }
            None => Some(Outcome::Succeeded),
        }
    }

    fn goes_through(&self, phase: Phase) -> bool {
        let JobSummary { source, action, .. } = self.summary();
        match phase {
            Phase::Preparing => true,
            Phase::Fetching | Phase::Evaluating | Phase::Building => source.builds(),
            Phase::Activating => action.deploys(),
            Phase::Verifying => action.activates(),
        }
    }

    /// enters `phase` at `at`, coming from the one before it
    pub fn enter(&mut self, phase: Phase, at: i64, machine: &Machine) {
        let platform = machine.info.platform;
        self.phase = phase;
        self.elapsed = 0.0;
        if phase == Phase::Preparing {
            // a runner prepares from the moment it starts, and does not say so
            self.wait = 0.0;
            let attempt = match self.phase() {
                Some(_) => self.summary().attempt + 1,
                None => 1,
            };
            return self.event(at, runner::started(&machine.info.version, attempt));
        }

        self.event(at, JobEvent::Phase(phase));
        match phase {
            Phase::Fetching => {
                let source = &self.view.summary.source;
                if !PAST.flake.holds(source) {
                    return runner::misses_commit(&mut self.log, source);
                }
                let pin = PAST.flake.system(self.host, source, at - machine.base).pin;
                let pin = (pin != machine.runs.pin).then_some(pin);
                runner::fetch(&mut self.log, source, pin);
            }
            Phase::Evaluating => {
                runner::evaluate(&mut self.log, MACHINES[self.host].name, platform);
            }
            Phase::Building => self.start_work(at),
            Phase::Activating => {
                let generation = machine.generation + 1;
                runner::activate(&mut self.log, platform, &self.diff, generation, None);
            }
            Phase::Preparing | Phase::Verifying => {}
        }
    }

    /// what the phase it is in came to, and how the job ends if it ends there
    fn leave(&mut self, at: i64, machine: &Machine) -> Option<Outcome> {
        let failed = |job: &Self| Outcome::Failed(job.log.fold().failure(job.phase));
        let builds = self.summary().source.builds();
        match self.phase {
            Phase::Fetching if !PAST.flake.holds(&self.summary().source) => {
                return Some(failed(self));
            }
            Phase::Evaluating => {
                let source = &self.view.summary.source;
                let system = PAST.flake.system(self.host, source, at - machine.base);
                if PAST.flake.flaw(source, &system) == Some(build::Flaw::Input) {
                    let mut rng = Rng::of(system.toplevel.as_str());
                    let platform = machine.info.platform;
                    let name = MACHINES[self.host].name;
                    runner::misses_input(&mut self.log, &mut rng, name, platform);
                    return Some(failed(self));
                }
                return self.evaluated(at, system, machine);
            }
            Phase::Preparing if !builds => {
                let Source::Generation(number) = self.summary().source else {
                    return None;
                };
                let system = machine.system(number);
                let system = system.expect("orders name generations that exist");
                if let Some(outcome) = self.evaluated(at, system.clone(), machine) {
                    return Some(outcome);
                }
            }
            Phase::Building if self.broken.is_some() => return Some(failed(self)),
            Phase::Building => {}
            _ => return None,
        }
        self.event(at, JobEvent::Diff(self.diff.clone()));
        None
    }

    /// the job takes the machine to `system`, unless it is there already
    fn evaluated(&mut self, at: i64, system: System, machine: &Machine) -> Option<Outcome> {
        self.diff = machine.runs.diff(&system);
        let runs = &machine.runs.toplevel;
        let profile = &machine.profile().toplevel;
        let action = self.summary().action;
        let up_to_date = is_up_to_date(action, &system.toplevel, Some(runs), Some(profile));

        let seconds = self.plan.of(Phase::Building);
        if !up_to_date && seconds > 0.0 && system.toplevel != *runs {
            let mut rng = Rng::of(&format!("{} {}", system.toplevel, self.id()));
            let darwin = machine.info.platform == Platform::Darwin;
            self.work = Work::within(seconds, &mut rng, &self.diff, darwin);
            self.pace = Rng::new(self.work.pace);
        }
        if !up_to_date && self.summary().source.builds() {
            let (todo, ..) = self.todo(&system);
            todo.dry_run(&mut self.log);
        }

        let evaluated = JobEvent::Evaluated {
            drv: system.drv.clone(),
            toplevel: system.toplevel.clone(),
        };
        self.event(at, evaluated);
        if up_to_date {
            let note = "the machine already runs this system";
            self.event(at, JobEvent::Note(note.into()));
            return Some(Outcome::UpToDate);
        }
        self.system = Some(system);
        None
    }

    /// what `system` takes, the same each time it is asked, what stops it,
    /// and the generator that goes on from there
    fn todo(&self, system: &System) -> (Todo, Option<Broken>, Rng) {
        let mut rng = Rng::of(system.toplevel.as_str());
        let mut packages = build::packages(&self.diff);
        let machine = &MACHINES[self.host];
        if machine.name == "lab" && self.part == Part::Rollout {
            packages.extend(REBUILT.map(str::to_owned));
        }
        let amount = super::packages::Amount {
            builds: self.work.builds as usize,
            paths: self.work.downloads as usize,
            bytes: self.work.bytes as u64,
            lines: self.work.lines,
        };
        let joined = runner::joined(&system.toplevel, &system.drv);
        let flaw = PAST.flake.flaw(&self.view.summary.source, system);
        let (todo, broken) = build::todo(&mut rng, amount, &packages, joined, machine, flaw);
        (todo, broken, rng)
    }

    /// nix says how much there is to build and download, and starts
    fn start_work(&mut self, at: i64) {
        let system = self.system.as_ref().expect("evaluation comes first");
        let (todo, broken, rng) = self.todo(system);
        self.broken = broken;
        self.nix = Some(Realise::start(&mut self.log, todo, rng));
        self.report(at);
    }

    /// records the progress so far, if it moved
    pub fn report(&mut self, at: i64) {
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

        if let Some(broken) = &self.broken
            && f64::from(nix.progress().builds.done)
                >= f64::from(self.work.builds) * build::BREAKS_AT
        {
            let nix = self.nix.take().expect("nix builds");
            let progress = nix.fail(&mut self.log, &broken.derivation, &broken.needed);
            self.event(now, JobEvent::Progress(progress));
            return true;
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

    /// whether nix builds something
    pub fn is_building(&self) -> bool {
        self.summary().state
            == JobState::Running {
                phase: Phase::Building,
            }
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
