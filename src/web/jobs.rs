//! jobs' logs, each read from its machine once and shared by every browser
//! that asks. a log is read from its start by one task, which keeps the lines
//! and what they tell; asking again, from any browser, asks no machine.

use std::{
    cmp::Reverse,
    collections::{BTreeMap, BTreeSet, HashMap},
    fmt,
    pin::pin,
    sync::{Arc, Mutex, OnceLock, RwLock},
    time::Duration,
};

use eyre::Report as Error;
use log::debug;
use tokio::{
    sync::{mpsc, watch},
    task::{AbortHandle, JoinSet},
    time::{Instant, sleep, sleep_until, timeout},
};

pub use super::report::Facts;
use super::{
    fleet::{FleetState, Input},
    source::Source,
    transcript::Transcript,
    view::{JobCard, JobReport, JobStateView, LinkView, LogLine, LogPage, OutcomeView},
};
use crate::{
    client::{AttachmentEvent, Unreach},
    common::model::{
        AttachFrame, ClosureDiff, Hostname, JobEvent, JobView, Outcome, Stamped, Timestamp,
    },
};

type Key = (Hostname, u64);

/// one job's log, as far as it was read
pub struct Reading {
    state: RwLock<State>,
    /// what the job changes, once it wrote so
    diff: OnceLock<ClosureDiff>,
    /// how far reading it got; sent whenever anything about it changes
    stage: watch::Sender<Stage>,
}

#[derive(Default)]
struct State {
    /// known once the machine answered
    job: Option<JobView>,
    transcript: Transcript,
    lines: Vec<LogLine>,
    /// what [State::lines] take in memory
    bytes: usize,
}

#[derive(Clone, Debug)]
pub enum Stage {
    /// what the log held when it was asked for is still coming in
    Behind,
    /// the job runs, and its log is read as it grows
    Live,
    /// the job is over and its log complete
    Ended,
    /// the machine went out of reach, or knows no such job
    Lost(Loss),
}

/// why a log cannot be read
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Loss {
    /// the machine knows no such job
    Unknown {
        host: Hostname,
        job: u64,
    },
    Unreachable(String),
    /// the machine says the job is over, and then nothing: neither the rest
    /// of its log nor that this is all of it
    Unfinished {
        host: Hostname,
        job: u64,
    },
    /// the simulated clock moved back, and the past with it; read again, the
    /// log is the one of the new past
    Rewound,
}

impl fmt::Display for Loss {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Unknown { host, job } => write!(f, "{host} knows no job {job}"),
            Self::Unreachable(reason) => f.write_str(reason),
            Self::Unfinished { host, job } => {
                write!(f, "{host} never sent the end of job {job}'s log")
            }
            Self::Rewound => f.write_str("the timeline moved back"),
        }
    }
}

impl std::error::Error for Loss {}

/// what of a log its reader has not seen
pub struct News {
    pub lines: Vec<LogLine>,
    /// the number of the line after these
    pub next: u64,
    /// whether the log holds more already
    pub more: bool,
    /// [Reading::report]'s revision
    pub revision: u64,
}

impl Reading {
    fn new() -> Self {
        Self {
            state: RwLock::default(),
            diff: OnceLock::new(),
            stage: watch::Sender::new(Stage::Behind),
        }
    }

    /// what the job changes, unless it wrote no diff
    pub fn diff(&self) -> Option<&ClosureDiff> {
        self.diff.get()
    }

    pub fn facts(&self) -> Facts {
        self.state.read().unwrap().transcript.report().facts()
    }

    /// what the log told so far; none before the machine answered
    pub fn report(&self) -> Option<JobReport> {
        let state = self.state.read().unwrap();
        let report = state.transcript.report();
        Some(report.view(state.job.as_ref()?, state.lines.len() as u64))
    }

    /// whether nothing will follow
    pub fn is_ended(&self) -> bool {
        matches!(*self.stage.borrow(), Stage::Ended)
    }

    pub fn page(&self, from: u64) -> LogPage {
        let live = !self.is_ended();
        let news = self.since(from, usize::MAX);
        LogPage {
            lines: news.lines,
            next: news.next,
            live,
        }
    }

    /// up to `most` lines from line `from` on
    pub fn since(&self, from: u64, most: usize) -> News {
        let state = self.state.read().unwrap();
        let start = usize::try_from(from)
            .unwrap_or(usize::MAX)
            .min(state.lines.len());
        let end = start.saturating_add(most).min(state.lines.len());
        News {
            lines: state.lines[start..end].to_vec(),
            next: from.max(end as u64),
            more: end < state.lines.len(),
            revision: state.transcript.report().revision(),
        }
    }

    /// tells of every change of the reading from now on
    pub fn watch(&self) -> watch::Receiver<Stage> {
        self.stage.subscribe()
    }

    fn bytes(&self) -> usize {
        self.state.read().unwrap().bytes
    }

    /// adds what the machine sent, and says whether the job is over
    fn add(&self, frames: &[AttachFrame]) -> bool {
        let ended = {
            let mut state = self.state.write().unwrap();
            let state = &mut *state;
            for frame in frames {
                if let (AttachFrame::Event(stamped), Some(job)) = (frame, &mut state.job) {
                    job.apply(stamped);
                }
            }
            let lines = state.transcript.lines(frames);
            state.bytes += lines.iter().map(weight).sum::<usize>();
            state.lines.extend(lines);
            if let Some(diff) = state.transcript.report().diff() {
                self.diff.get_or_init(|| diff.clone());
            }
            state.transcript.is_finished()
        };
        self.stage.send_modify(|_| {});
        ended
    }

    /// the job is over, though its log does not say so
    fn close(&self, outcome: Outcome) {
        let at = {
            let state = self.state.read().unwrap();
            let finished = state.job.as_ref().and_then(|job| job.summary.finished_at);
            finished.or_else(|| Some(state.lines.last()?.at))
        };
        self.add(&[AttachFrame::Event(Stamped {
            at: at.unwrap_or_else(Timestamp::now),
            event: JobEvent::Finished(outcome),
        })]);
    }

    /// waits until everything the log held is read, or `patience` runs out
    /// on a job still running
    async fn caught_up(&self, patience: Duration) -> Result<(), Loss> {
        let mut stage = self.watch();
        let mut patience = pin!(sleep(patience));
        let mut waited = false;
        loop {
            match &*stage.borrow_and_update() {
                Stage::Live | Stage::Ended => return Ok(()),
                Stage::Lost(loss) => return Err(loss.clone()),
                Stage::Behind if waited && self.runs() => return Ok(()),
                Stage::Behind => {}
            }
            tokio::select! {
                changed = stage.changed() => if changed.is_err() {
                    return Err(Loss::Unreachable("the log is no longer read".into()));
                },
                () = &mut patience, if !waited => waited = true,
            }
        }
    }

    /// whether the job was running, or waiting to, when last heard of
    fn runs(&self) -> bool {
        let state = self.state.read().unwrap();
        state
            .job
            .as_ref()
            .is_some_and(|job| !job.summary.state.is_finished())
    }
}

/// what a line takes in memory
fn weight(line: &LogLine) -> usize {
    size_of::<LogLine>() + line.text.capacity() + line.from.as_ref().map_or(0, String::capacity)
}

/// the jobs read lately
pub struct Jobs {
    source: Source,
    known: Mutex<Known>,
    /// raised when any job's [Facts] change
    told: watch::Sender<u64>,
    /// how much text is kept, in bytes. a log being read or shown stays,
    /// however much that makes
    room: usize,
}

#[derive(Default)]
struct Known {
    jobs: HashMap<Key, Entry>,
    /// raised by every use, to tell which was used last
    clock: u64,
}

struct Entry {
    /// what the log told, kept when its lines no longer are
    facts: Option<Facts>,
    /// whether the facts are of a job that ended
    settled: bool,
    reading: Option<Arc<Reading>>,
    reader: Option<AbortHandle>,
    used: u64,
}

impl Jobs {
    const ROOM: usize = 64 * 1024 * 1024;
    /// how many jobs' facts are kept
    const FACTS: usize = 4096;
    /// how long a running job's log gets to catch up before it is shown as
    /// far as it was read
    const PATIENCE: Duration = Duration::from_secs(1);
    /// a machine that sends nothing for this long after a log's beginning
    /// has sent all it holds
    const QUIET: Duration = Duration::from_millis(150);
    /// and one that sends nothing for this long about a job that is over will
    /// not send the rest
    const SILENT: Duration = Duration::from_secs(10);
    /// how often in a row a machine may hang up on a log, a longer wait
    /// after each: its daemon restarts when a deployment changes it
    const RETRIES: u32 = 7;

    pub fn new(source: Source) -> Arc<Self> {
        Self::with_room(source, Self::ROOM)
    }

    /// keeps at most `room` bytes of text nobody reads
    pub fn with_room(source: Source, room: usize) -> Arc<Self> {
        Arc::new(Self {
            source,
            known: Mutex::default(),
            told: watch::Sender::new(0),
            room,
        })
    }

    /// what the job's log told, if it was read; never waits
    pub fn facts(&self, host: &Hostname, job: u64) -> Option<Facts> {
        let known = self.known.lock().unwrap();
        known.jobs.get(&(host.clone(), job))?.facts.clone()
    }

    /// the job's log: whole if the job is over, else as far as it is read. an
    /// error if the machine is out of reach or knows no such job
    pub async fn open(self: &Arc<Self>, host: &Hostname, job: u64) -> Result<Arc<Reading>, Loss> {
        let reading = self.reading(&(host.clone(), job));
        reading.caught_up(Self::PATIENCE).await?;
        Ok(reading)
    }

    /// the reading of the job's log, started unless there is one
    fn reading(self: &Arc<Self>, key: &Key) -> Arc<Reading> {
        let mut known = self.known.lock().unwrap();
        known.clock += 1;
        let used = known.clock;
        let entry = known.jobs.entry(key.clone()).or_insert_with(|| Entry {
            facts: None,
            settled: false,
            reading: None,
            reader: None,
            used,
        });
        entry.used = used;
        if let Some(reading) = &entry.reading {
            return reading.clone();
        }

        let reading = Arc::new(Reading::new());
        entry.reading = Some(reading.clone());
        let task = tokio::spawn(self.clone().read(key.clone(), reading.clone()));
        entry.reader = Some(task.abort_handle());
        reading
    }

    /// reads a log from its start until the job ends
    async fn read(self: Arc<Self>, key: Key, reading: Arc<Reading>) {
        let mut offset = 0;
        let mut failures = 0;
        let stage = loop {
            let from = offset;
            match self.attach(&key, &reading, &mut offset).await {
                Ok(()) => break Stage::Ended,
                Err(Loss::Unreachable(reason)) => {
                    failures = if offset > from { 1 } else { failures + 1 };
                    let started = reading.state.read().unwrap().job.is_some();
                    if !started || failures > Self::RETRIES {
                        break Stage::Lost(Loss::Unreachable(reason));
                    }
                    debug!("lost job {}'s log on {}: {reason}", key.1, key.0);
                    sleep(Duration::from_millis(250 << failures)).await;
                }
                Err(unknown) => break Stage::Lost(unknown),
            }
        };

        let lost = matches!(stage, Stage::Lost(_));
        reading.stage.send_replace(stage);
        match lost {
            // asked for again, it is read again
            true => self.drop_reading(&key, &reading),
            false => self.learn(&key, &reading),
        }
        drop(reading);
        self.make_room();
    }

    /// follows the log from `offset`, which moves along, until the job ends
    async fn attach(&self, key: &Key, reading: &Reading, offset: &mut u64) -> Result<(), Loss> {
        let (host, job) = key;
        let unknown = || Loss::Unknown {
            host: host.clone(),
            job: *job,
        };
        let lost = |error: Error| match self.source {
            // all else that goes wrong there is the clock moving back
            Source::Fixture(_) if !error.is::<Unreach>() => unknown(),
            Source::Live(_) if error.to_string() == NO_SUCH_JOB => unknown(),
            _ => Loss::Unreachable(format!("{error:#}")),
        };

        let mut feed = self
            .source
            .attach(host, *job, *offset)
            .await
            .map_err(lost)?;
        let mut over = false;
        loop {
            let event = {
                // a packet half read must not be dropped, so what a quiet
                // machine tells is found while still waiting for the next
                let mut next = pin!(feed.next());
                match timeout(Self::QUIET, &mut next).await {
                    Ok(event) => event,
                    Err(_) if over => {
                        let unfinished = || Loss::Unfinished {
                            host: host.clone(),
                            job: *job,
                        };
                        let rest = timeout(Self::SILENT, next).await;
                        rest.map_err(|_| unfinished())?
                    }
                    Err(_) => {
                        self.quiet(key, reading);
                        next.await
                    }
                }
            };
            match event.map_err(lost)? {
                Some(AttachmentEvent::Started(summary)) => {
                    over = summary.state.is_finished();
                    let mut state = reading.state.write().unwrap();
                    state.job.get_or_insert_with(|| JobView::queued(summary));
                }
                Some(AttachmentEvent::Frames { frames, end }) => {
                    let ended = reading.add(&frames);
                    *offset = end;
                    if matches!(*reading.stage.borrow(), Stage::Live) {
                        self.learn(key, reading);
                    }
                    if ended {
                        return Ok(());
                    }
                }
                Some(AttachmentEvent::Ended { outcome, .. }) => {
                    reading.close(outcome);
                    return Ok(());
                }
                Some(AttachmentEvent::Screen(_)) => {}
                None => {
                    let reason = format!("{host} hung up before job {job}'s log ended");
                    return Err(Loss::Unreachable(reason));
                }
            }
        }
    }

    /// a machine with nothing more to send about a job still running has
    /// sent all its log holds
    fn quiet(&self, key: &Key, reading: &Reading) {
        if matches!(*reading.stage.borrow(), Stage::Behind) && reading.runs() {
            reading.stage.send_replace(Stage::Live);
            self.learn(key, reading);
        }
    }

    /// keeps the reading's facts, and tells whoever follows if they changed
    fn learn(&self, key: &Key, reading: &Reading) {
        let facts = reading.facts();
        let mut known = self.known.lock().unwrap();
        let Some(entry) = known.jobs.get_mut(key) else {
            return;
        };
        // the past it read may be forgotten, and read anew by another
        let current = entry.reading.as_ref();
        if !current.is_some_and(|current| std::ptr::eq(Arc::as_ptr(current), reading)) {
            return;
        }
        entry.settled = reading.is_ended();
        if entry.facts.as_ref() != Some(&facts) {
            entry.facts = Some(facts);
            self.told.send_modify(|told| *told += 1);
        }
    }

    fn drop_reading(&self, key: &Key, reading: &Arc<Reading>) {
        let mut known = self.known.lock().unwrap();
        let Some(entry) = known.jobs.get_mut(key) else {
            return;
        };
        if entry
            .reading
            .as_ref()
            .is_some_and(|known| Arc::ptr_eq(known, reading))
        {
            entry.reading = None;
            entry.reader = None;
            if entry.facts.is_none() {
                known.jobs.remove(key);
            }
        }
    }

    /// forgets the text used longest ago until the rest fits
    fn make_room(&self) {
        let mut known = self.known.lock().unwrap();
        let mut held: Vec<(u64, Key, usize)> = known
            .jobs
            .iter()
            .filter_map(|(key, entry)| {
                let reading = entry.reading.as_ref()?;
                Some((entry.used, key.clone(), reading.bytes()))
            })
            .collect();
        held.sort_unstable_by_key(|(used, ..)| *used);
        let mut total: usize = held.iter().map(|(.., bytes)| bytes).sum();
        for (_, key, bytes) in held {
            if total <= self.room {
                break;
            }
            let Some(entry) = known.jobs.get_mut(&key) else {
                continue;
            };
            // a browser that shows it holds it, and so does its reader
            let idle = entry
                .reading
                .as_ref()
                .is_some_and(|reading| Arc::strong_count(reading) == 1);
            if idle {
                entry.reading = None;
                total -= bytes;
            }
        }

        let surplus = known.jobs.len().saturating_sub(Self::FACTS);
        if surplus > 0 {
            let mut idle: Vec<(u64, Key)> = known
                .jobs
                .iter()
                .filter(|(_, entry)| entry.reading.is_none())
                .map(|(key, entry)| (entry.used, key.clone()))
                .collect();
            idle.sort_unstable_by_key(|(used, _)| *used);
            for (_, key) in idle.into_iter().take(surplus) {
                known.jobs.remove(&key);
            }
        }
    }

    /// drops everything, for a fleet whose past changed: the simulated one
    /// when its clock moves back
    pub fn forget(&self) {
        let jobs = std::mem::take(&mut self.known.lock().unwrap().jobs);
        for entry in jobs.into_values() {
            if let Some(reader) = entry.reader {
                reader.abort();
            }
            if let Some(reading) = entry.reading
                && !reading.is_ended()
            {
                reading.stage.send_replace(Stage::Lost(Loss::Rewound));
            }
        }
    }

    /// reads the logs the dashboard shows something of, newest first and at
    /// most four at a time, and tells the aggregator whenever one tells
    /// something new, for as long as it runs
    pub async fn follow(
        self: Arc<Self>,
        mut fleet: watch::Receiver<Arc<FleetState>>,
        inputs: mpsc::Sender<Input>,
    ) {
        const AT_ONCE: usize = 4;
        const RETRY: Duration = Duration::from_secs(30);
        let mut told = self.told.subscribe();
        let mut opening: BTreeSet<Key> = BTreeSet::new();
        let mut failed: BTreeMap<Key, Instant> = BTreeMap::new();
        let mut opens: JoinSet<(Key, Result<(), Loss>)> = JoinSet::new();

        loop {
            let wanted = shown(&fleet.borrow_and_update());
            // what a machine out of reach could not answer is asked again as
            // soon as it is back
            failed.retain(|key, at| at.elapsed() < RETRY && wanted.contains(key));
            for key in wanted {
                if opens.len() == AT_ONCE {
                    break;
                }
                if failed.contains_key(&key) || opening.contains(&key) || self.is_followed(&key) {
                    continue;
                }
                opening.insert(key.clone());
                let jobs = self.clone();
                opens.spawn(async move {
                    let opened = jobs.open(&key.0, key.1).await.map(drop);
                    (key, opened)
                });
            }

            let retry = failed.values().min().map(|at| *at + RETRY);
            tokio::select! {
                changed = fleet.changed() => if changed.is_err() {
                    return;
                },
                _ = told.changed() => if inputs.send(Input::Read).await.is_err() {
                    return;
                },
                Some(Ok((key, opened))) = opens.join_next() => {
                    if let Err(error) = opened
                        && error != Loss::Rewound
                    {
                        debug!("cannot read job {} on {}: {error}", key.1, key.0);
                        failed.insert(key.clone(), Instant::now());
                    }
                    opening.remove(&key);
                }
                () = sleep_until(retry.unwrap_or_else(Instant::now)), if retry.is_some() => {}
            }
        }
    }

    /// whether the job's log is being read, or was to its end
    fn is_followed(&self, key: &Key) -> bool {
        let known = self.known.lock().unwrap();
        known
            .jobs
            .get(key)
            .is_some_and(|entry| entry.settled || entry.reading.is_some())
    }
}

/// what a daemon answers when asked for a job it does not have
const NO_SUCH_JOB: &str = "no such job";

/// the jobs whose cards show something of their logs, newest first: the ones
/// running, the ones of the deployments shown, and the ones that failed. a
/// machine out of reach is asked nothing.
fn shown(state: &FleetState) -> Vec<Key> {
    let mut jobs: Vec<(&Hostname, &JobCard)> = Vec::new();
    for card in &state.machines {
        let Some(machine) = &card.value.state else {
            continue;
        };
        let failed = machine
            .recent
            .iter()
            .chain(&machine.last_deploy)
            .filter(|job| {
                matches!(
                    job.state,
                    JobStateView::Finished {
                        outcome: OutcomeView::Failed { .. } | OutcomeView::RolledBack { .. }
                    }
                )
            });
        let host = &card.value.host;
        jobs.extend(machine.running.iter().chain(failed).map(|job| (host, job)));
    }
    let rows = state
        .deployments
        .values()
        .filter_map(|deployment| deployment.value.as_ref())
        .flat_map(|deployment| &deployment.rows);
    jobs.extend(rows.filter_map(|row| {
        let job = row.job.as_ref()?;
        (job.state != JobStateView::Queued).then_some((&row.host, job))
    }));

    let reachable = |host: &Hostname| {
        state.machines.iter().any(|card| {
            card.value.host == *host && !matches!(card.value.link, LinkView::Unreachable { .. })
        })
    };
    jobs.retain(|(host, _)| reachable(host));
    jobs.sort_by_key(|(_, job)| Reverse(job.ordered_at));
    let mut seen = BTreeSet::new();
    jobs.into_iter()
        .map(|(host, job)| (host.clone(), job.id))
        .filter(|key| seen.insert(key.clone()))
        .collect()
}
