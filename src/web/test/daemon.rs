//! a coeusd of one machine, called harbor, that only sends job logs: the
//! ones a test writes, counting how often and from where it is asked

use std::{
    collections::BTreeMap,
    sync::{Arc, Mutex},
};

use tokio::sync::watch;

use super::{host, job};
use crate::{
    client::{Fleet, Tailnet, Targets},
    common::{
        model::{AttachFrame, HostInfo, JobEvent, JobSelector, JobState, Outcome, Platform},
        proto::{AttachBatch, AttachEnded, AttachStarted, Error, Packet, Role},
        stream::{EncryptedListener, EncryptedStream},
    },
    config::{ClientSettings, HostEntry, Key},
    web::source::Source,
};

pub struct Daemon {
    logs: Arc<Mutex<BTreeMap<u64, Vec<AttachFrame>>>>,
    /// how jobs ended whose logs do not say, and whether harbor says so once
    /// it sent all of the log
    over: Arc<Mutex<BTreeMap<u64, (Outcome, bool)>>>,
    /// the job and offset of every attach
    asked: Arc<Mutex<Vec<(u64, u64)>>>,
    changed: watch::Sender<()>,
    /// raised to hang up on every attach
    hung_up: watch::Sender<u32>,
    port: u16,
    key: Key,
}

impl Daemon {
    /// frames one batch holds; many jobs' worth of lines take many batches
    const BATCH: usize = 100;

    pub async fn start() -> Self {
        let key = Key::generate();
        let listener = EncryptedListener::bind(
            "127.0.0.1:0".parse().unwrap(),
            vec![(Role::Read, *key.as_bytes())],
            HostInfo {
                hostname: host("harbor"),
                platform: Platform::NixOs,
                system: "x86_64-linux".into(),
                version: "0.23.0".into(),
            },
        )
        .await
        .unwrap();
        let daemon = Self {
            logs: Arc::default(),
            over: Arc::default(),
            asked: Arc::default(),
            changed: watch::Sender::new(()),
            hung_up: watch::Sender::new(0),
            port: listener.local_addr().unwrap().port(),
            key,
        };

        let (logs, asked) = (daemon.logs.clone(), daemon.asked.clone());
        let over = daemon.over.clone();
        let (changed, hung_up) = (daemon.changed.clone(), daemon.hung_up.clone());
        tokio::spawn(async move {
            while let Ok((stream, _)) = listener.accept().await {
                let serving = serve(
                    stream,
                    logs.clone(),
                    over.clone(),
                    asked.clone(),
                    changed.subscribe(),
                );
                let mut hung_up = hung_up.subscribe();
                tokio::spawn(async move {
                    tokio::select! {
                        () = serving => {}
                        _ = hung_up.changed() => {}
                    }
                });
            }
        });
        daemon
    }

    pub fn source(&self) -> Source {
        Source::Live(self.fleet(self.port))
    }

    /// harbor as it is reached at `port`
    pub fn fleet(&self, port: u16) -> Fleet {
        let mut settings = ClientSettings::default();
        settings.hosts.insert(
            host("harbor"),
            HostEntry {
                address: Some("127.0.0.1".into()),
                port: Some(port),
                tags: Vec::new(),
            },
        );
        let targets = Targets::select(&["@all".to_owned()], &settings).unwrap();
        Fleet::new(settings, self.key.clone(), targets).seeing(Tailnet::default())
    }

    /// adds to job `job`'s log
    pub fn write(&self, job: u64, frames: impl IntoIterator<Item = AttachFrame>) {
        self.logs
            .lock()
            .unwrap()
            .entry(job)
            .or_default()
            .extend(frames);
        self.changed.send_replace(());
    }

    /// job `job` ended with `outcome`, which its log does not say; harbor
    /// `tells` that the log is over, or falls silent
    pub fn cut_short(&self, job: u64, outcome: Outcome, tells: bool) {
        self.over.lock().unwrap().insert(job, (outcome, tells));
    }

    /// drops every connection, as a daemon that restarts does
    pub fn hang_up(&self) {
        self.hung_up.send_modify(|times| *times += 1);
    }

    pub fn asked(&self) -> Vec<(u64, u64)> {
        self.asked.lock().unwrap().clone()
    }
}

/// answers one attach until its job ends
async fn serve(
    mut stream: EncryptedStream,
    logs: Arc<Mutex<BTreeMap<u64, Vec<AttachFrame>>>>,
    over: Arc<Mutex<BTreeMap<u64, (Outcome, bool)>>>,
    asked: Arc<Mutex<Vec<(u64, u64)>>>,
    mut changed: watch::Receiver<()>,
) {
    let Ok(Some(Packet::AttachRequest(request))) = stream.recv().await else {
        return;
    };
    let JobSelector::Id(id) = request.job else {
        return;
    };
    asked.lock().unwrap().push((id.0, request.from));
    if !logs.lock().unwrap().contains_key(&id.0) {
        let message = "no such job".to_owned();
        let _ = stream.send(Error { message }).await;
        return;
    }

    let over = over.lock().unwrap().get(&id.0).cloned();
    let state = over.as_ref().map_or(JobState::Queued, |(outcome, _)| {
        JobState::Finished(outcome.clone())
    });
    let started = AttachStarted {
        job: job(id.0, 1, 0, state),
    };
    if stream.send(started).await.is_err() {
        return;
    }
    let mut from = request.from as usize;
    loop {
        changed.borrow_and_update();
        let frames: Vec<AttachFrame> = {
            let logs = logs.lock().unwrap();
            let log = &logs[&id.0];
            log[from..log.len().min(from + Daemon::BATCH)].to_vec()
        };
        if frames.is_empty() {
            if let Some((outcome, true)) = over {
                let _ = stream.send(AttachEnded { job: id, outcome }).await;
                return;
            }
            if changed.changed().await.is_err() {
                return;
            }
            continue;
        }

        from += frames.len();
        let outcome = frames.iter().find_map(|frame| match frame {
            AttachFrame::Event(stamped) => match &stamped.event {
                JobEvent::Finished(outcome) => Some(outcome.clone()),
                _ => None,
            },
            AttachFrame::Nix(_) => None,
        });
        let end = from as u64;
        if stream.send(AttachBatch { frames, end }).await.is_err() {
            return;
        }
        if let Some(outcome) = outcome {
            let _ = stream.send(AttachEnded { job: id, outcome }).await;
            return;
        }
    }
}
