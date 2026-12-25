//! where the app's orders go, and what each machine makes of them. every
//! answer is one a card can show: a machine that says no, or nothing, is an
//! outcome like any other.

use std::{future::Future, time::Duration};

use eyre::{Result, eyre};
use futures_util::{StreamExt, stream::FuturesUnordered};
use tokio::time::timeout;

use super::view::ControlOutcome;
use crate::{
    client::{AttachmentEvent, CoeusClient, Declined, Fleet, Unreach},
    common::model::{
        Admission, CancelReport, Hostname, JobId, JobSelector, JobState, Order, OrderId, Placement,
        Source,
    },
    ui::describe,
};

/// the machines orders are placed on
#[derive(Clone)]
pub enum Orders {
    /// every machine's coeusd, reached with the fleet key
    Live(Fleet),
}

/// how long a machine that took the connection may think about an order
const ANSWER: Duration = Duration::from_secs(8);
/// how long machines have to say whether they know an order already
const GLANCE: Duration = Duration::from_secs(2);
/// how long resolving a ref may take, a git fetch on one of the machines
const RESOLVE: Duration = Duration::from_secs(60);
/// how many of a machine's newest jobs are looked through for an order
const NEWEST: u32 = 16;

impl Orders {
    /// the machines that can be ordered
    pub fn hosts(&self) -> &[Hostname] {
        match self {
            Self::Live(fleet) => fleet.hosts(),
        }
    }

    /// what `order` deploys, if any machine that answers at once has a job
    /// for it: another serving host may have placed it already
    pub async fn source_of(&self, order: OrderId) -> Option<Source> {
        let Self::Live(fleet) = self;
        let mut looks: FuturesUnordered<_> = fleet
            .hosts()
            .iter()
            .map(|host| async move {
                let newest = ask(fleet, host, GLANCE, |mut client| async move {
                    client.history(NEWEST).await
                });
                let jobs = timeout(GLANCE, newest).await.ok()?.ok()?;
                jobs.into_iter()
                    .find(|job| job.order == order)
                    .map(|job| job.source)
            })
            .collect();
        while let Some(found) = looks.next().await {
            if found.is_some() {
                return found;
            }
        }
        None
    }

    /// the commit `git_ref` points at now, or why none of `hosts` can tell
    pub async fn pin(
        &self,
        hosts: &[Hostname],
        git_ref: &str,
    ) -> Result<Source, Vec<(Hostname, ControlOutcome)>> {
        let Self::Live(fleet) = self;
        match timeout(RESOLVE, fleet.pin(hosts, git_ref)).await {
            Ok(Ok(pinned)) => Ok(pinned.into()),
            Ok(Err(failures)) => Err(failures
                .into_iter()
                .map(|(host, error)| (host, failed(error)))
                .collect()),
            Err(_) => Err(hosts
                .iter()
                .map(|host| (host.clone(), failed(silence(RESOLVE))))
                .collect()),
        }
    }

    /// places `order` on `host`. a machine answers an order it knows with the
    /// job it made for it, so placing one again is harmless
    pub async fn place(&self, host: &Hostname, order: Order) -> ControlOutcome {
        let Self::Live(fleet) = self;
        let sent = order.clone();
        let placed = ask(fleet, host, ANSWER, |mut client| async move {
            client.deploy(sent).await
        });
        match placed.await {
            Ok(Ok(Admission { job, placement })) => match placement {
                Placement::Started => ControlOutcome::Started { job: job.0 },
                Placement::Queued { behind, .. } | Placement::Preempted { replaced: behind } => {
                    ControlOutcome::Queued {
                        job: job.0,
                        behind: behind.0,
                    }
                }
                Placement::Duplicate => {
                    known(fleet, host, job, &order).await.unwrap_or_else(failed)
                }
            },
            Ok(Err(rejection)) => ControlOutcome::Refused {
                detail: describe::rejection(&rejection),
            },
            Err(error) => failed(error),
        }
    }

    pub async fn cancel(&self, host: &Hostname, job: JobId) -> ControlOutcome {
        let Self::Live(fleet) = self;
        let report = ask(fleet, host, ANSWER, |mut client| async move {
            client.cancel(JobSelector::Id(job)).await
        });
        match report.await {
            Ok(CancelReport::Withdrawn(job)) => ControlOutcome::Withdrawn { job: job.0 },
            Ok(CancelReport::Stopping(job)) => ControlOutcome::Stopping { job: job.0 },
            Ok(CancelReport::TooLate(job)) => ControlOutcome::TooLate { job: job.0 },
            Ok(CancelReport::Nothing) => ControlOutcome::Nothing,
            Err(error) => failed(error),
        }
    }

    /// has `host` look up the ref it follows, a git fetch
    pub async fn catch_up(&self, host: &Hostname) -> ControlOutcome {
        let Self::Live(fleet) = self;
        let pinned = ask(fleet, host, RESOLVE, |mut client| async move {
            client.catch_up().await
        });
        match pinned.await {
            Ok(pinned) => ControlOutcome::LookedUp {
                rev: pinned.rev.to_string(),
            },
            Err(error) => failed(error),
        }
    }

    pub async fn reboot(&self, host: &Hostname) -> ControlOutcome {
        let Self::Live(fleet) = self;
        let taken = ask(fleet, host, ANSWER, |mut client| async move {
            client.reboot().await
        });
        match taken.await {
            Ok(()) => ControlOutcome::Rebooting,
            Err(error) => failed(error),
        }
    }
}

/// puts one question to `host`, which has `patience` to answer once connected
async fn ask<T, Answer>(
    fleet: &Fleet,
    host: &Hostname,
    patience: Duration,
    question: impl FnOnce(CoeusClient) -> Answer,
) -> Result<T>
where
    Answer: Future<Output = Result<T>>,
{
    let client = fleet.connect(host).await?;
    timeout(patience, question(client))
        .await
        .map_err(|_| silence(patience))?
}

fn silence(patience: Duration) -> eyre::Report {
    eyre!("no answer within {}s", patience.as_secs())
}

/// the machine's job for an order it took before, refused if that order was
/// for something else
async fn known(fleet: &Fleet, host: &Hostname, id: JobId, order: &Order) -> Result<ControlOutcome> {
    let job = ask(fleet, host, ANSWER, |client| async move {
        let mut log = client.attach(JobSelector::Id(id), 0, None).await?;
        match log.next().await? {
            Some(AttachmentEvent::Started(job)) => Ok(job),
            _ => Err(eyre!("job {id} did not say what it is")),
        }
    })
    .await?;

    if job.source != order.source || job.action != order.action {
        return Ok(ControlOutcome::Refused {
            detail: format!(
                "order {} was a {} of {}, job {id}",
                order.id, job.action, job.source
            ),
        });
    }
    if job.state != JobState::Queued {
        return Ok(ControlOutcome::Started { job: id.0 });
    }
    let view = ask(fleet, host, ANSWER, |mut client| async move {
        client.view().await
    });
    Ok(match view.await?.running {
        Some(running) if running.summary.id != id => ControlOutcome::Queued {
            job: id.0,
            behind: running.summary.id.0,
        },
        _ => ControlOutcome::Started { job: id.0 },
    })
}

/// a machine that answered said no; anything else is one out of reach
fn failed(error: eyre::Report) -> ControlOutcome {
    match error.downcast::<Declined>() {
        Ok(declined) => ControlOutcome::Refused {
            detail: declined.message,
        },
        Err(error) => ControlOutcome::Unreachable {
            detail: Unreach::of(error).to_string(),
        },
    }
}
