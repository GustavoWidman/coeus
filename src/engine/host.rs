use std::future::Future;

use eyre::Result;

use crate::{
    common::model::{Action, Commit, CommitSha, FdaStatus, Generation, HostInfo, JobId, Vitals},
    job::JobDir,
    platform::SystemFacts,
};

/// what the engine needs from the machine it runs on
pub trait Host: Send + Sync + 'static {
    fn info(&self) -> &HostInfo;

    /// whether this platform can carry out `action` at all
    fn supports(&self, action: Action) -> bool;

    fn facts(&self) -> impl Future<Output = Result<SystemFacts>> + Send;

    /// newest first
    fn generations(&self) -> impl Future<Output = Result<Vec<Generation>>> + Send;

    /// how hard the machine works
    fn vitals(&self) -> impl Future<Output = Result<Vitals>> + Send;

    /// `rev` and what it builds on, newest first, as far as nix's clones here
    /// tell; empty when none of them holds it
    fn commits(
        &self,
        rev: CommitSha,
        limit: usize,
    ) -> impl Future<Output = Result<Vec<Commit>>> + Send;

    /// starts a runner for the job outside coeusd's own lifetime; a runner
    /// already running for it is not an error
    fn spawn_runner(&self, dir: &JobDir) -> impl Future<Output = Result<()>> + Send;

    /// cleans up whatever the platform kept around for a finished runner
    fn release_runner(&self, id: JobId) -> impl Future<Output = Result<()>> + Send;

    fn probe_fda(&self) -> impl Future<Output = FdaStatus> + Send;

    fn reboot(&self) -> impl Future<Output = Result<()>> + Send;
}
