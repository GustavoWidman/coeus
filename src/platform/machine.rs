use std::{
    ffi::OsString,
    fs,
    path::PathBuf,
    time::{Duration, Instant},
};

use eyre::{Result, WrapErr, bail};
use log::warn;
use tokio::process::Command;

use super::{
    SystemFacts, SystemRoot,
    launcher::{Launcher, Task},
    vitals::Meter,
};
use crate::{
    common::model::{
        Action, Commit, CommitSha, FdaStatus, Generation, HostInfo, JobId, Platform, Vitals,
    },
    config::DaemonSettings,
    engine::Host,
    job::JobDir,
    nix::GitCache,
};

/// the machine coeusd runs on: what it is, what it runs, and how coeusd
/// starts the runners that change it
#[derive(Clone, Debug)]
pub struct Machine {
    host: HostInfo,
    system: SystemRoot,
    launcher: Launcher,
    state_dir: PathBuf,
    /// this coeusd's own binary, so a job runs on the version that admitted it
    exe: PathBuf,
    meter: Meter,
    clones: GitCache,
}

impl Machine {
    const PROBE_TIMEOUT: Duration = Duration::from_secs(10);

    pub fn new(settings: &DaemonSettings) -> Result<Self> {
        let host = HostInfo::detect(settings.hostname.clone())?;
        let exe = std::env::current_exe()?
            .canonicalize()
            .wrap_err("failed to locate the coeusd binary")?;

        let launcher = Launcher::new(host.platform, &settings.launcher, &settings.state_dir, &exe)?;

        Ok(Self {
            host,
            system: SystemRoot::default(),
            launcher,
            state_dir: settings.state_dir.clone(),
            exe,
            meter: Meter::default(),
            clones: GitCache::of_nix(),
        })
    }

    async fn probe(&self) -> Result<bool> {
        let verdict = self.state_dir.join("fda");
        match fs::remove_file(&verdict) {
            Err(error) if error.kind() != std::io::ErrorKind::NotFound => return Err(error.into()),
            _ => {}
        }

        let command = self.command("probe", verdict.as_os_str().to_owned());
        let log = self.state_dir.join("launchd/probe.log");
        self.launcher.start(Task::Probe, &command, &log).await?;

        let started = Instant::now();
        let answer = loop {
            if let Ok(answer) = fs::read_to_string(&verdict) {
                break Ok(answer.trim() == "granted");
            }
            if started.elapsed() > Self::PROBE_TIMEOUT {
                break Err(eyre::eyre!(
                    "the probe did not answer within {:?}",
                    Self::PROBE_TIMEOUT
                ));
            }
            tokio::time::sleep(Duration::from_millis(100)).await;
        };

        self.launcher.release(Task::Probe).await?;
        answer
    }

    fn command(&self, subcommand: &str, argument: OsString) -> Vec<OsString> {
        vec![self.exe.clone().into(), subcommand.into(), argument]
    }
}

impl Host for Machine {
    fn info(&self) -> &HostInfo {
        &self.host
    }

    fn supports(&self, action: Action) -> bool {
        self.host.platform.supports(action)
    }

    async fn facts(&self) -> Result<SystemFacts> {
        Ok(self.system.facts(self.host.platform))
    }

    /// newest first
    async fn generations(&self) -> Result<Vec<Generation>> {
        self.system.generations()
    }

    async fn vitals(&self) -> Result<Vitals> {
        self.meter.read().await
    }

    async fn commits(&self, rev: CommitSha, limit: usize) -> Result<Vec<Commit>> {
        self.clones.log(rev, limit).await
    }

    /// starts `coeusd run <dir>` detached from coeusd; a runner already running
    /// for the job is left alone
    async fn spawn_runner(&self, dir: &JobDir) -> Result<()> {
        self.launcher.run_job(&self.exe, dir).await
    }

    async fn release_runner(&self, id: JobId) -> Result<()> {
        self.launcher.release(Task::Job(id)).await
    }

    /// whether runners can activate nix-darwin, asked of a probe started the
    /// way runners are, so it holds exactly the grant they would
    async fn probe_fda(&self) -> FdaStatus {
        if self.host.platform != Platform::Darwin {
            return FdaStatus::NotApplicable;
        }

        match self.probe().await {
            Ok(true) => FdaStatus::Granted,
            Ok(false) => FdaStatus::Missing,
            Err(error) => {
                warn!("failed to probe Full Disk Access: {error:#}");
                FdaStatus::Missing
            }
        }
    }

    async fn reboot(&self) -> Result<()> {
        let (program, args): (&str, &[&str]) = match self.host.platform {
            Platform::NixOs => ("systemctl", &["reboot"]),
            Platform::Darwin => ("/sbin/shutdown", &["-r", "now"]),
        };

        let status = Command::new(program).args(args).status().await?;
        if !status.success() {
            bail!("{program} failed with {status}");
        }
        Ok(())
    }
}
