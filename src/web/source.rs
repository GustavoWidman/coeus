use std::{sync::Arc, time::Duration};

use eyre::{Result, eyre};
use tokio::sync::{mpsc, watch};

use super::{
    fixture::{self, Fixture},
    fleet::{FleetState, Input},
    observe::{self, Audience},
};
use crate::{
    client::{Attachment, AttachmentEvent, Fleet},
    common::model::{Generation, Hostname, JobId, JobSelector, JobSummary, Timestamp},
};

/// where the fleet's views and job logs come from
#[derive(Clone)]
pub enum Source {
    /// every machine's coeusd, reached with the read-only key
    Live(Fleet),
    /// a simulated fleet, whose clock can be moved
    Fixture(Arc<Fixture>),
}

/// one job's log, from some offset on
pub enum Feed {
    Live(Box<Attachment>),
    Fixture(fixture::Feed),
}

impl Source {
    /// the machines shown, in inventory order
    pub fn hosts(&self) -> Vec<Hostname> {
        match self {
            Self::Live(fleet) => fleet.hosts().to_vec(),
            Self::Fixture(fixture) => fixture.hosts(),
        }
    }

    /// the time the machines' own times are told in
    pub fn now(&self) -> Timestamp {
        match self {
            Self::Live(_) => Timestamp::now(),
            Self::Fixture(fixture) => fixture.now(),
        }
    }

    /// hands the aggregator everything the machines say, until it stops
    /// listening
    pub fn feed(&self, inputs: mpsc::Sender<Input>) {
        match self {
            Self::Live(fleet) => {
                let mut events = fleet.watch();
                tokio::spawn(async move {
                    while let Some(event) = events.recv().await {
                        let input = Input::Fleet {
                            at: Timestamp::now(),
                            event,
                        };
                        if inputs.send(input).await.is_err() {
                            return;
                        }
                    }
                });
            }
            Self::Fixture(fixture) => fixture.feed(inputs),
        }
    }

    /// asks the machines for what they tell only when asked, for as long as
    /// the aggregator listens. a simulated fleet tells it with the rest.
    pub fn observe(
        &self,
        state: &watch::Receiver<Arc<FleetState>>,
        audience: &Audience,
        inputs: &mpsc::Sender<Input>,
    ) {
        let Self::Live(fleet) = self else {
            return;
        };
        let vitals = observe::vitals(
            fleet.clone(),
            state.clone(),
            audience.clone(),
            inputs.clone(),
        );
        tokio::spawn(vitals);
        tokio::spawn(observe::commits(
            fleet.clone(),
            state.clone(),
            inputs.clone(),
        ));
    }

    /// job `job`'s log on `host` from offset `from`, live until it ends
    pub async fn attach(&self, host: &Hostname, job: u64, from: u64) -> Result<Feed> {
        match self {
            Self::Live(fleet) => {
                if !fleet.hosts().contains(host) {
                    return Err(eyre!("{host} is not in the inventory"));
                }
                let client = fleet.connect(host).await?;
                let attachment = client.attach(JobSelector::Id(JobId(job)), from, None);
                Ok(Feed::Live(Box::new(attachment.await?)))
            }
            Self::Fixture(fixture) => Ok(Feed::Fixture(fixture.attach(host, job, from)?)),
        }
    }

    /// up to `limit` of the jobs `host` remembers, newest first. a daemon
    /// hangs up over an answer too long for one packet, which a few hundred
    /// jobs make, so it is asked for ever fewer until they fit
    pub async fn history(&self, host: &Hostname, limit: u32) -> Result<Vec<JobSummary>> {
        const LEAST: u32 = 8;
        match self {
            Self::Live(fleet) => {
                let mut limit = limit;
                loop {
                    let mut client = fleet.connect(host).await?;
                    match within(async { Ok(client.history(limit).await) }).await? {
                        Err(_) if limit > LEAST => limit = (limit * 2 / 3).max(LEAST),
                        answer => return answer,
                    }
                }
            }
            Self::Fixture(fixture) => fixture.history(host, limit),
        }
    }

    /// the generations of `host`'s system profile, newest first
    pub async fn generations(&self, host: &Hostname) -> Result<Vec<Generation>> {
        match self {
            Self::Live(fleet) => {
                let mut client = fleet.connect(host).await?;
                within(client.generations()).await
            }
            Self::Fixture(fixture) => fixture.generations(host),
        }
    }
}

/// what a machine answers, unless it takes too long
async fn within<T>(answer: impl Future<Output = Result<T>>) -> Result<T> {
    const PATIENCE: Duration = Duration::from_secs(10);
    tokio::time::timeout(PATIENCE, answer)
        .await
        .map_err(|_| eyre!("no answer within {PATIENCE:?}"))?
}

impl Feed {
    /// the next piece of the log, or `None` once the machine hangs up
    pub async fn next(&mut self) -> Result<Option<AttachmentEvent>> {
        match self {
            Self::Live(attachment) => attachment.next().await,
            Self::Fixture(feed) => feed.next().await,
        }
    }
}
