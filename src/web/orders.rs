//! where the app's orders go, and what each machine makes of them. every
//! answer is one a card can show: a machine that says no, or nothing, is an
//! outcome like any other.

use std::{future::Future, sync::Arc, time::Duration};

use eyre::{Result, eyre};
use futures_util::{StreamExt, stream::FuturesUnordered};
use tokio::time::timeout;

use super::{fixture::Fixture, view::ControlOutcome};
use crate::{
    client::{AttachmentEvent, CoeusClient, Declined, Fleet, Outdated, Unreach},
    common::model::{
        Admission, CancelReport, Freeze, FreezeId, FreezeReport, Hostname, JobId, JobSelector,
        JobState, JobSummary, Order, OrderId, Origin, Pinned, Placement, Rejection, Source,
        Timestamp,
    },
    ui::describe,
};

/// the machines orders are placed on
#[derive(Clone)]
pub enum Orders {
    /// every machine's coeusd, reached with the fleet key
    Live(Fleet),
    /// a simulated fleet, which answers as those would
    Fixture(Arc<Fixture>),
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
    pub fn hosts(&self) -> Vec<Hostname> {
        match self {
            Self::Live(fleet) => fleet.hosts().to_vec(),
            Self::Fixture(fixture) => fixture.hosts(),
        }
    }

    /// raised whenever the machines forgot every order: a simulated fleet
    /// does when its clock moves back, real machines never do
    pub fn era(&self) -> u64 {
        match self {
            Self::Live(_) => 0,
            Self::Fixture(fixture) => fixture.era(),
        }
    }

    /// what `order` deploys, if any machine that answers at once has a job
    /// for it: another serving host may have placed it already
    pub async fn source_of(&self, order: OrderId) -> Option<Source> {
        let source = |jobs: Vec<JobSummary>| {
            let mut jobs = jobs.into_iter();
            jobs.find(|job| job.order == order).map(|job| job.source)
        };
        let fleet = match self {
            Self::Live(fleet) => fleet,
            Self::Fixture(fixture) => {
                let mut hosts = fixture.hosts().into_iter();
                return hosts.find_map(|host| source(fixture.history(&host, NEWEST).ok()?));
            }
        };
        let mut looks: FuturesUnordered<_> = fleet
            .hosts()
            .iter()
            .map(|host| async move {
                let newest = ask(fleet, host, GLANCE, |mut client| async move {
                    client.history(NEWEST).await
                });
                source(timeout(GLANCE, newest).await.ok()?.ok()?)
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
        let pinned = match self {
            Self::Live(fleet) => timeout(RESOLVE, fleet.pin(hosts, git_ref)).await,
            Self::Fixture(fixture) => Ok(fixture.pin(hosts, git_ref)),
        };
        match pinned {
            Ok(Ok(pinned)) => Ok(pinned.into()),
            Ok(Err(failures)) => Err(failures
                .into_iter()
                .map(|(host, error)| (host, self.failed(error)))
                .collect()),
            Err(_) => Err(hosts
                .iter()
                .map(|host| (host.clone(), self.failed(silence(RESOLVE))))
                .collect()),
        }
    }

    /// places `order` on `host`. a machine answers an order it knows with the
    /// job it made for it, so placing one again is harmless
    pub async fn place(&self, host: &Hostname, order: Order) -> ControlOutcome {
        let sent = order.clone();
        let placed = match self {
            Self::Live(fleet) => {
                ask(fleet, host, ANSWER, |mut client| async move {
                    client.deploy(sent).await
                })
                .await
            }
            Self::Fixture(fixture) => fixture.deploy(host, sent).await,
        };
        match placed {
            Ok(Ok(Admission { job, placement })) => match placement {
                Placement::Started => ControlOutcome::Started { job: job.0 },
                Placement::Queued { behind, .. } | Placement::Preempted { replaced: behind } => {
                    ControlOutcome::Queued {
                        job: job.0,
                        behind: behind.0,
                    }
                }
                Placement::Duplicate => {
                    let known = self.known(host, job, &order).await;
                    known.unwrap_or_else(|error| self.failed(error))
                }
            },
            Ok(Err(Rejection::Frozen(freeze))) => self.taken(&freeze),
            Ok(Err(rejection)) => ControlOutcome::Refused {
                detail: describe::rejection(&rejection),
            },
            Err(error) => self.failed(error),
        }
    }

    pub async fn cancel(&self, host: &Hostname, job: JobId) -> ControlOutcome {
        let report = match self {
            Self::Live(fleet) => {
                ask(fleet, host, ANSWER, |mut client| async move {
                    client.cancel(JobSelector::Id(job)).await
                })
                .await
            }
            Self::Fixture(fixture) => fixture.cancel(host, job).await,
        };
        match report {
            Ok(CancelReport::Withdrawn(job)) => ControlOutcome::Withdrawn { job: job.0 },
            Ok(CancelReport::Stopping(job)) => ControlOutcome::Stopping { job: job.0 },
            Ok(CancelReport::TooLate(job)) => ControlOutcome::TooLate { job: job.0 },
            Ok(CancelReport::Nothing) => ControlOutcome::Nothing,
            Err(error) => self.failed(error),
        }
    }

    /// has `host` look up the ref it follows, a git fetch
    pub async fn catch_up(&self, host: &Hostname) -> ControlOutcome {
        let pinned: Result<Pinned> = match self {
            Self::Live(fleet) => {
                ask(fleet, host, RESOLVE, |mut client| async move {
                    client.catch_up().await
                })
                .await
            }
            Self::Fixture(fixture) => fixture.catch_up(host).await,
        };
        match pinned {
            Ok(pinned) => ControlOutcome::LookedUp {
                rev: pinned.rev.to_string(),
            },
            Err(error) => self.failed(error),
        }
    }

    pub async fn reboot(&self, host: &Hostname) -> ControlOutcome {
        let taken = match self {
            Self::Live(fleet) => {
                ask(fleet, host, ANSWER, |mut client| async move {
                    client.reboot().await
                })
                .await
            }
            Self::Fixture(fixture) => fixture.reboot(host).await,
        };
        match taken {
            Ok(()) => ControlOutcome::Rebooting,
            Err(error) => self.failed(error),
        }
    }

    /// has `host` refuse orders for as long as `lasts`
    pub async fn freeze(
        &self,
        host: &Hostname,
        by: Origin,
        reason: Option<String>,
        lasts: Duration,
    ) -> ControlOutcome {
        let report = match self {
            Self::Live(fleet) => {
                ask(fleet, host, ANSWER, |mut client| async move {
                    client.freeze(FreezeId::random(), by, reason, lasts).await
                })
                .await
            }
            Self::Fixture(fixture) => fixture.freeze(host, by, reason, lasts).await,
        };
        match report {
            Ok(FreezeReport::Frozen(freeze)) => ControlOutcome::Frozen {
                until: freeze.until,
            },
            Ok(FreezeReport::Taken(freeze)) => self.taken(&freeze),
            Ok(FreezeReport::Gone) => ControlOutcome::Refused {
                detail: "it is not frozen".into(),
            },
            Err(error) => self.failed(error),
        }
    }

    /// ends the freeze `host` is under, whoever placed it
    pub async fn thaw(&self, host: &Hostname) -> ControlOutcome {
        let lifted = match self {
            Self::Live(fleet) => {
                ask(fleet, host, ANSWER, |mut client| async move {
                    client.thaw(None).await
                })
                .await
            }
            Self::Fixture(fixture) => fixture.thaw(host).await,
        };
        match lifted {
            Ok(_) => ControlOutcome::Thawed,
            Err(error) => self.failed(error),
        }
    }

    /// what a machine under `freeze` answers
    fn taken(&self, freeze: &Freeze) -> ControlOutcome {
        ControlOutcome::Refused {
            detail: describe::freeze(freeze, self.now()),
        }
    }

    /// the time where the machines are
    fn now(&self) -> Timestamp {
        match self {
            Self::Live(_) => Timestamp::now(),
            Self::Fixture(fixture) => fixture.now(),
        }
    }

    /// the machine's job for an order it took before, refused if that order
    /// was for something else
    async fn known(&self, host: &Hostname, id: JobId, order: &Order) -> Result<ControlOutcome> {
        let job = self.job(host, id).await?;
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
        Ok(match self.running(host).await? {
            Some(running) if running != id => ControlOutcome::Queued {
                job: id.0,
                behind: running.0,
            },
            _ => ControlOutcome::Started { job: id.0 },
        })
    }

    async fn job(&self, host: &Hostname, id: JobId) -> Result<JobSummary> {
        let unknown = || eyre!("job {id} did not say what it is");
        let fleet = match self {
            Self::Live(fleet) => fleet,
            Self::Fixture(fixture) => {
                let mut jobs = fixture.history(host, u32::MAX)?.into_iter();
                return jobs.find(|job| job.id == id).ok_or_else(unknown);
            }
        };
        ask(fleet, host, ANSWER, |client| async move {
            let mut log = client.attach(JobSelector::Id(id), 0, None).await?;
            match log.next().await? {
                Some(AttachmentEvent::Started(job)) => Ok(job),
                _ => Err(unknown()),
            }
        })
        .await
    }

    /// the job `host` runs
    async fn running(&self, host: &Hostname) -> Result<Option<JobId>> {
        let fleet = match self {
            Self::Live(fleet) => fleet,
            Self::Fixture(fixture) => return fixture.running(host),
        };
        let view = ask(fleet, host, ANSWER, |mut client| async move {
            client.view().await
        });
        Ok(view.await?.running.map(|running| running.summary.id))
    }

    /// a machine that answered said no, and one too old to be asked was
    /// reached all the same; anything else is one out of reach
    fn failed(&self, error: eyre::Report) -> ControlOutcome {
        if let Some(Outdated { version, lacks, .. }) = error.downcast_ref() {
            return ControlOutcome::Refused {
                detail: format!("it runs coeus {version}, which {lacks}"),
            };
        }
        let error = match error.downcast::<Declined>() {
            Ok(declined) => {
                return ControlOutcome::Refused {
                    detail: declined.message,
                };
            }
            Err(error) => error,
        };
        let detail = match Unreach::of(error) {
            // told by the clock the machine was last seen on
            Unreach::Offline(offline) => offline.describe(self.now()),
            unreach => unreach.to_string(),
        };
        ControlOutcome::Unreachable { detail }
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
