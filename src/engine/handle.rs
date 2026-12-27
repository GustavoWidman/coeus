use std::{sync::Arc, time::Duration};

use eyre::{Result, eyre};
use tokio::sync::{mpsc, oneshot, watch};

use super::{Host, Snapshots, actor::Command};
use crate::{
    common::model::{
        Admission, CancelReport, Commit, CommitSha, Freeze, FreezeId, FreezeReport, Generation,
        HostInfo, JobSelector, JobSummary, MachineView, Order, Origin, Pinned, Rejection, Vitals,
    },
    job::{JobDir, JobStore},
    nix::FlakeRepo,
};

/// the daemon's whole deployment API. cheap to clone: sessions each hold one.
pub struct EngineHandle<H: Host> {
    commands: mpsc::Sender<Command>,
    view: watch::Receiver<MachineView>,
    store: JobStore,
    host: Arc<H>,
    repo: FlakeRepo,
    snapshots: Snapshots,
}

impl<H: Host> Clone for EngineHandle<H> {
    fn clone(&self) -> Self {
        Self {
            commands: self.commands.clone(),
            view: self.view.clone(),
            store: self.store.clone(),
            host: self.host.clone(),
            repo: self.repo.clone(),
            snapshots: self.snapshots.clone(),
        }
    }
}

impl<H: Host> EngineHandle<H> {
    pub(super) fn new(
        commands: mpsc::Sender<Command>,
        view: watch::Receiver<MachineView>,
        store: JobStore,
        host: Arc<H>,
        repo: FlakeRepo,
        snapshots: Snapshots,
    ) -> Self {
        Self {
            commands,
            view,
            store,
            host,
            repo,
            snapshots,
        }
    }

    pub fn host(&self) -> &HostInfo {
        self.host.info()
    }

    pub async fn deploy(&self, order: Order) -> Result<Result<Admission, Rejection>> {
        let (reply, answer) = oneshot::channel();
        self.send(Command::Deploy { order, reply }).await?;
        Ok(answer.await?)
    }

    pub async fn cancel(&self, job: JobSelector) -> Result<CancelReport> {
        let (reply, answer) = oneshot::channel();
        self.send(Command::Cancel { job, reply }).await?;
        Ok(answer.await?)
    }

    /// looks the followed ref up now, for where it points or why it could
    /// not be looked up; the machine catches up if it is behind
    pub async fn catch_up(&self) -> Result<Result<Pinned, String>> {
        let (reply, answer) = oneshot::channel();
        self.send(Command::CatchUp { reply }).await?;
        Ok(answer.await?)
    }

    /// has the machine refuse orders for as long as `lasts`
    pub async fn freeze(
        &self,
        id: FreezeId,
        by: Origin,
        reason: Option<String>,
        lasts: Duration,
    ) -> Result<FreezeReport> {
        let (reply, answer) = oneshot::channel();
        self.send(Command::Freeze {
            id,
            by,
            reason,
            lasts,
            reply,
        })
        .await?;
        answer.await?
    }

    /// has the freeze in place, or only `id`, last at least `lasts` from now
    pub async fn extend(&self, id: Option<FreezeId>, lasts: Duration) -> Result<FreezeReport> {
        let (reply, answer) = oneshot::channel();
        self.send(Command::Extend { id, lasts, reply }).await?;
        answer.await?
    }

    /// ends the freeze in place, or only `id`, returning the one that ended
    pub async fn thaw(&self, id: Option<FreezeId>) -> Result<Option<Freeze>> {
        let (reply, answer) = oneshot::channel();
        self.send(Command::Thaw { id, reply }).await?;
        answer.await?
    }

    /// the machine's view, updated after every change
    pub fn watch(&self) -> watch::Receiver<MachineView> {
        self.view.clone()
    }

    /// the job a selector names right now, with its directory
    pub fn locate(&self, job: JobSelector) -> Option<(JobSummary, JobDir)> {
        let view = self.view.borrow();
        let summary = match job {
            JobSelector::Id(id) => view.job(id).cloned(),
            JobSelector::Current => view.latest().cloned(),
        };
        drop(view);

        let summary = summary.or_else(|| match job {
            // a job that is second in line is in no view yet
            JobSelector::Id(id) => {
                let dir = self.store.dir(id);
                let waiting = || dir.queued().ok().map(|view| view.summary);
                dir.summary().ok().flatten().or_else(waiting)
            }
            JobSelector::Current => None,
        })?;
        let dir = self.store.dir(summary.id);
        Some((summary, dir))
    }

    /// finished and running jobs, newest first
    pub async fn history(&self, limit: usize) -> Result<Vec<JobSummary>> {
        let mut jobs = Vec::new();
        for id in self.store.list()?.into_iter().rev().take(limit) {
            if let Ok(view) = self.store.dir(id).view().await {
                jobs.push(view.summary);
            }
        }
        Ok(jobs)
    }

    pub async fn generations(&self) -> Result<Vec<Generation>> {
        self.host.generations().await
    }

    /// asks the machine itself, never the engine's task, so a deployment
    /// waits for no one who only looks
    pub async fn vitals(&self) -> Result<Vitals> {
        self.host.vitals().await
    }

    /// `rev` and what it builds on, newest first; empty when unknown here
    pub async fn commits(&self, rev: CommitSha, limit: usize) -> Result<Vec<Commit>> {
        self.host.commits(rev, limit).await
    }

    pub async fn resolve(&self, git_ref: &str) -> Result<Pinned> {
        self.repo.resolve(git_ref).await
    }

    /// where uploaded working trees go
    pub const fn snapshots(&self) -> &Snapshots {
        &self.snapshots
    }

    pub async fn reboot(&self) -> Result<()> {
        self.host.reboot().await
    }

    async fn send(&self, command: Command) -> Result<()> {
        self.commands
            .send(command)
            .await
            .map_err(|_| eyre!("the engine stopped"))
    }
}
