//! what jobs' logs tell, read from their machines once and shared by every
//! browser that asks. a machine reports only that a job runs and how it
//! ended; what it changed is in its log

use std::{
    collections::{BTreeMap, BTreeSet, VecDeque},
    sync::{
        Arc, Mutex,
        atomic::{AtomicU64, Ordering},
    },
    time::Duration,
};

use eyre::{Result, eyre};
use log::debug;
use tokio::{
    sync::{mpsc, watch},
    task::JoinSet,
    time::Instant,
};

use super::{
    fleet::{FleetState, Input},
    source::Source,
    view::{DiffSummary, JobStateView, PhaseSpan, PhaseView},
};
use crate::{
    client::AttachmentEvent,
    common::model::{AttachFrame, ClosureDiff, Hostname, JobEvent, Phase},
};

type Key = (Hostname, u64);

/// what a job's log told
pub struct Reading {
    diff: Option<ClosureDiff>,
}

impl Reading {
    /// what the job changes, unless it wrote no diff
    pub fn diff(&self) -> Option<&ClosureDiff> {
        self.diff.as_ref()
    }

    pub fn facts(&self) -> Facts {
        Facts {
            phases: Vec::new(),
            diff: self.diff.as_ref().map(DiffSummary::from),
            cause: None,
        }
    }
}

/// what a job's card shows of its log
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Facts {
    /// the phases entered so far, in order
    pub phases: Vec<PhaseSpan>,
    pub diff: Option<DiffSummary>,
    /// why it failed, in one line
    pub cause: Option<String>,
}

/// the jobs read lately
pub struct Jobs {
    source: Source,
    entries: Mutex<VecDeque<(Key, Arc<Reading>)>>,
    /// how many times the cache was emptied, so a read that began before
    /// keeps what it found to itself
    forgotten: AtomicU64,
}

impl Jobs {
    const CAPACITY: usize = 64;
    /// a job still building writes its diff later, so a reader gives up
    const PATIENCE: Duration = Duration::from_secs(15);

    pub fn new(source: Source) -> Arc<Self> {
        Arc::new(Self {
            source,
            entries: Mutex::default(),
            forgotten: AtomicU64::new(0),
        })
    }

    /// what the job's log told, if it was read; never waits
    pub fn facts(&self, host: &Hostname, job: u64) -> Option<Facts> {
        self.cached(host, job).map(|reading| reading.facts())
    }

    fn cached(&self, host: &Hostname, job: u64) -> Option<Arc<Reading>> {
        let mut entries = self.entries.lock().unwrap();
        let at = entries
            .iter()
            .position(|(key, _)| key.0 == *host && key.1 == job)?;
        let entry = entries.remove(at)?;
        let reading = entry.1.clone();
        entries.push_back(entry);
        Some(reading)
    }

    /// empties the cache, for a fleet whose past changed: the simulated one
    /// when its clock moves back
    pub fn forget(&self) {
        let mut entries = self.entries.lock().unwrap();
        self.forgotten.fetch_add(1, Ordering::SeqCst);
        entries.clear();
    }

    /// what the job's log tells, read unless it was before
    pub async fn open(&self, host: &Hostname, job: u64) -> Result<Arc<Reading>> {
        if let Some(reading) = self.cached(host, job) {
            return Ok(reading);
        }

        let forgotten = self.forgotten.load(Ordering::SeqCst);
        let diff = tokio::time::timeout(Self::PATIENCE, read(&self.source, host, job))
            .await
            .map_err(|_| eyre!("job {job} on {host} wrote no diff yet"))??;
        let reading = Arc::new(Reading { diff });
        let mut entries = self.entries.lock().unwrap();
        if self.forgotten.load(Ordering::SeqCst) == forgotten
            && !entries
                .iter()
                .any(|(key, _)| key.0 == *host && key.1 == job)
        {
            if entries.len() == Self::CAPACITY {
                entries.pop_front();
            }
            entries.push_back(((host.clone(), job), reading.clone()));
        }
        Ok(reading)
    }

    /// reads the logs of the deployments' jobs as soon as they hold a diff,
    /// telling the aggregator of each, for as long as it runs
    pub async fn follow(
        self: Arc<Self>,
        mut fleet: watch::Receiver<Arc<FleetState>>,
        inputs: mpsc::Sender<Input>,
    ) {
        const RETRY: Duration = Duration::from_secs(30);
        let mut reading: BTreeSet<Key> = BTreeSet::new();
        let mut failed: BTreeMap<Key, Instant> = BTreeMap::new();
        let mut reads: JoinSet<(Key, bool)> = JoinSet::new();

        loop {
            let wanted = written(&fleet.borrow_and_update());
            failed.retain(|_, at| at.elapsed() < RETRY);
            for key in wanted {
                if self.cached(&key.0, key.1).is_some()
                    || failed.contains_key(&key)
                    || !reading.insert(key.clone())
                {
                    continue;
                }
                let (jobs, inputs) = (self.clone(), inputs.clone());
                reads.spawn(async move {
                    let read = jobs.open(&key.0, key.1).await;
                    if let Err(error) = &read {
                        debug!("cannot read job {} on {}: {error:#}", key.1, key.0);
                    }
                    let _ = inputs.send(Input::Read).await;
                    (key, read.is_ok())
                });
            }

            tokio::select! {
                changed = fleet.changed() => if changed.is_err() {
                    return;
                },
                Some(Ok((key, read))) = reads.join_next() => {
                    reading.remove(&key);
                    if !read {
                        failed.insert(key, Instant::now());
                    }
                }
            }
        }
    }
}

/// the jobs of the deployments shown that are past building, so their logs
/// hold a diff if they will ever hold one. every deployment counts, not only
/// the newest: a one-machine order placed after a rollout would otherwise
/// hide the rollout's diffs, and each job's log is read once all the same
fn written(state: &FleetState) -> Vec<Key> {
    let rows = state
        .deployments
        .values()
        .filter_map(|deployment| deployment.value.as_ref())
        .flat_map(|deployment| &deployment.rows);

    rows.filter_map(|row| {
        let job = row.job.as_ref()?.id;
        let card = state
            .machines
            .iter()
            .find(|card| card.value.host == row.host)?;
        let machine = card.value.state.as_ref()?;
        let known = machine
            .running
            .iter()
            .chain(&machine.recent)
            .find(|card| card.id == job)?;
        let past = match known.state {
            JobStateView::Running { phase } => {
                matches!(phase, PhaseView::Activating | PhaseView::Verifying)
            }
            JobStateView::Finished { .. } => true,
            JobStateView::Queued => false,
        };
        past.then(|| (row.host.clone(), job))
    })
    .collect()
}

/// reads the job's log until its diff, or until it is clear none comes
async fn read(source: &Source, host: &Hostname, job: u64) -> Result<Option<ClosureDiff>> {
    let mut feed = source.attach(host, job, 0).await?;
    while let Some(event) = feed.next().await? {
        match event {
            AttachmentEvent::Frames { frames, .. } => {
                for frame in frames {
                    let AttachFrame::Event(stamped) = frame else {
                        continue;
                    };
                    match stamped.event {
                        JobEvent::Diff(diff) => return Ok(Some(diff)),
                        JobEvent::Phase(phase) if phase >= Phase::Activating => return Ok(None),
                        JobEvent::Finished(_) => return Ok(None),
                        _ => {}
                    }
                }
            }
            AttachmentEvent::Ended { .. } => return Ok(None),
            AttachmentEvent::Started(_) | AttachmentEvent::Screen(_) => {}
        }
    }
    Err(eyre!("{host} hung up before job {job}'s log ended"))
}
