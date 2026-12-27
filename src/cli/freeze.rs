//! machines kept as they are for a while: for a set time, or for as long as
//! a command runs

use std::{
    collections::{HashMap, HashSet},
    convert::Infallible,
    ffi::OsString,
    future::pending,
    os::unix::process::ExitStatusExt,
    pin::pin,
    process::ExitStatus,
    time::Duration,
};

use eyre::{Report, Result};
use log::{info, warn};
use rustix::process::{Pid, Signal, kill_process};
use tokio::{
    process::{Child, Command},
    signal::unix::{self, SignalKind},
    time::sleep,
};

use super::{context::within, exit::Exit};
use crate::{
    client::{Declined, Fleet, FleetEvent, Link, Outdated, detect_origin},
    common::model::{Freeze, FreezeId, FreezeReport, Hostname, JobSummary, Timestamp},
    ui::{Theme, board::Verdict, describe, format, say},
};

/// where the lines about a freeze go: stdout, unless a command owns it
type Say = fn(String);

const OUT: Say = |line| println!("{line}");
const ERR: Say = |line| eprintln!("{line}");

/// how long a machine stays frozen for a command that was cut off from it,
/// and how often a command that runs puts that off
pub struct Lease {
    pub lasts: Duration,
    pub renewed_every: Duration,
}

impl Default for Lease {
    fn default() -> Self {
        Self {
            lasts: Duration::from_secs(10 * 60),
            renewed_every: Duration::from_secs(2 * 60),
        }
    }
}

/// freezes the machines for as long as `lasts` and waits until they are idle
pub async fn keep(fleet: &Fleet, reason: Option<String>, lasts: Duration) -> Result<Exit> {
    let (hold, mut verdicts) = Hold::place(fleet, reason, lasts, OUT).await;

    let machines = tokio::select! {
        machines = hold.idle(OUT) => machines,
        interrupted = tokio::signal::ctrl_c() => {
            interrupted?;
            let hosts: Vec<&str> = hold.fleet.hosts().iter().map(Hostname::as_str).collect();
            OUT(say::aside(format!(
                "not waiting any longer, the freeze stays in place. lift it with `coeus thaw {}`",
                hosts.join(" ")
            )));
            return Ok(Exit::Detached);
        }
    };

    for (host, freeze) in machines {
        OUT(match freeze {
            Some(freeze) => until(&host, &freeze),
            None => {
                verdicts.push(Verdict::Rejected);
                no_longer(&host)
            }
        });
    }
    Ok(Exit::of(verdicts, false))
}

/// runs `command` with every machine frozen and idle, and exits as it does.
/// it does not run unless every machine could be frozen.
pub async fn run(
    fleet: &Fleet,
    reason: Option<String>,
    command: &[OsString],
    lease: &Lease,
) -> Result<Exit> {
    let mut signals = Signals::register()?;
    let (hold, verdicts) = Hold::place(fleet, reason, lease.lasts, ERR).await;
    if verdicts.iter().any(|verdict| *verdict != Verdict::Done) {
        hold.lift(lease).await;
        return Ok(Exit::of(verdicts, false));
    }

    let machines = tokio::select! {
        machines = hold.idle(ERR) => machines,
        never = hold.renew(lease) => match never {},
        signal = signals.next() => {
            hold.lift(lease).await;
            return Ok(Exit::Code(ended_by(signal.as_raw())));
        }
    };
    let mut frozen = true;
    for (host, freeze) in &machines {
        ERR(match freeze {
            Some(_) => say::success(format!(
                "{} is frozen while the command runs",
                Theme::host(host.as_str())
            )),
            None => {
                frozen = false;
                no_longer(host)
            }
        });
    }
    if !frozen {
        hold.lift(lease).await;
        return Ok(Exit::Unreached);
    }

    let (program, args) = command.split_first().expect("clap wants a program");
    let ended = match Command::new(program).args(args).spawn() {
        Ok(child) => hold.during(child, &mut signals, lease).await,
        Err(error) => {
            hold.lift(lease).await;
            ERR(say::error(format!(
                "cannot run {}: {error}",
                program.display()
            )));
            return Ok(Exit::Code(127));
        }
    };
    hold.lift(lease).await;

    let status = ended?;
    let code = status
        .code()
        .or_else(|| status.signal().map(ended_by))
        .unwrap_or(1);
    Ok(Exit::Code(code))
}

/// has whichever freeze is in place last at least `lasts` from now
pub async fn extend(fleet: &Fleet, lasts: Duration) -> Exit {
    let answers = fleet
        .each(|_, mut client| async move { within(client.extend(None, lasts)).await })
        .await;

    let mut verdicts = Vec::new();
    for (host, answer) in answers {
        let (verdict, line) = match answer {
            Ok(FreezeReport::Frozen(freeze)) => (Verdict::Done, until(&host, &freeze)),
            Ok(report) => (Verdict::Rejected, refusal(&host, &report)),
            Err(error) => (Verdict::Unreachable, trouble(&host, &error)),
        };
        verdicts.push(verdict);
        OUT(line);
    }
    Exit::of(verdicts, false)
}

/// ends whichever freeze is in place, whoever placed it
pub async fn thaw(fleet: &Fleet) -> Exit {
    let answers = fleet
        .each(|_, mut client| async move { within(client.thaw(None)).await })
        .await;

    let mut verdicts = Vec::new();
    for (host, answer) in answers {
        let name = Theme::host(host.as_str());
        let (verdict, line) = match answer {
            Ok(Some(freeze)) => (
                Verdict::Done,
                say::success(format!(
                    "{name} is thawed, it was {}",
                    describe::freeze(&freeze, Timestamp::now())
                )),
            ),
            Ok(None) => (Verdict::Done, say::aside(format!("{name} was not frozen"))),
            Err(error) => (Verdict::Unreachable, trouble(&host, &error)),
        };
        verdicts.push(verdict);
        OUT(line);
    }
    Exit::of(verdicts, false)
}

/// one freeze and the machines it is on
struct Hold {
    fleet: Fleet,
    id: FreezeId,
}

impl Hold {
    /// the times a machine that restarts its coeusd is asked to thaw
    const LIFTS: usize = 4;
    const LIFT_AGAIN: Duration = Duration::from_secs(2);

    /// freezes every machine that lets it, and says why the others do not.
    /// one verdict per machine.
    async fn place(
        fleet: &Fleet,
        reason: Option<String>,
        lasts: Duration,
        say: Say,
    ) -> (Self, Vec<Verdict>) {
        let id = FreezeId::random();
        let by = detect_origin();
        let answers = fleet
            .each(|_, mut client| {
                let (by, reason) = (by.clone(), reason.clone());
                async move { within(client.freeze(id, by, reason, lasts)).await }
            })
            .await;

        let mut held = Vec::new();
        let mut verdicts = Vec::new();
        for (host, answer) in answers {
            verdicts.push(match answer {
                Ok(FreezeReport::Frozen(_)) => {
                    held.push(host);
                    Verdict::Done
                }
                Ok(report) => {
                    say(refusal(&host, &report));
                    Verdict::Rejected
                }
                Err(error) => {
                    say(trouble(&host, &error));
                    Verdict::Unreachable
                }
            });
        }

        let fleet = fleet.only(held);
        (Self { fleet, id }, verdicts)
    }

    /// waits until no machine runs a job or has one waiting, for its freeze,
    /// or `None` once it is no longer under this one
    async fn idle(&self, say: Say) -> Vec<(Hostname, Option<Freeze>)> {
        let hosts = self.fleet.hosts();
        let mut views = self.fleet.watch();
        let mut settled = HashMap::new();
        let mut named = HashMap::new();
        let mut away = HashSet::new();

        while settled.len() < hosts.len()
            && let Some(event) = views.recv().await
        {
            let (host, view) = match event {
                FleetEvent::View { host, view } => (host, view),
                FleetEvent::Link {
                    host,
                    link: Link::Unreachable(reason),
                } => {
                    if !settled.contains_key(&host) && away.insert(host.clone()) {
                        say(say::warn(format!(
                            "{} is unreachable, waiting for it to come back: {reason}",
                            Theme::host(host.as_str())
                        )));
                    }
                    continue;
                }
                FleetEvent::Link { .. } => continue,
            };
            away.remove(&host);

            let job = view.running.map(|job| job.summary).or(view.next);
            match (view.frozen.filter(|freeze| freeze.id == self.id), job) {
                (Some(_), Some(job)) => {
                    if named.insert(host.clone(), job.id) != Some(job.id) {
                        say(waiting_for(&host, &job));
                    }
                }
                (freeze, _) => {
                    settled.insert(host, freeze);
                }
            }
        }

        hosts
            .iter()
            .map(|host| (host.clone(), settled.remove(host).flatten()))
            .collect()
    }

    /// keeps the lease from running out for as long as it is polled. a
    /// machine that is no longer under this freeze is let go: whoever thawed
    /// it meant it.
    async fn renew(&self, lease: &Lease) -> Infallible {
        let id = Some(self.id);
        let lasts = lease.lasts;
        let mut fleet = self.fleet.clone();

        while !fleet.hosts().is_empty() {
            sleep(lease.renewed_every).await;
            let answers = fleet
                .each(|_, mut client| async move { within(client.extend(id, lasts)).await })
                .await;

            let mut kept = Vec::new();
            for (host, answer) in answers {
                match answer {
                    Ok(FreezeReport::Frozen(_)) => kept.push(host),
                    Ok(FreezeReport::Gone | FreezeReport::Taken(_)) => ERR(no_longer(&host)),
                    Err(error) => {
                        info!("cannot extend the freeze of {host}, trying again: {error:#}");
                        kept.push(host);
                    }
                }
            }
            fleet = fleet.only(kept);
        }
        pending().await
    }

    /// waits for the command to end, whatever signal arrives before
    async fn during(
        &self,
        mut child: Child,
        signals: &mut Signals,
        lease: &Lease,
    ) -> std::io::Result<ExitStatus> {
        let mut renewing = pin!(self.renew(lease));
        loop {
            tokio::select! {
                status = child.wait() => return status,
                never = &mut renewing => match never {},
                signal = signals.next() => {
                    // a terminal sends its ctrl-c to the command as well
                    if signal == Signal::TERM {
                        pass_on(&child, signal);
                    }
                }
            }
        }
    }

    /// ends this freeze, and nobody else's, on every machine
    async fn lift(&self, lease: &Lease) {
        let id = Some(self.id);
        let mut fleet = self.fleet.clone();
        for left in (0..Self::LIFTS).rev() {
            let answers = fleet
                .each(|_, mut client| async move { within(client.thaw(id)).await })
                .await;
            let failed: Vec<(Hostname, Report)> = answers
                .into_iter()
                .filter_map(|(host, answer)| Some((host, answer.err()?)))
                .collect();
            if failed.is_empty() {
                return;
            }

            if left == 0 {
                for (host, error) in failed {
                    ERR(say::warn(format!(
                        "could not thaw {}, whose freeze ends by itself within {}: {error}",
                        Theme::host(host.as_str()),
                        format::duration(lease.lasts)
                    )));
                }
                return;
            }
            fleet = fleet.only(failed.into_iter().map(|(host, _)| host).collect());
            sleep(Self::LIFT_AGAIN).await;
        }
    }
}

/// the signals that ask coeus to end. once registered they no longer end it
/// by themselves.
struct Signals {
    interrupt: unix::Signal,
    terminate: unix::Signal,
}

impl Signals {
    fn register() -> Result<Self> {
        Ok(Self {
            interrupt: unix::signal(SignalKind::interrupt())?,
            terminate: unix::signal(SignalKind::terminate())?,
        })
    }

    async fn next(&mut self) -> Signal {
        tokio::select! {
            Some(()) = self.interrupt.recv() => Signal::INT,
            Some(()) = self.terminate.recv() => Signal::TERM,
            else => pending().await,
        }
    }
}

fn pass_on(child: &Child, signal: Signal) {
    let pid = child
        .id()
        .and_then(|id| i32::try_from(id).ok())
        .and_then(Pid::from_raw);
    if let Some(pid) = pid
        && let Err(error) = kill_process(pid, signal)
    {
        warn!("failed to pass the signal on to the command: {error}");
    }
}

/// what a shell exits with when a signal ended its command
const fn ended_by(signal: i32) -> i32 {
    128 + signal
}

/// `[✓] desktop-nixos is frozen until 2026-12-28 06:00`
fn until(host: &Hostname, freeze: &Freeze) -> String {
    say::success(format!(
        "{} is frozen until {}",
        Theme::host(host.as_str()),
        freeze.until.to_local().format("%Y-%m-%d %H:%M")
    ))
}

fn no_longer(host: &Hostname) -> String {
    say::warn(format!(
        "{} is no longer frozen",
        Theme::host(host.as_str())
    ))
}

/// `[›] waiting for job #12 on lab: switch main@caf4e2b by r3dlust@altar`
fn waiting_for(host: &Hostname, job: &JobSummary) -> String {
    say::info(format!(
        "waiting for job {} on {}: {} {} by {}",
        job.id,
        Theme::host(host.as_str()),
        job.action,
        job.source,
        job.origin
    ))
}

/// why a machine that answered is not under the freeze that was asked for
fn refusal(host: &Hostname, report: &FreezeReport) -> String {
    let host = Theme::host(host.as_str());
    match report {
        FreezeReport::Taken(freeze) | FreezeReport::Frozen(freeze) => say::error(format!(
            "{host} is already {}",
            describe::freeze(freeze, Timestamp::now())
        )),
        FreezeReport::Gone => say::error(format!("{host} is not frozen")),
    }
}

/// why a machine gave no answer. a daemon that turned the question down
/// names itself.
fn trouble(host: &Hostname, error: &Report) -> String {
    match error.is::<Declined>() || error.is::<Outdated>() {
        true => say::error(error),
        false => say::error(format!(
            "{} is unreachable: {error}",
            Theme::host(host.as_str())
        )),
    }
}

#[cfg(test)]
mod test;
