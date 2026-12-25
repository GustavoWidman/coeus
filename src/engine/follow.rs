use std::{collections::VecDeque, ops::Not};

use eyre::{Result, bail};
use tokio::sync::{mpsc, watch};

use super::{
    SystemFacts,
    lookout::{Ask, Lookout},
};
use crate::{
    common::model::{
        Action, Follow, JobState, JobSummary, Outcome, Pinned, Source, Timestamp, valid_ref,
    },
    config::FollowSettings,
    nix::FlakeRepo,
};

/// keeps a machine on a git ref without anyone ordering it: a machine that
/// was off or asleep through a rollout catches up when it comes back.
///
/// it catches up when the ref points at a commit newer than the machine's last
/// deployment, so a hand-ordered deploy of something else holds until the
/// fleet moves on.
pub(super) struct Follower {
    git_ref: String,
    /// what the ref pointed at when last looked up
    latest: watch::Receiver<Option<Pinned>>,
    asks: mpsc::UnboundedSender<Ask>,
}

/// the machine's last successful deployment
pub(crate) struct Deployed<'a> {
    /// what the job that made the running system deployed, or `None` when
    /// the machine was switched outside coeus
    pub source: Option<&'a Source>,
    pub at: Timestamp,
}

impl Follower {
    /// follows `settings.git_ref`, looking it up on a task of its own
    pub fn spawn(repo: FlakeRepo, settings: FollowSettings) -> Result<Self> {
        if !valid_ref(&settings.git_ref) {
            bail!(
                "cannot follow {:?}: not a branch or tag name",
                settings.git_ref
            );
        }

        let git_ref = settings.git_ref.clone();
        let (latest, asks) = Lookout::spawn(repo, settings, Timestamp::now());
        Ok(Self {
            git_ref,
            latest,
            asks,
        })
    }

    /// looks the ref up now rather than when the schedule says, answering
    /// `ask` with what it finds
    pub fn ask(&self, ask: Ask) {
        let _ = self.asks.send(ask);
    }

    /// a follower that saw `latest` and looks no further, for tests
    #[cfg(test)]
    pub fn seeing(git_ref: &str, latest: Option<Pinned>) -> Self {
        Self {
            git_ref: git_ref.to_owned(),
            latest: watch::channel(latest).1,
            asks: mpsc::unbounded_channel().0,
        }
    }

    /// the source to deploy to catch up, if the machine is behind
    pub fn behind(&self, deployed: Option<&Deployed<'_>>) -> Option<Source> {
        let latest = self.latest.borrow();
        behind(latest.as_ref()?, deployed)
    }

    pub fn state(&self, deployed: Option<&Deployed<'_>>) -> Follow {
        let latest = self.latest.borrow().clone();
        Follow {
            git_ref: self.git_ref.clone(),
            paused: latest
                .as_ref()
                .is_some_and(|latest| paused(latest, deployed)),
            latest,
        }
    }
}

/// the newest job that left the machine running what it runs now, or the
/// last switch when someone switched it outside coeus. a boot counts once
/// the machine rebooted into its system.
pub(crate) fn deployed<'a>(
    recent: &'a VecDeque<JobSummary>,
    facts: &SystemFacts,
) -> Option<Deployed<'a>> {
    let by_coeus = recent
        .iter()
        .filter(|job| {
            (job.action.activates() || job.action == Action::Boot) && job.toplevel.is_some()
        })
        .find(|job| {
            job.toplevel == facts.current
                && matches!(
                    job.state,
                    JobState::Finished(Outcome::Succeeded | Outcome::UpToDate)
                )
        })
        .map(|job| Deployed {
            source: Some(&job.source),
            at: job.finished_at.unwrap_or(job.ordered_at),
        });

    by_coeus.or_else(|| facts.switched_at.map(|at| Deployed { source: None, at }))
}

/// what a machine that last deployed `deployed` deploys to catch up with
/// `latest`, if it is behind
pub(crate) fn behind(latest: &Pinned, deployed: Option<&Deployed<'_>>) -> Option<Source> {
    holds(latest, deployed).not().then(|| latest.clone().into())
}

/// whether something else deployed since keeps a machine off `latest`
pub(crate) fn paused(latest: &Pinned, deployed: Option<&Deployed<'_>>) -> bool {
    holds(latest, deployed) && deployed.is_some_and(|deployed| !runs(latest, deployed.source))
}

fn holds(latest: &Pinned, deployed: Option<&Deployed<'_>>) -> bool {
    deployed
        .is_some_and(|deployed| runs(latest, deployed.source) || latest.committed_at <= deployed.at)
}

fn runs(latest: &Pinned, source: Option<&Source>) -> bool {
    matches!(source, Some(Source::Git { rev, .. }) if *rev == latest.rev)
}
