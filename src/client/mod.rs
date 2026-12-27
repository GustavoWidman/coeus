//! the CLI's side of the protocol: one connection per daemon, typed
//! conversations, and the fleet of them

mod declined;
mod doctor;
mod fleet;
mod origin;
mod snapshot;
mod stream;
mod tailnet;
mod targets;

#[cfg(test)]
mod test;

use std::{io::ErrorKind, time::Duration};

use colored::Colorize;
use eyre::{Result, eyre};
use log::debug;
use tokio::{
    net::{TcpStream, lookup_host},
    time::timeout,
};

pub use declined::{Declined, Outdated};
pub use doctor::{Checkup, Finding, Severity};
pub use fleet::{Fleet, FleetEvent, Link, Unreach};
pub use origin::detect_origin;
pub use snapshot::Snapshot;
pub use stream::{Attachment, AttachmentEvent};
pub use tailnet::{Offline, Tailnet, tailscale};
pub use targets::Targets;

use crate::{
    common::{
        model::{
            Admission, CancelReport, Commit, CommitSha, Freeze, FreezeId, FreezeReport, Generation,
            HostInfo, JobSelector, JobSummary, MachineView, Order, Origin, Pinned, Rejection,
            Vitals,
        },
        proto::{
            AttachRequest, CancelRequest, CatchUpRequest, CommitsRequest, DeployRequest,
            ExtendRequest, FreezeRequest, GenerationsRequest, HistoryRequest, Packet,
            RebootRequest, ResolveRequest, TerminalSize, ThawRequest, UploadBegin, UploadChunk,
            VitalsRequest, WatchRequest,
        },
        stream::EncryptedStream,
    },
    config::{ClientSettings, Endpoint, Key},
};

/// one connection to one daemon. every method is one conversation; the
/// streaming ones consume the connection.
pub struct CoeusClient {
    stream: EncryptedStream,
    host: HostInfo,
}

impl CoeusClient {
    /// connects to the daemon at `endpoint`, or says why it cannot
    pub async fn connect(
        settings: &ClientSettings,
        endpoint: &Endpoint,
        key: &Key,
    ) -> Result<Self, Unreach> {
        let failed = |error: &dyn std::fmt::Display| Unreach::Failed(error.to_string());
        let attempt = async {
            let address = lookup_host((endpoint.host.as_str(), endpoint.port))
                .await
                .map_err(|error| failed(&error))?
                .next()
                .ok_or_else(|| failed(&format!("{} does not resolve", endpoint.host)))?;
            let stream = TcpStream::connect(address).await.map_err(connect_error)?;

            EncryptedStream::connect(stream, key.as_bytes())
                .await
                .map_err(|error| Unreach::Refused(format!("{error:#}")))
        };

        let (stream, hello) = timeout(settings.connect_timeout, attempt)
            .await
            .map_err(|_| failed(&format!("no answer within {:?}", settings.connect_timeout)))??;

        debug!("connected to {}", hello.host.hostname.to_string().magenta());
        Ok(Self {
            stream,
            host: hello.host,
        })
    }

    /// the machine on the other end, as its daemon introduced itself
    pub const fn host(&self) -> &HostInfo {
        &self.host
    }

    pub async fn deploy(&mut self, order: Order) -> Result<Result<Admission, Rejection>> {
        match self.ask(DeployRequest { order }).await? {
            Packet::DeployAccepted(accepted) => Ok(Ok(accepted.admission)),
            Packet::DeployRejected(rejected) => Ok(Err(rejected.rejection)),
            other => unexpected(other),
        }
    }

    pub async fn cancel(&mut self, job: JobSelector) -> Result<CancelReport> {
        match self.ask(CancelRequest { job }).await? {
            Packet::CancelResponse(response) => Ok(response.report),
            other => unexpected(other),
        }
    }

    pub async fn resolve(&mut self, git_ref: &str) -> Result<Pinned> {
        let request = ResolveRequest {
            git_ref: git_ref.to_owned(),
        };
        match self.ask(request).await? {
            Packet::ResolveResponse(response) => Ok(response.pinned),
            other => unexpected(other),
        }
    }

    /// has the machine look up the ref it follows now, for where it points.
    /// the machine catches up on its own if it is behind.
    pub async fn catch_up(&mut self) -> Result<Pinned> {
        match self.ask(CatchUpRequest {}).await? {
            Packet::CatchUpResponse(response) => Ok(response.pinned),
            other => unexpected(other),
        }
    }

    /// newest first
    pub async fn history(&mut self, limit: u32) -> Result<Vec<JobSummary>> {
        match self.ask(HistoryRequest { limit }).await? {
            Packet::HistoryResponse(response) => Ok(response.jobs),
            other => unexpected(other),
        }
    }

    /// newest first
    pub async fn generations(&mut self) -> Result<Vec<Generation>> {
        match self.ask(GenerationsRequest {}).await? {
            Packet::GenerationsResponse(response) => Ok(response.generations),
            other => unexpected(other),
        }
    }

    /// how hard the machine works. fails without asking when its daemon is too
    /// old to know the question, as `commits` does.
    pub async fn vitals(&mut self) -> Result<Vitals> {
        self.require_vitals_and_commits()?;
        match self.ask(VitalsRequest {}).await? {
            Packet::VitalsResponse(response) => Ok(response.vitals),
            other => unexpected(other),
        }
    }

    /// `rev` and the commits it builds on, newest first, at most `limit` and
    /// never more than a hundred; empty when the machine has no clone that
    /// holds `rev`
    pub async fn commits(&mut self, rev: CommitSha, limit: u32) -> Result<Vec<Commit>> {
        self.require_vitals_and_commits()?;
        match self.ask(CommitsRequest { rev, limit }).await? {
            Packet::CommitsResponse(response) => Ok(response.commits),
            other => unexpected(other),
        }
    }

    fn require_vitals_and_commits(&self) -> Result<()> {
        self.require(
            self.host.answers_vitals_and_commits(),
            "reports neither vitals nor commits",
        )
    }

    fn require(&self, answers: bool, lacks: &'static str) -> Result<()> {
        if answers {
            return Ok(());
        }
        Err(Outdated {
            host: self.host.hostname.clone(),
            version: self.host.version.clone(),
            lacks,
        }
        .into())
    }

    /// has the machine refuse orders for as long as `lasts`. asking again
    /// with the same `id` finds the freeze already there.
    pub async fn freeze(
        &mut self,
        id: FreezeId,
        by: Origin,
        reason: Option<String>,
        lasts: Duration,
    ) -> Result<FreezeReport> {
        self.require_freezes()?;
        let request = FreezeRequest {
            id,
            by,
            reason,
            lasts,
        };
        match self.ask(request).await? {
            Packet::FreezeResponse(response) => Ok(response.report),
            other => unexpected(other),
        }
    }

    /// has the freeze in place, or only `id`, last at least `lasts` from now
    pub async fn extend(&mut self, id: Option<FreezeId>, lasts: Duration) -> Result<FreezeReport> {
        self.require_freezes()?;
        match self.ask(ExtendRequest { id, lasts }).await? {
            Packet::FreezeResponse(response) => Ok(response.report),
            other => unexpected(other),
        }
    }

    /// ends the freeze in place, or only `id`, for the one that ended
    pub async fn thaw(&mut self, id: Option<FreezeId>) -> Result<Option<Freeze>> {
        self.require_freezes()?;
        match self.ask(ThawRequest { id }).await? {
            Packet::ThawResponse(response) => Ok(response.lifted),
            other => unexpected(other),
        }
    }

    fn require_freezes(&self) -> Result<()> {
        self.require(self.host.answers_freezes(), "cannot be frozen")
    }

    pub async fn reboot(&mut self) -> Result<()> {
        match self.ask(RebootRequest {}).await? {
            Packet::Ack(_) => Ok(()),
            other => unexpected(other),
        }
    }

    /// sends a working tree for a later `Source::Snapshot`; a daemon that
    /// already has it answers right away
    pub async fn upload(&mut self, snapshot: &Snapshot) -> Result<()> {
        const CHUNK: usize = 48 * 1024;
        let size = snapshot.nar.len() as u64;

        let offset = match self
            .ask(UploadBegin {
                nar_hash: snapshot.nar_hash.clone(),
                size,
            })
            .await?
        {
            Packet::UploadReady(ready) => ready.offset.min(size) as usize,
            other => return unexpected(other),
        };

        for chunk in snapshot.nar[offset..].chunks(CHUNK) {
            self.stream
                .send(UploadChunk {
                    data: chunk.to_vec(),
                })
                .await?;
        }

        match self.stream.recv().await? {
            Some(Packet::UploadDone(_)) => Ok(()),
            Some(Packet::Error(error)) => Err(eyre!("{}: {}", self.host.hostname, error.message)),
            Some(other) => unexpected(other),
            None => Err(eyre!("{} closed the connection", self.host.hostname)),
        }
    }

    /// the machine's view right now
    pub async fn view(&mut self) -> Result<MachineView> {
        match self.ask(WatchRequest { follow: false }).await? {
            Packet::MachineUpdate(update) => Ok(update.view),
            other => unexpected(other),
        }
    }

    /// the machine's view, every time it changes, until the connection drops
    pub async fn watch(mut self) -> Result<stream::Views> {
        self.stream.send(WatchRequest { follow: true }).await?;
        Ok(stream::Views::new(self.stream))
    }

    /// a job's log from `from`, live until the job finishes; with a
    /// `terminal`, drawn by the machine's nom at that size when it can
    pub async fn attach(
        mut self,
        job: JobSelector,
        from: u64,
        terminal: Option<TerminalSize>,
    ) -> Result<Attachment> {
        self.stream
            .send(AttachRequest {
                job,
                from,
                terminal,
            })
            .await?;
        Ok(Attachment::new(self.stream))
    }

    async fn ask(&mut self, request: impl Into<Packet>) -> Result<Packet> {
        self.stream.send(request).await?;
        match self.stream.recv().await? {
            Some(Packet::Error(error)) => Err(Declined {
                host: self.host.hostname.clone(),
                message: error.message,
            }
            .into()),
            Some(packet) => Ok(packet),
            None => Err(eyre!("{} closed the connection", self.host.hostname)),
        }
    }
}

fn unexpected<T>(packet: Packet) -> Result<T> {
    Err(eyre!(
        "the daemon answered with an unexpected packet {:#06x}",
        packet.kind()
    ))
}

/// why a tcp connect to a machine failed. a port whose listener just closed
/// can answer with a reset rather than a refusal; both turn the client away.
fn connect_error(error: std::io::Error) -> Unreach {
    match error.kind() {
        ErrorKind::ConnectionRefused
        | ErrorKind::ConnectionReset
        | ErrorKind::ConnectionAborted => Unreach::Refused(error.to_string()),
        _ => Unreach::Failed(error.to_string()),
    }
}
