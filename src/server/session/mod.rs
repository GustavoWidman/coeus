mod draw;

use std::time::Duration;

use eyre::{Result, eyre};
use log::{debug, warn};
use tokio::time::sleep;

use super::{fit::Fit, nom::Nom};
use crate::{
    common::{
        model::{
            AttachFrame, FreezeReport, JobEvent, JobSelector, NarHash, Order, Timestamp, valid_ref,
        },
        proto::{
            Ack, AttachBatch, AttachEnded, AttachStarted, CancelResponse, CatchUpResponse,
            CommitsResponse, DeployAccepted, DeployRejected, Error, FreezeResponse,
            GenerationsResponse, HistoryResponse, MachineUpdate, Packet, ResolveResponse, Role,
            TerminalSize, ThawResponse, UploadDone, UploadReady, VitalsResponse,
        },
        stream::EncryptedStream,
    },
    engine::{EngineHandle, Host},
    job::LogItem,
    ui::describe,
};

/// one client connection: a sequence of conversations, the last of which
/// may be a watch or an attach that streams until either side hangs up
pub(super) struct Session<H: Host> {
    stream: EncryptedStream,
    role: Role,
    engine: EngineHandle<H>,
}

impl<H: Host> Session<H> {
    /// the most a batch collects before sending, leaving room for one
    /// maximal log line within a single frame
    const BATCH: usize = 24 * 1024;
    const WATCH_INTERVAL: Duration = Duration::from_millis(100);
    const CAUGHT_UP: Duration = Duration::from_millis(150);

    pub const fn new(stream: EncryptedStream, role: Role, engine: EngineHandle<H>) -> Self {
        Self {
            stream,
            role,
            engine,
        }
    }

    pub async fn run(mut self) -> Result<()> {
        while let Some(packet) = self.stream.recv().await? {
            debug!("{} asks for {:#06x}", self.stream.peer(), packet.kind());

            if !self.role.allows(&packet) {
                self.refuse("this key may only read".into()).await?;
                continue;
            }

            match packet {
                Packet::DeployRequest(request) => self.deploy(request.order).await?,
                Packet::CancelRequest(request) => {
                    let report = self.engine.cancel(request.job).await?;
                    self.stream.send(CancelResponse { report }).await?;
                }
                Packet::ResolveRequest(request) if !valid_ref(&request.git_ref) => {
                    self.refuse(format!("{:?} is not a branch or tag name", request.git_ref))
                        .await?
                }
                Packet::ResolveRequest(request) => {
                    match self.engine.resolve(&request.git_ref).await {
                        Ok(pinned) => self.stream.send(ResolveResponse { pinned }).await?,
                        Err(error) => self.refuse(error.to_string()).await?,
                    }
                }
                Packet::CatchUpRequest(_) => match self.engine.catch_up().await? {
                    Ok(pinned) => self.stream.send(CatchUpResponse { pinned }).await?,
                    Err(error) => self.refuse(error).await?,
                },
                Packet::FreezeRequest(request) => {
                    let report = self
                        .engine
                        .freeze(request.id, request.by, request.reason, request.lasts)
                        .await;
                    self.report(report).await?
                }
                Packet::ExtendRequest(request) => {
                    let report = self.engine.extend(request.id, request.lasts).await;
                    self.report(report).await?
                }
                Packet::ThawRequest(request) => match self.engine.thaw(request.id).await {
                    Ok(lifted) => self.stream.send(ThawResponse { lifted }).await?,
                    Err(error) => self.refuse(format!("{error:#}")).await?,
                },
                Packet::HistoryRequest(request) => {
                    let jobs = self.engine.history(request.limit as usize).await?;
                    let jobs = jobs.into_iter().map(Fit::fit).collect();
                    self.stream.send(HistoryResponse { jobs }).await?;
                }
                Packet::GenerationsRequest(_) => match self.engine.generations().await {
                    Ok(generations) => {
                        self.stream
                            .send(GenerationsResponse { generations })
                            .await?
                    }
                    Err(error) => self.refuse(error.to_string()).await?,
                },
                Packet::VitalsRequest(_) => match self.engine.vitals().await {
                    Ok(vitals) => self.stream.send(VitalsResponse { vitals }).await?,
                    Err(error) => self.refuse(error.to_string()).await?,
                },
                Packet::CommitsRequest(request) => {
                    let limit = (request.limit as usize).min(CommitsResponse::MAX);
                    match self.engine.commits(request.rev, limit).await {
                        Ok(commits) => {
                            let commits = commits.into_iter().map(Fit::fit).collect();
                            self.stream.send(CommitsResponse { commits }).await?
                        }
                        Err(error) => self.refuse(error.to_string()).await?,
                    }
                }
                Packet::RebootRequest(_) => self.reboot().await?,
                Packet::WatchRequest(request) if request.follow => return self.watch().await,
                Packet::WatchRequest(_) => {
                    let view = self.engine.watch().borrow().clone().fit();
                    self.stream.send(MachineUpdate { view }).await?;
                }
                Packet::AttachRequest(request) => {
                    return self
                        .attach(request.job, request.from, request.terminal)
                        .await;
                }
                Packet::UploadBegin(begin) => self.upload(begin.nar_hash, begin.size).await?,
                other => {
                    self.refuse(format!("unexpected packet {:#06x}", other.kind()))
                        .await?
                }
            }
        }

        Ok(())
    }

    async fn deploy(&mut self, order: Order) -> Result<()> {
        match self.engine.deploy(order).await? {
            Ok(admission) => self.stream.send(DeployAccepted { admission }).await,
            Err(rejection) => self.stream.send(DeployRejected { rejection }).await,
        }
    }

    async fn report(&mut self, report: Result<FreezeReport>) -> Result<()> {
        match report {
            Ok(report) => self.stream.send(FreezeResponse { report }).await,
            Err(error) => self.refuse(format!("{error:#}")).await,
        }
    }

    async fn reboot(&mut self) -> Result<()> {
        let view = self.engine.watch().borrow().clone();
        if let Some(freeze) = &view.frozen {
            return self
                .refuse(describe::freeze(freeze, Timestamp::now()))
                .await;
        }

        let activating = view
            .running
            .as_ref()
            .and_then(|running| running.summary.state.phase())
            .is_some_and(|phase| !phase.is_cancellable());

        if activating {
            return self
                .refuse("a job is activating, reboot after it finishes".into())
                .await;
        }

        self.stream.send(Ack {}).await?;
        self.engine.reboot().await
    }

    /// takes a working tree for a later `Source::Snapshot`, skipping the
    /// transfer when the daemon already has it
    async fn upload(&mut self, hash: NarHash, size: u64) -> Result<()> {
        let snapshots = self.engine.snapshots().clone();

        if snapshots.has(&hash) {
            self.stream.send(UploadReady { offset: size }).await?;
            return self.stream.send(UploadDone {}).await;
        }

        let mut receiving = match snapshots.receive(hash, size).await {
            Ok(receiving) => receiving,
            Err(error) => return self.refuse(error.to_string()).await,
        };
        self.stream.send(UploadReady { offset: 0 }).await?;

        let mut complete = size == 0;
        while !complete {
            match self.stream.recv().await? {
                Some(Packet::UploadChunk(chunk)) => complete = receiving.write(&chunk.data).await?,
                _ => return Err(eyre!("the upload ended early")),
            }
        }

        match receiving.finish(&snapshots).await {
            Ok(()) => self.stream.send(UploadDone {}).await,
            Err(error) => self.refuse(error.to_string()).await,
        }
    }

    async fn refuse(&mut self, message: String) -> Result<()> {
        self.stream.send(Error { message }).await
    }

    /// pushes the machine's view whenever it changes, at most ten times a
    /// second; a slow client skips intermediate views instead of queuing them
    async fn watch(mut self) -> Result<()> {
        let mut views = self.engine.watch();
        let (reader, writer) = self.stream.split();

        loop {
            let view = views.borrow_and_update().clone().fit();
            writer.send(MachineUpdate { view }).await?;

            tokio::select! {
                _ = sleep(Self::WATCH_INTERVAL) => {}
                _ = reader.recv() => return Ok(()),
            }

            tokio::select! {
                changed = views.changed() => if changed.is_err() { return Ok(()) },
                _ = reader.recv() => return Ok(()),
            }
        }
    }

    /// streams a job's log until its terminal event: drawn by nom at the
    /// size of the client's `terminal` when it has one and nom runs here,
    /// else as frames from `from`
    async fn attach(
        mut self,
        selector: JobSelector,
        from: u64,
        terminal: Option<TerminalSize>,
    ) -> Result<()> {
        let Some((summary, dir)) = self.engine.locate(selector) else {
            return self.refuse("no such job".into()).await;
        };

        let job = summary.id;
        // a finished job may have lost its log, or the end of it; what is
        // left is all there will be
        let mut over = summary.state.outcome().cloned();
        self.stream
            .send(AttachStarted { job: summary.fit() })
            .await?;

        let (reader, writer) = self.stream.split();
        let log = dir.log();

        while !log.exists() {
            if let Some(outcome) = over {
                return writer.send(AttachEnded { job, outcome }).await;
            }
            tokio::select! {
                _ = sleep(Self::CAUGHT_UP) => {}
                _ = reader.recv() => return Ok(()),
            }
        }

        if let Some(size) = terminal {
            match Nom::spawn(size) {
                Ok((nom, input)) => {
                    debug!("drawing job {job} at {}x{}", size.columns, size.rows);
                    return draw::draw(reader, writer, job, log, nom, input).await;
                }
                Err(error) => warn!("cannot draw attaches with nom, sending logs instead: {error}"),
            }
        }

        let mut lines = log.reader(from).await?;
        loop {
            let mut frames = Vec::new();
            let mut size = 0;
            let mut outcome = None;

            while size < Self::BATCH && outcome.is_none() {
                match lines.next(Self::BATCH - size).await? {
                    Some(LogItem::Nix(bytes)) => {
                        size += bytes.len();
                        frames.push(AttachFrame::Nix(bytes));
                    }
                    Some(LogItem::Event(event)) => {
                        if let JobEvent::Finished(finished) = &event.event {
                            outcome = Some(finished.clone());
                        }
                        size += 256;
                        frames.push(AttachFrame::Event(event));
                    }
                    None => break,
                }
            }

            if !frames.is_empty() {
                let end = lines.offset();
                writer.send(AttachBatch { frames, end }).await?;
            }

            if let Some(outcome) = outcome {
                return writer.send(AttachEnded { job, outcome }).await;
            }

            if size == 0 {
                if let Some(outcome) = over {
                    return writer.send(AttachEnded { job, outcome }).await;
                }
                // written after the log's last event, which is still to be read
                over = dir
                    .summary()?
                    .and_then(|summary| summary.state.outcome().cloned());
                if over.is_some() {
                    continue;
                }
                tokio::select! {
                    _ = sleep(Self::CAUGHT_UP) => {}
                    _ = reader.recv() => return Ok(()),
                }
            }
        }
    }
}
