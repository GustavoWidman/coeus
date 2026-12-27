//! fixture mode: the real site over a simulated fleet whose clock can be
//! moved to any moment, so the web app can be built and tested with no fleet
//! at all. the simulation speaks to the aggregator as daemons do, with views
//! and links, and serves job logs as frames, so everything past it is the
//! code the real fleet runs through.

mod build;
mod flake;
mod job;
mod log;
mod machine;
mod nix;
mod packages;
mod past;
mod rng;
mod runner;
mod story;
#[cfg(test)]
mod test;
mod vitals;
mod world;

#[cfg(test)]
pub use flake::commit;

use std::{
    collections::BTreeSet,
    path::PathBuf,
    sync::{Arc, Mutex, OnceLock},
    time::Duration,
};

use axum::{
    Json, Router,
    extract::{Query, State},
    routing::post,
};
use eyre::{Result, eyre};
use serde::{Deserialize, Serialize};
use tokio::sync::{mpsc, watch};

use self::{
    story::MACHINES,
    world::{Found, STEP, World},
};
use super::{
    control::{self, Control},
    fleet::Input,
    jobs::Jobs,
    orders::Orders,
    push::{Push, endpoint_hash},
    session::Sessions,
    signin::Signin,
    site::{Access, Settings, Site},
    source::Source,
    view::{PushView, Viewer},
    whois::{Peer, Policy, Whois},
};
use crate::{
    client::{AttachmentEvent, Declined, FleetEvent, Link, Offline, Unreach},
    common::model::{
        Admission, AttachFrame, CancelReport, Freeze, FreezeReport, Generation, Hostname, JobId,
        JobState, JobSummary, MachineView, Order, Origin, Pinned, Rejection, Timestamp,
    },
    config::Key,
};

/// a simulated fleet
#[derive(Clone, Copy, Debug, PartialEq, Eq, clap::ValueEnum)]
pub enum Scenario {
    /// six machines, a deployment rolling out in waves, a failure, a laptop
    /// asleep that wakes to catch up
    Instrument,
}

/// the moment the timeline starts: 2026-11-17 15:00 UTC
pub const START: i64 = 1_794_927_600_000;

/// the VAPID public key the simulated fleet's notifications come from
pub const PUSH_KEY: &str =
    "BBgqG0VbQAPnBlmSzWD_uRkfTJJ7rNkfZc3HbxlUfhd8DBhqYt_DqIxDFK71gxU01Umj-1CqpRCOP0NQP_4183g";
/// the one subscription in the simulated fleet's list
pub const PUSH_SUBSCRIBED: &str = "https://web.push.apple.com/QGxfixture-iphone";

pub struct Fixture {
    clock: Mutex<Clock>,
    /// one move reaches the aggregator whole before the next starts
    moving: tokio::sync::Mutex<()>,
    /// log readers look again after every move
    moved: watch::Sender<()>,
    inputs: OnceLock<mpsc::Sender<Input>>,
    /// the jobs the site read, of a past that moving the clock back undoes
    jobs: OnceLock<Arc<Jobs>>,
}

struct Clock {
    world: World,
    /// how many times the story started over before the world's
    turn: i64,
    /// how long the story runs before it starts over, in milliseconds
    period: i64,
    /// how many times the world started over, and with it forgot what people
    /// ordered
    era: u64,
    /// where the timeline is, in milliseconds after [START]
    at: f64,
    /// timeline milliseconds per real millisecond; 0 holds the clock
    speed: f64,
    /// what each machine last told the aggregator
    told: Vec<Option<(bool, MachineView)>>,
    /// when each machine's vitals it last told were read
    measured: Vec<Option<Timestamp>>,
    /// whether the aggregator knows any of it yet
    met: bool,
}

/// where the timeline is
#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct Status {
    /// seconds after the timeline starts
    pub t: f64,
    pub speed: f64,
    /// the moment it is in the simulated fleet, in epoch milliseconds
    pub now: i64,
    /// seconds before the story starts over
    pub period: f64,
}

impl Fixture {
    /// how often the clock moves while it runs
    const TICK: Duration = Duration::from_millis(100);

    pub fn new(scenario: Scenario, speed: f64) -> Arc<Self> {
        let Scenario::Instrument = scenario;
        let mut world = World::seed(START);
        let period = loop {
            world.step();
            if let Some(ended) = world.ended {
                break ended - START;
            }
        };

        Arc::new(Self {
            clock: Mutex::new(Clock {
                world: World::seed(START),
                turn: 0,
                period,
                era: 0,
                at: 0.0,
                speed,
                told: vec![None; MACHINES.len()],
                measured: vec![None; MACHINES.len()],
                met: false,
            }),
            moving: tokio::sync::Mutex::new(()),
            moved: watch::Sender::new(()),
            inputs: OnceLock::new(),
            jobs: OnceLock::new(),
        })
    }

    pub fn hosts(&self) -> Vec<Hostname> {
        let machines = MACHINES.iter();
        machines
            .map(|machine| machine.name.parse().unwrap())
            .collect()
    }

    /// what the simulated fleet's `/api/push` answers
    pub fn push() -> PushView {
        PushView {
            key: PUSH_KEY.into(),
            subscribed: vec![endpoint_hash(PUSH_SUBSCRIBED)],
            edit: Some("agenix -e modules/common/coeus/push/subscriptions.age".into()),
        }
    }

    /// who reads the simulated fleet
    pub fn viewer() -> Viewer {
        Viewer {
            login: "gustavo@github".into(),
            device: "iphone".into(),
            expires_at: Timestamp(START + 7 * 24 * 60 * 60 * 1000),
        }
    }

    /// the whole simulated site, served at `origin`: the fleet, its clock,
    /// orders for its machines, and, unless `open`, signing in on the same
    /// address as [Fixture::viewer], with a session key made up for this run
    pub fn site(
        self: &Arc<Self>,
        web_dir: Option<PathBuf>,
        origin: &str,
        open: bool,
    ) -> Result<Router> {
        let viewer = Self::viewer();
        let sessions = Arc::new(Sessions::new(vec![Key::generate()], 7)?);
        let access = match open {
            true => Access::Open(viewer.clone()),
            false => Access::Sessions {
                sessions: sessions.clone(),
                signin: vec![origin.to_owned()],
            },
        };
        let source = Source::Fixture(self.clone());
        let site = Site::start(
            self.hosts(),
            source.clone(),
            Settings {
                web_dir,
                served_by: "lab".parse()?,
                access,
                push: Some(Push::Fixed(Self::push())),
                control: true,
            },
        );
        let _ = self.jobs.set(site.jobs.clone());
        source.feed(site.inputs.clone());

        let router = site.router.merge(self.routes());
        let peer = Peer {
            login: viewer.login.clone(),
            device: viewer.device,
            tagged: false,
            capabilities: BTreeSet::new(),
        };
        if open {
            return Ok(router.merge(control::open(self.clone(), peer)));
        }
        let policy = Policy {
            capability: String::new(),
            logins: vec![viewer.login],
        };
        let signin = Signin {
            sessions: sessions.clone(),
            whois: Whois::Fixed(peer.clone()),
            policy: policy.clone(),
            origin: origin.to_owned(),
        };
        let control = Control {
            sessions,
            whois: Whois::Fixed(peer),
            policy,
            origin: origin.to_owned(),
            orders: Orders::Fixture(self.clone()),
        };
        Ok(router.merge(signin.router()?).merge(control.router()?))
    }

    /// tells the aggregator what every machine says, then runs the clock
    pub fn feed(self: &Arc<Self>, inputs: mpsc::Sender<Input>) {
        if self.inputs.set(inputs).is_err() {
            return;
        }
        let fixture = self.clone();
        tokio::spawn(async move {
            let mut ticks = tokio::time::interval(Self::TICK);
            loop {
                ticks.tick().await;
                fixture
                    .move_to(|clock| clock.at + clock.speed * Self::TICK.as_millis() as f64)
                    .await;
            }
        });
    }

    /// moves the timeline to `t` seconds, or keeps it where it is, and runs
    /// it at `speed` from there, answering once the site shows that moment
    pub async fn seek(&self, t: Option<f64>, speed: f64) -> Status {
        self.move_to(|clock| {
            clock.speed = speed.max(0.0);
            t.map_or(clock.at, |t| t.max(0.0) * 1_000.0)
        })
        .await
    }

    /// moves the timeline to where `to` says, which it decides once the move
    /// before has reached the aggregator
    async fn move_to(&self, to: impl FnOnce(&mut Clock) -> f64) -> Status {
        self.change(|clock| {
            let at = to(clock);
            clock.move_to(at);
            clock.status()
        })
        .await
    }

    /// has `change` do something to the fleet, and answers once the site
    /// shows what came of it
    async fn change<T>(&self, change: impl FnOnce(&mut Clock) -> T) -> T {
        let _moving = self.moving.lock().await;
        let (rewound, inputs, answer) = {
            let mut clock = self.clock.lock().unwrap();
            let era = clock.era;
            let answer = change(&mut clock);
            let rewound = clock.era != era;
            (rewound, clock.tell(rewound), answer)
        };
        if rewound && let Some(jobs) = self.jobs.get() {
            jobs.forget();
        }
        if let Some(sender) = self.inputs.get() {
            let _ = sender.send(Input::Together(inputs)).await;
            // a seek answers once browsers would see the moment it moved to
            let (settled, published) = tokio::sync::oneshot::channel();
            if sender.send(Input::Settled(settled)).await.is_ok() {
                let _ = published.await;
            }
        }
        self.moved.send_replace(());
        answer
    }

    /// has `ask` ask something of `host`, which has to be in reach
    async fn ask<T>(
        &self,
        host: &Hostname,
        ask: impl FnOnce(&mut World, usize) -> Result<T>,
    ) -> Result<T> {
        let at = place(host)?;
        self.change(|clock| {
            clock.reach(at)?;
            ask(&mut clock.world, at)
        })
        .await
    }

    /// places `order` on `host`, now
    pub async fn deploy(
        &self,
        host: &Hostname,
        order: Order,
    ) -> Result<Result<Admission, Rejection>> {
        self.ask(host, |world, at| Ok(world.order(at, order))).await
    }

    pub async fn cancel(&self, host: &Hostname, job: JobId) -> Result<CancelReport> {
        self.ask(host, |world, at| Ok(world.cancel(at, job))).await
    }

    pub async fn catch_up(&self, host: &Hostname) -> Result<Pinned> {
        self.ask(host, |world, at| Ok(world.look_up(at))).await
    }

    pub async fn reboot(&self, host: &Hostname) -> Result<()> {
        self.ask(host, |world, at| {
            world.reboot(at).map_err(|message| {
                let host = host.clone();
                Declined { host, message }.into()
            })
        })
        .await
    }

    pub async fn freeze(
        &self,
        host: &Hostname,
        by: Origin,
        reason: Option<String>,
        lasts: Duration,
    ) -> Result<FreezeReport> {
        self.ask(host, |world, at| Ok(world.freeze(at, by, reason, lasts)))
            .await
    }

    pub async fn thaw(&self, host: &Hostname) -> Result<Option<Freeze>> {
        self.ask(host, |world, at| Ok(world.thaw(at))).await
    }

    /// the commit `git_ref` points at, from the first of `hosts` that can
    /// tell, or why each of them could not
    pub fn pin(
        &self,
        hosts: &[Hostname],
        git_ref: &str,
    ) -> Result<Pinned, Vec<(Hostname, eyre::Report)>> {
        let clock = self.clock.lock().unwrap();
        let resolve = |host: &Hostname| -> Result<Pinned> {
            clock.reach(place(host)?)?;
            clock.world.resolve(git_ref).ok_or_else(|| {
                let message = format!(
                    "cannot resolve {git_ref}: fatal: couldn't find remote ref refs/heads/{git_ref}"
                );
                let host = host.clone();
                Declined { host, message }.into()
            })
        };
        let mut failures = Vec::new();
        for host in hosts {
            match resolve(host) {
                Ok(pinned) => return Ok(pinned),
                Err(error) => failures.push((host.clone(), error)),
            }
        }
        Err(failures)
    }

    /// the job `host` runs
    pub fn running(&self, host: &Hostname) -> Result<Option<JobId>> {
        let at = place(host)?;
        Ok(self.clock.lock().unwrap().world.running(at))
    }

    /// raised whenever the fleet forgot what people ordered
    pub fn era(&self) -> u64 {
        self.clock.lock().unwrap().era
    }

    /// the moment it is in the simulated fleet
    pub fn now(&self) -> Timestamp {
        Timestamp(self.clock.lock().unwrap().world.now)
    }

    /// the newest `limit` jobs `host` remembers, as its daemon answers
    pub fn history(&self, host: &Hostname, limit: u32) -> Result<Vec<JobSummary>> {
        let at = place(host)?;
        let clock = self.clock.lock().unwrap();
        Ok(clock.world.history(at, limit as usize))
    }

    /// `host`'s generations, newest first
    pub fn generations(&self, host: &Hostname) -> Result<Vec<Generation>> {
        let at = place(host)?;
        let clock = self.clock.lock().unwrap();
        Ok(clock.world.generations(at))
    }

    /// job `job`'s log on `host`, which has to be in reach, from offset `from`
    pub fn attach(self: &Arc<Self>, host: &Hostname, job: u64, from: u64) -> Result<Feed> {
        let at = place(host)?;
        let clock = self.clock.lock().unwrap();
        clock.reach(at)?;
        if clock.world.job(at, job).is_none() {
            return Err(eyre!("{host} knows no job {job}"));
        }
        drop(clock);
        Ok(Feed {
            fixture: self.clone(),
            host: at,
            job,
            offset: from as usize,
            started: false,
            ended: false,
            moved: self.moved.subscribe(),
        })
    }

    /// `POST /fixture/seek?[t=<seconds>][&speed=<x>]`: moves the timeline,
    /// or keeps it where it is with no `t`, and holds it there, or runs it at
    /// `speed`
    pub fn routes(self: &Arc<Self>) -> Router {
        #[derive(Deserialize)]
        struct Seek {
            t: Option<f64>,
            #[serde(default)]
            speed: f64,
        }

        async fn seek(
            State(fixture): State<Arc<Fixture>>,
            Query(seek): Query<Seek>,
        ) -> Json<Status> {
            Json(fixture.seek(seek.t, seek.speed).await)
        }

        Router::new()
            .route("/fixture/seek", post(seek))
            .with_state(self.clone())
    }
}

/// `host`'s place in the inventory
fn place(host: &Hostname) -> Result<usize> {
    MACHINES
        .iter()
        .position(|machine| machine.name == host.as_str())
        .ok_or_else(|| eyre!("{host} is not in the fixture"))
}

impl Clock {
    /// the world starts over to get to a moment before the one it is at
    fn move_to(&mut self, at: f64) {
        let target = at as i64;
        let turn = target / self.period;
        let local = (target % self.period) / STEP * STEP;
        let base = START + turn * self.period;
        if turn != self.turn || base + local < self.world.now {
            self.world = World::seed(base);
            self.turn = turn;
            self.era += 1;
        }
        while self.world.now < base + local {
            self.world.step();
        }
        self.at = at;
    }

    /// whether machine `at` answers, or why not
    fn reach(&self, at: usize) -> Result<()> {
        match self.world.reachable(at) {
            (true, _) => Ok(()),
            (false, seen) => Err(Unreach::Offline(Offline {
                last_seen: Some(seen),
            })
            .into()),
        }
    }

    /// what the machines say that they did not say before, or everything
    /// when they first speak and after the world started over: a machine's
    /// past, and the flake's, are known even while the machine sleeps
    fn tell(&mut self, rewound: bool) -> Vec<Input> {
        let rewound = !std::mem::replace(&mut self.met, true) || rewound;
        let now = self.world.now;
        let mut inputs = Vec::new();
        let hosts: Vec<Hostname> = self.world.hosts().cloned().collect();
        if rewound {
            self.told.fill(None);
            self.measured.fill(None);
            let histories = (0..hosts.len()).map(|at| self.world.history(at, usize::MAX));
            inputs.push(Input::Rewound(
                hosts.iter().cloned().zip(histories).collect(),
            ));
            inputs.push(Input::Commits(self.world.commits()));
        }
        for (measured, at) in self.measured.iter_mut().zip(0..) {
            let vitals = self.world.vitals(at);
            if measured.replace(vitals.at) != Some(vitals.at) {
                inputs.push(Input::Vitals(vitals.clone()));
            }
        }
        for (at, host) in hosts.into_iter().enumerate() {
            let (reachable, seen) = self.world.reachable(at);
            let view = self.world.view(at);
            let told = self.told[at].as_ref();
            if told.is_some_and(|(was, told)| *was == reachable && *told == view) {
                continue;
            }
            let came = told.is_none_or(|(was, _)| !was);
            let input = |at: i64, event| Input::Fleet {
                at: Timestamp(at),
                event,
            };
            let link = |link| FleetEvent::Link {
                host: host.clone(),
                link,
            };
            let viewed = FleetEvent::View {
                host: host.clone(),
                view: Box::new(view.clone()),
            };
            match reachable {
                true => {
                    if came {
                        inputs.push(input(now, link(Link::Connected)));
                    }
                    inputs.push(input(now, viewed));
                }
                false => {
                    let asleep = Unreach::Offline(Offline {
                        last_seen: Some(seen),
                    });
                    inputs.push(input(seen.0, viewed));
                    inputs.push(input(seen.0, link(Link::Unreachable(asleep))));
                }
            }
            self.told[at] = Some((reachable, view));
        }
        inputs
    }

    fn status(&self) -> Status {
        Status {
            t: self.at / 1_000.0,
            speed: self.speed,
            now: self.world.now,
            period: self.period as f64 / 1_000.0,
        }
    }
}

/// a job's log as the simulation writes it
pub struct Feed {
    fixture: Arc<Fixture>,
    host: usize,
    job: u64,
    offset: usize,
    started: bool,
    ended: bool,
    moved: watch::Receiver<()>,
}

impl Feed {
    /// frames a batch holds at most
    const BATCH: usize = 256;

    pub async fn next(&mut self) -> Result<Option<AttachmentEvent>> {
        loop {
            if let Some(event) = self.read()? {
                return Ok(Some(event));
            }
            if self.ended || self.moved.changed().await.is_err() {
                return Ok(None);
            }
        }
    }

    /// what the log holds past the offset, if anything
    fn read(&mut self) -> Result<Option<AttachmentEvent>> {
        let clock = self.fixture.clock.lock().unwrap();
        let Found {
            summary,
            log,
            behind,
        } = clock
            .world
            .job(self.host, self.job)
            .ok_or_else(|| eyre!("job {} is gone: the timeline moved back", self.job))?;
        if !self.started {
            self.started = true;
            return Ok(Some(AttachmentEvent::Started(summary)));
        }
        if self.ended {
            return Ok(None);
        }

        let frames = &log.frames;
        if self.offset > frames.len() {
            return Err(eyre!(
                "job {}'s log is shorter: the timeline moved back",
                self.job
            ));
        }
        if self.offset < frames.len() {
            let end = frames.len().min(self.offset + Self::BATCH);
            let mut batch = frames[self.offset..end].to_vec();
            for frame in &mut batch {
                if let AttachFrame::Event(stamped) = frame {
                    stamped.at.0 += behind;
                }
            }
            self.offset = end;
            return Ok(Some(AttachmentEvent::Frames {
                frames: batch,
                end: end as u64,
            }));
        }
        if let JobState::Finished(outcome) = &summary.state {
            self.ended = true;
            return Ok(Some(AttachmentEvent::Ended {
                job: summary.id,
                outcome: outcome.clone(),
            }));
        }
        Ok(None)
    }
}
