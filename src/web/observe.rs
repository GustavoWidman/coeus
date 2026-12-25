//! what a machine tells only when asked: how hard it works, every few seconds
//! while a browser watches, and the commits behind the revisions the fleet
//! names, each looked up once

use std::{
    collections::{BTreeMap, HashMap, HashSet},
    future::Future,
    sync::Arc,
    time::Duration,
};

use eyre::{Result, eyre};
use futures_util::future::join_all;
use log::debug;
use tokio::{
    sync::{mpsc, watch},
    time::{Instant, sleep, timeout},
};

use super::{
    fleet::{FleetState, Input},
    view::{CommitView, LinkView, SourceView, VitalsView},
};
use crate::{
    client::{CoeusClient, Fleet},
    common::model::Hostname,
};

/// how many browsers watch the fleet
#[derive(Clone)]
pub struct Audience(Arc<watch::Sender<usize>>);

/// one browser that watches, until dropped
pub struct Seat(Audience);

impl Audience {
    pub fn new() -> Self {
        Self(Arc::new(watch::Sender::new(0)))
    }

    pub fn join(&self) -> Seat {
        self.0.send_modify(|seated| *seated += 1);
        Seat(self.clone())
    }
}

impl Drop for Seat {
    fn drop(&mut self) {
        self.0.0.send_modify(|seated| *seated -= 1);
    }
}

/// a machine has this long to answer
const PATIENCE: Duration = Duration::from_secs(3);

async fn within<T>(answer: impl Future<Output = Result<T>>) -> Result<T> {
    let answer = timeout(PATIENCE, answer).await;
    answer.map_err(|_| eyre!("no answer within {PATIENCE:?}"))?
}

async fn connect(fleet: &Fleet, host: &Hostname) -> Result<CoeusClient> {
    within(async { Ok(fleet.connect(host).await?) }).await
}

fn connected(state: &FleetState) -> Vec<Hostname> {
    let machines = state.machines.iter().map(|card| &card.value);
    machines
        .filter(|card| card.link == LinkView::Connected)
        .map(|card| card.host.clone())
        .collect()
}

/// asks every connected machine for its vitals every few seconds while
/// anyone watches, and nothing while nobody does
pub async fn vitals(
    fleet: Fleet,
    state: watch::Receiver<Arc<FleetState>>,
    audience: Audience,
    inputs: mpsc::Sender<Input>,
) {
    const EVERY: Duration = Duration::from_secs(5);
    /// a machine that does not answer, as one with an older daemon never
    /// does, is asked again this much later
    const RETRY: Duration = Duration::from_secs(60);

    let mut seated = audience.0.subscribe();
    let mut clients: BTreeMap<Hostname, CoeusClient> = BTreeMap::new();
    let mut failed: BTreeMap<Hostname, Instant> = BTreeMap::new();
    loop {
        if *seated.borrow_and_update() == 0 {
            clients.clear();
            if seated.wait_for(|seated| *seated > 0).await.is_err() {
                return;
            }
        }

        failed.retain(|_, at| at.elapsed() < RETRY);
        let mut held = std::mem::take(&mut clients);
        let hosts = connected(&state.borrow());
        let round = hosts
            .into_iter()
            .filter(|host| !failed.contains_key(host))
            .map(|host| {
                let client = held.remove(&host);
                let fleet = &fleet;
                async move {
                    let answer = measure(fleet, &host, client).await;
                    (host, answer)
                }
            });
        let mut read = Vec::new();
        for (host, answer) in join_all(round.collect::<Vec<_>>()).await {
            match answer {
                Ok((client, vitals)) => {
                    clients.insert(host, client);
                    read.push(Input::Vitals(vitals));
                }
                Err(error) => {
                    debug!("{host} does not tell its vitals: {error:#}");
                    failed.insert(host, Instant::now());
                }
            }
        }
        if !read.is_empty() && inputs.send(Input::Together(read)).await.is_err() {
            return;
        }
        sleep(EVERY).await;
    }
}

/// a machine's vitals over the connection held to it, or over a new one if
/// its daemon restarted since
async fn measure(
    fleet: &Fleet,
    host: &Hostname,
    held: Option<CoeusClient>,
) -> Result<(CoeusClient, VitalsView)> {
    if let Some(mut client) = held
        && let Ok(vitals) = within(client.vitals()).await
    {
        return Ok((client, VitalsView::new(host.clone(), &vitals)));
    }
    let mut client = connect(fleet, host).await?;
    let vitals = within(client.vitals()).await?;
    Ok((client, VitalsView::new(host.clone(), &vitals)))
}

/// looks up the commits behind the revisions the fleet names as they turn up
pub async fn commits(
    fleet: Fleet,
    mut state: watch::Receiver<Arc<FleetState>>,
    inputs: mpsc::Sender<Input>,
) {
    /// how far back one look goes
    const DEPTH: u32 = 100;
    /// a revision nobody knew, and a machine that did not answer, are tried
    /// again this much later
    const RETRY: Duration = Duration::from_secs(600);
    /// a view arrives several times a second while a job runs
    const SETTLE: Duration = Duration::from_secs(1);

    let mut known: Vec<CommitView> = Vec::new();
    let mut asked: HashMap<String, Instant> = HashMap::new();
    let mut silent: HashMap<Hostname, Instant> = HashMap::new();
    loop {
        asked.retain(|_, at| at.elapsed() < RETRY);
        silent.retain(|_, at| at.elapsed() < RETRY);
        let (named, hosts) = {
            let state = state.borrow_and_update();
            (named(&state), connected(&state))
        };
        let hosts: Vec<Hostname> = hosts
            .into_iter()
            .filter(|host| !silent.contains_key(host))
            .collect();
        let missing = {
            let known: HashSet<&str> = known.iter().map(|commit| commit.rev.as_str()).collect();
            named
                .into_iter()
                .find(|rev| !known.contains(rev.as_str()) && !asked.contains_key(rev))
        };

        let Some(rev) = missing.filter(|_| !hosts.is_empty()) else {
            tokio::select! {
                changed = state.changed() => if changed.is_err() {
                    return;
                },
                () = sleep(RETRY) => {}
            }
            sleep(SETTLE).await;
            continue;
        };
        for host in hosts {
            match look_up(&fleet, &host, &rev, DEPTH).await {
                Ok(found) if found.is_empty() => {}
                Ok(found) => {
                    known = merge(known, found);
                    if inputs.send(Input::Commits(known.clone())).await.is_err() {
                        return;
                    }
                    break;
                }
                Err(error) => {
                    debug!("{host} does not tell what {rev} is: {error:#}");
                    silent.insert(host, Instant::now());
                }
            }
        }
        asked.insert(rev, Instant::now());
    }
}

async fn look_up(fleet: &Fleet, host: &Hostname, rev: &str, depth: u32) -> Result<Vec<CommitView>> {
    let rev = rev.parse()?;
    let mut client = connect(fleet, host).await?;
    let commits = within(client.commits(rev, depth)).await?;
    Ok(commits.into_iter().map(CommitView::from).collect())
}

/// the revisions the fleet's cards name: the refs machines follow first,
/// since the commits before them are most likely the others
fn named(state: &FleetState) -> Vec<String> {
    let states = || {
        let machines = state.machines.iter();
        machines.filter_map(|card| card.value.state.as_ref())
    };
    let latest = states()
        .filter_map(|machine| machine.follow.as_ref()?.latest.as_ref())
        .map(|latest| latest.rev.clone());
    let deployments = state.deployments.values().rev();
    let ordered = deployments
        .filter_map(|deployment| deployment.value.as_ref())
        .map(|deployment| &deployment.source);
    let ran = states().flat_map(|machine| {
        let jobs = machine.running.iter().chain(&machine.next);
        let jobs = jobs.chain(&machine.recent).chain(&machine.last_deploy);
        machine.deployed.iter().chain(jobs.map(|job| &job.source))
    });
    let sources = ordered.chain(ran).filter_map(|source| match source {
        SourceView::Git { rev, .. } => Some(rev.clone()),
        SourceView::Snapshot { .. } | SourceView::Generation { .. } => None,
    });

    let mut seen = HashSet::new();
    latest
        .chain(sources)
        .filter(|rev| seen.insert(rev.clone()))
        .collect()
}

/// both lists as one, newest first. each is in the order git gave it, which
/// stays: commits rebased together were all committed at the same moment.
pub fn merge(known: Vec<CommitView>, found: Vec<CommitView>) -> Vec<CommitView> {
    /// more than this, a browser would not list
    const MOST: usize = 300;

    let again: HashSet<&str> = found.iter().map(|commit| commit.rev.as_str()).collect();
    let mut known: Vec<CommitView> = known
        .iter()
        .filter(|commit| !again.contains(commit.rev.as_str()))
        .cloned()
        .collect();
    let newest = |list: &[CommitView]| list.first().map(|commit| commit.committed_at);
    let found_leads = newest(&found) >= newest(&known);

    let mut merged = Vec::with_capacity(known.len() + found.len());
    let mut found = found.into_iter().peekable();
    let mut rest = known.drain(..).peekable();
    while let (Some(one), Some(other)) = (found.peek(), rest.peek()) {
        let first = match one.committed_at.cmp(&other.committed_at) {
            std::cmp::Ordering::Equal => found_leads,
            order => order.is_gt(),
        };
        merged.extend(if first { found.next() } else { rest.next() });
    }
    merged.extend(found);
    merged.extend(rest);
    merged.truncate(MOST);
    merged
}
