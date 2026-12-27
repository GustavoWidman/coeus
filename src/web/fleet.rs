//! one live copy of the fleet, built from every machine's views by a single
//! task, the aggregator, and read by every browser stream

use std::{
    collections::{BTreeMap, BTreeSet},
    sync::Arc,
    time::Duration,
};

use eyre::Result;
use log::debug;
use tokio::{
    sync::{mpsc, oneshot, watch},
    task::JoinSet,
    time::{Instant, sleep_until},
};

use super::{
    derive,
    history::{Change, Commits, Past, Place, deploys},
    jobs::Jobs,
    source::Source,
    view::{
        CommitView, DeploymentView, JobCard, LinkView, LiveProgress, MachineCard, MachineState,
        OriginView, SourceView, VitalsView,
    },
};
use crate::{
    client::{self, Link},
    common::model::{Hostname, JobSummary, MachineView, Timestamp},
};

/// a value and the seq of its last change
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Versioned<T> {
    pub rev: u64,
    pub value: T,
}

/// the fleet as browsers see it. every entity carries the seq of its last
/// change, so a browser that has seen up to some seq needs only the entities
/// changed since
#[derive(Clone, Debug)]
pub struct FleetState {
    /// drawn when the process starts: seqs mean nothing to another process
    pub epoch: u64,
    /// raised on every change of any entity
    pub seq: u64,
    /// in inventory order
    pub machines: Vec<Versioned<Arc<MachineCard>>>,
    /// `None` once the job whose progress it was ends
    pub progress: BTreeMap<Hostname, Versioned<Option<LiveProgress>>>,
    /// the newest ones, by order; `None` once a deployment is not among them
    pub deployments: BTreeMap<String, Versioned<Option<Arc<DeploymentView>>>>,
    pub vitals: BTreeMap<Hostname, Versioned<VitalsView>>,
    pub commits: Versioned<Arc<Commits>>,
    /// every job known, which no stream carries: older deployments and jobs
    /// are asked for
    pub past: Past,
    /// removals this old are forgotten: a browser that saw no later seq may
    /// have missed one, so it starts over from a snapshot
    pub floor: u64,
}

impl FleetState {
    /// removed deployments remembered, so browsers that saw them can be told
    const TOMBSTONES: usize = 32;

    fn new(hosts: &[Hostname]) -> Self {
        Self {
            epoch: rand::random(),
            seq: hosts.len() as u64,
            machines: hosts
                .iter()
                .zip(1..)
                .map(|(host, rev)| Versioned {
                    rev,
                    value: Arc::new(MachineCard {
                        host: host.clone(),
                        link: LinkView::Connecting,
                        state: None,
                    }),
                })
                .collect(),
            progress: BTreeMap::new(),
            deployments: BTreeMap::new(),
            vitals: BTreeMap::new(),
            commits: Versioned {
                rev: 0,
                value: Arc::default(),
            },
            past: Past::new(hosts.len()),
            floor: 0,
        }
    }

    /// whether a browser that saw everything up to `seq` of `epoch` can be
    /// brought up to date with the changes since alone
    pub fn resumes(&self, epoch: u64, seq: u64) -> bool {
        epoch == self.epoch && (self.floor..=self.seq).contains(&seq)
    }

    /// what deployments are put together from
    pub fn fleet(&self) -> derive::Fleet<'_> {
        derive::Fleet {
            cards: &self.machines,
            past: &self.past,
            commits: &self.commits.value,
        }
    }

    /// the machine's place in the inventory
    pub fn place(&self, host: &Hostname) -> Option<Place> {
        self.machines
            .iter()
            .position(|card| card.value.host == *host)
    }

    fn bump(&mut self) -> u64 {
        self.seq += 1;
        self.seq
    }

    fn forget_tombstones(&mut self) {
        let mut tombstones: Vec<(u64, String)> = self
            .deployments
            .iter()
            .filter(|(_, deployment)| deployment.value.is_none())
            .map(|(order, deployment)| (deployment.rev, order.clone()))
            .collect();
        if tombstones.len() <= Self::TOMBSTONES {
            return;
        }

        tombstones.sort_unstable();
        for (rev, order) in &tombstones[..tombstones.len() - Self::TOMBSTONES] {
            self.deployments.remove(order);
            self.floor = self.floor.max(*rev);
        }
    }
}

/// what the aggregator learns
#[derive(Debug)]
pub enum Input {
    /// what a machine's daemon said, or how reaching it goes, as of `at`
    Fleet {
        at: Timestamp,
        event: client::FleetEvent,
    },
    /// what a machine answered when asked for its past: jobs it finished,
    /// and any that run or wait
    History {
        host: Hostname,
        jobs: Vec<JobSummary>,
    },
    /// the simulated fleet's clock moved back: everything known of the jobs
    /// gives way to what the machines had finished by then
    Rewound(Vec<(Hostname, Vec<JobSummary>)>),
    /// a job's log told something new
    Read,
    Vitals(VitalsView),
    /// every commit known so far, newest first
    Commits(Vec<CommitView>),
    /// what came at once, and is published at once
    Together(Vec<Input>),
    /// answered once everything sent before is published, and every machine
    /// asked for its past has answered
    Settled(oneshot::Sender<()>),
}

/// the only writer of [FleetState]
pub struct Aggregator {
    state: FleetState,
    /// each machine's last view and when it arrived, which is when it was
    /// last seen
    views: Vec<Option<(Timestamp, MachineView)>>,
    /// the latest time any input carried
    now: Timestamp,
    jobs: Arc<Jobs>,
}

/// the newest deployments every browser holds: this many, and up to
/// [MOST_STREAMED] when more were ordered in the last [STREAMED_SPAN]
const STREAMED: usize = 20;
const MOST_STREAMED: usize = 50;
/// three weeks, in milliseconds
const STREAMED_SPAN: i64 = 21 * 24 * 60 * 60 * 1000;

/// a machine's answer to what it did before
type Answer = (Hostname, Result<Vec<JobSummary>>);

impl Aggregator {
    /// a machine that could not tell its past is asked again this much later
    const RETRY: Duration = Duration::from_secs(30);

    pub fn new(hosts: &[Hostname], jobs: Arc<Jobs>) -> Self {
        Self {
            state: FleetState::new(hosts),
            views: vec![None; hosts.len()],
            now: Timestamp(0),
            jobs,
        }
    }

    pub fn state(&self) -> &FleetState {
        &self.state
    }

    /// applies inputs as they come and publishes the state after each batch,
    /// until every sender is gone. what a machine's views leave out of its
    /// past is asked of `source` along the way
    pub async fn run(
        mut self,
        source: Source,
        mut inputs: mpsc::Receiver<Input>,
        published: watch::Sender<Arc<FleetState>>,
    ) {
        let mut asked: JoinSet<Answer> = JoinSet::new();
        let mut asking: BTreeSet<Hostname> = BTreeSet::new();
        let mut failed: BTreeMap<Hostname, Instant> = BTreeMap::new();
        let mut settled: Vec<oneshot::Sender<()>> = Vec::new();

        loop {
            let retry = failed.values().min().copied();
            let mut changed = false;
            tokio::select! {
                first = inputs.recv() => {
                    let Some(first) = first else {
                        return;
                    };
                    let rest = std::iter::from_fn(|| inputs.try_recv().ok());
                    for input in std::iter::once(first).chain(rest) {
                        match input {
                            Input::Settled(reply) => settled.push(reply),
                            input => changed |= self.apply(input),
                        }
                    }
                }
                Some(Ok((host, answer))) = asked.join_next() => {
                    asking.remove(&host);
                    match answer {
                        Ok(jobs) => changed = self.apply(Input::History { host, jobs }),
                        Err(error) => {
                            debug!("{host} does not tell its past: {error:#}");
                            failed.insert(host, Instant::now() + Self::RETRY);
                        }
                    }
                }
                () = sleep_until(retry.unwrap_or_else(Instant::now)), if retry.is_some() => {
                    failed.retain(|_, at| *at > Instant::now());
                }
            }

            if changed {
                published.send_replace(Arc::new(self.state.clone()));
            }
            for (place, limit) in self.state.past.missing() {
                let card = &self.state.machines[place].value;
                if card.link != LinkView::Connected
                    || failed.contains_key(&card.host)
                    || !asking.insert(card.host.clone())
                {
                    continue;
                }
                let (source, host) = (source.clone(), card.host.clone());
                asked.spawn(async move {
                    let answer = source.history(&host, limit).await;
                    (host, answer)
                });
            }
            if asked.is_empty() {
                for reply in settled.drain(..) {
                    let _ = reply.send(());
                }
            }
        }
    }

    /// whether anything changed, in what browsers are sent or can ask for
    pub fn apply(&mut self, input: Input) -> bool {
        let seq = self.state.seq;
        let mut remembered = false;
        match input {
            Input::Fleet { at, event } => {
                self.now = self.now.max(at);
                match event {
                    client::FleetEvent::View { host, view } => self.view(&host, at, *view),
                    client::FleetEvent::Link { host, link } => self.link(&host, at, &link),
                }
            }
            Input::History { host, jobs } => {
                if let Some(place) = self.state.place(&host) {
                    let change = self.state.past.remember(place, cards(&jobs));
                    remembered = change != Change::Nothing;
                    self.refresh(place);
                    self.deployments(&change);
                }
            }
            Input::Rewound(past) => {
                self.rewind(past);
                remembered = true;
            }
            Input::Read => self.read(),
            Input::Vitals(vitals) => self.vitals(vitals),
            Input::Commits(commits) => {
                if self.state.commits.value.list() != commits {
                    let rev = self.state.bump();
                    self.state.commits = Versioned {
                        rev,
                        value: Arc::new(Commits::new(commits)),
                    };
                    self.refresh_all();
                    self.deployments(&Change::Any);
                }
            }
            Input::Together(inputs) => {
                for input in inputs {
                    remembered |= self.apply(input);
                }
            }
            Input::Settled(reply) => {
                let _ = reply.send(());
            }
        }
        remembered || self.state.seq != seq
    }

    /// a view arrives several times a second while a job runs, almost always
    /// with nothing new but the job's numbers
    fn view(&mut self, host: &Hostname, at: Timestamp, view: MachineView) {
        let Some(place) = self.state.place(host) else {
            return;
        };
        self.progress(host, &view);
        let known = self.views[place].replace((at, view));
        let view = &self.views[place].as_ref().expect("just put there").1;
        if known.is_some_and(|(_, known)| only_numbers(&known, view)) {
            return;
        }

        let mut state = derive::state(view, at);
        for job in state.running.iter_mut().chain(&mut state.next) {
            if let Some(facts) = self.jobs.facts(host, job.id) {
                derive::tell(job, &facts);
            }
        }
        let live = state.running.iter().chain(&state.next).cloned().collect();
        let mut change = self.state.past.report(place, live, state.recent.clone());
        if change == Change::Any {
            for job in &state.recent {
                self.learn(place, job.id);
            }
        }
        self.furnish(place, &mut state);

        let card = &self.state.machines[place].value;
        let follows = |state: &MachineState| (state.follow.clone(), state.deployed.clone());
        if card.state.as_ref().map(follows) != Some(follows(&state)) {
            change = Change::Any;
        }
        if !card.state.as_ref().is_some_and(|known| same(known, &state)) {
            self.put(place, state);
        }
        self.deployments(&change);
    }

    /// the running job's numbers
    fn progress(&mut self, host: &Hostname, view: &MachineView) {
        let progress = derive::progress(view);
        let changed = match self.state.progress.get(host) {
            Some(known) => known.value != progress,
            None => progress.is_some(),
        };
        if changed {
            let rev = self.state.bump();
            let progress = Versioned {
                rev,
                value: progress,
            };
            self.state.progress.insert(host.clone(), progress);
        }
    }

    fn link(&mut self, host: &Hostname, at: Timestamp, link: &Link) {
        let Some(place) = self.state.place(host) else {
            return;
        };
        let card = &self.state.machines[place].value;
        let since = match (&card.link, link) {
            (LinkView::Unreachable { since, .. }, Link::Unreachable(_)) => *since,
            _ => at,
        };
        let link = derive::link(link, since);
        if card.link == link {
            return;
        }

        let rev = self.state.bump();
        let card = &mut self.state.machines[place];
        card.rev = rev;
        let value = Arc::make_mut(&mut card.value);
        value.link = link;
        if let (Some(state), Some((seen, _))) = (&mut value.state, &self.views[place]) {
            state.seen_at = *seen;
        }
    }

    fn vitals(&mut self, vitals: VitalsView) {
        let known = self.state.vitals.get(&vitals.host);
        if self.state.place(&vitals.host).is_none()
            || known.is_some_and(|known| known.value == vitals)
        {
            return;
        }
        let rev = self.state.bump();
        let host = vitals.host.clone();
        let vitals = Versioned { rev, value: vitals };
        self.state.vitals.insert(host, vitals);
    }

    /// looks at every job shown for what its log told since
    fn read(&mut self) {
        let mut shown: BTreeSet<(Place, u64)> = BTreeSet::new();
        for (place, card) in self.state.machines.iter().enumerate() {
            let state = card.value.state.iter();
            shown.extend(state.flat_map(jobs).map(|job| (place, job.id)));
        }
        let deployments = self.state.deployments.values();
        for row in deployments
            .filter_map(|deployment| deployment.value.as_ref())
            .flat_map(|deployment| &deployment.rows)
        {
            if let (Some(place), Some(job)) = (self.state.place(&row.host), &row.job) {
                shown.insert((place, job.id));
            }
        }

        let mut told: Vec<Arc<JobCard>> = Vec::new();
        let mut places: BTreeSet<Place> = BTreeSet::new();
        for (place, id) in shown {
            if self.learn(place, id) {
                places.insert(place);
                told.extend(self.state.past.job(place, id).cloned());
            }
        }
        for place in places {
            self.refresh(place);
        }
        self.deployments(&Change::Jobs(told));
    }

    /// takes in what the job's log told, if it was read, and says whether
    /// that is news
    fn learn(&mut self, place: Place, id: u64) -> bool {
        let host = &self.state.machines[place].value.host;
        let facts = self.jobs.facts(host, id);
        facts.is_some_and(|facts| self.state.past.learn(place, id, &facts))
    }

    /// starts the past over. the machines' views follow, and put the cards
    /// and the deployments together again
    fn rewind(&mut self, past: Vec<(Hostname, Vec<JobSummary>)>) {
        let machines = self.state.machines.len();
        self.state.past = Past::new(machines);
        self.views = vec![None; machines];
        self.now = Timestamp(0);
        for (host, jobs) in past {
            if let Some(place) = self.state.place(&host) {
                self.state.past.remember(place, cards(&jobs));
            }
        }
    }

    /// puts the machine's card together again after its past or the commits
    /// changed
    fn refresh(&mut self, place: Place) {
        let Some(mut state) = self.state.machines[place].value.state.clone() else {
            return;
        };
        self.furnish(place, &mut state);
        if self.state.machines[place].value.state.as_ref() != Some(&state) {
            self.put(place, state);
        }
    }

    fn refresh_all(&mut self) {
        for place in 0..self.state.machines.len() {
            self.refresh(place);
        }
    }

    /// adds to a machine what its view alone does not say: what the logs of
    /// its jobs told, its last deploy, however long ago, and how far behind
    /// it is
    fn furnish(&self, place: Place, state: &mut MachineState) {
        let past = &self.state.past;
        let jobs = state.running.iter_mut().chain(&mut state.next);
        for job in jobs.chain(&mut state.recent) {
            if let Some(known) = past.job(place, job.id) {
                job.clone_from(known);
            }
        }
        state.last_deploy = past
            .finished(place)
            .find(|job| deploys(job.action))
            .map(|job| (**job).clone());
        let behind = self.state.fleet().behind(state);
        if let Some(follow) = &mut state.follow {
            follow.behind = behind;
        }
    }

    fn put(&mut self, place: Place, state: MachineState) {
        let rev = self.state.bump();
        let card = &mut self.state.machines[place];
        card.rev = rev;
        Arc::make_mut(&mut card.value).state = Some(state);
    }

    /// derives again the deployments `change` can have touched, and stamps
    /// the ones that differ
    fn deployments(&mut self, change: &Change) {
        if *change == Change::Nothing {
            return;
        }
        let streamed = self.streamed();
        for order in &streamed {
            let key = format!("{order:016x}");
            let known = self.state.deployments.get(&key);
            if let Some(Some(known)) = known.map(|known| &known.value)
                && !touches(change, known)
            {
                continue;
            }
            let value = self.state.fleet().deployment(*order);
            let known = known.and_then(|known| known.value.as_deref());
            if known != value.as_ref() {
                let rev = self.state.bump();
                let value = value.map(Arc::new);
                self.state.deployments.insert(key, Versioned { rev, value });
            }
        }

        let kept: BTreeSet<String> = streamed
            .iter()
            .map(|order| format!("{order:016x}"))
            .collect();
        let gone: Vec<String> = self
            .state
            .deployments
            .iter()
            .filter(|(order, known)| known.value.is_some() && !kept.contains(*order))
            .map(|(order, _)| order.clone())
            .collect();
        for order in gone {
            let rev = self.state.bump();
            self.state
                .deployments
                .insert(order, Versioned { rev, value: None });
        }
        self.state.forget_tombstones();
    }

    /// the orders every browser holds, newest first
    fn streamed(&self) -> Vec<u64> {
        let orders = self.state.past.orders();
        let since = self.now.0 - STREAMED_SPAN;
        let recent = orders.partition_point(|(at, _)| at.0 >= since);
        orders
            .iter()
            .take(recent.clamp(STREAMED, MOST_STREAMED))
            .map(|(_, order)| *order)
            .collect()
    }
}

/// whether the deployment can differ after `change`: a job of its order
/// moved on, or one that takes its commit by following a ref
fn touches(change: &Change, deployment: &DeploymentView) -> bool {
    let jobs = match change {
        Change::Nothing => return false,
        Change::Any => return true,
        Change::Jobs(jobs) => jobs,
    };
    let rev = |source: &SourceView| match source {
        SourceView::Git { rev, .. } => Some(rev.clone()),
        _ => None,
    };
    jobs.iter().any(|job| match job.origin {
        OriginView::Follow => rev(&job.source) == rev(&deployment.source),
        _ => job.order == deployment.order,
    })
}

fn cards(jobs: &[JobSummary]) -> Vec<JobCard> {
    jobs.iter().map(JobCard::from).collect()
}

/// every job a machine's card shows
fn jobs(state: &MachineState) -> impl Iterator<Item = &JobCard> {
    let live = state.running.iter().chain(&state.next);
    live.chain(&state.recent).chain(&state.last_deploy)
}

/// whether two views of a machine differ in nothing but the running job's
/// numbers
fn only_numbers(known: &MachineView, new: &MachineView) -> bool {
    // named one by one, so that a field a view gains has to be named here
    let MachineView {
        host,
        system,
        daemon,
        running,
        next,
        recent,
        frozen,
    } = known;
    let runs_on = match (running, &new.running) {
        (Some(known), Some(new)) => {
            known.summary == new.summary && known.phase_started_at == new.phase_started_at
        }
        (known, new) => known.is_none() && new.is_none(),
    };
    runs_on
        && *host == new.host
        && *system == new.system
        && *daemon == new.daemon
        && *next == new.next
        && *recent == new.recent
        && *frozen == new.frozen
}

/// whether two states of a machine differ only in when it was seen
fn same(known: &MachineState, new: &MachineState) -> bool {
    MachineState {
        seen_at: new.seen_at,
        ..known.clone()
    } == *new
}
