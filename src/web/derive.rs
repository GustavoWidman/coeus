//! the dashboard's view, built from what daemons report by pure functions

use std::{collections::BTreeMap, sync::Arc};

use super::{
    fleet::Versioned,
    history::{Commits, Past, Place, deploys},
    jobs::Facts,
    view::{
        ActionView, CommitView, DaemonStateView, DeploymentRow, DeploymentView, DiffSummary,
        DiffView, FleetChangeView, FollowView, FreezeView, JobCard, JobStateView, LinkView,
        LiveProgress, MachineCard, MachineState, OriginView, OutcomeView, PackageChangeView,
        PhaseView, PinnedView, PlatformView, SourceView, TallyView, UnreachView, Verdict,
        VitalsView, WaveView,
    },
};
use crate::{
    client::{Link, Unreach},
    common::model::{
        Action, ClosureDiff, Commit, DaemonState, Follow, Freeze, Hostname, JobState, JobSummary,
        JobView, MachineView, Origin, Outcome, Phase, Platform, Source, Tally, Timestamp, Vitals,
    },
};

/// a machine's link, `since` being when it went out of reach
pub fn link(link: &Link, since: Timestamp) -> LinkView {
    match link {
        Link::Connecting => LinkView::Connecting,
        Link::Connected => LinkView::Connected,
        Link::Unreachable(reason) => LinkView::Unreachable {
            since,
            reason: match reason {
                Unreach::Offline(offline) => UnreachView::Offline {
                    last_seen: offline.last_seen,
                },
                Unreach::Refused(detail) => UnreachView::Refused {
                    detail: detail.clone(),
                },
                Unreach::Failed(detail) => UnreachView::Failed {
                    detail: detail.clone(),
                },
            },
        },
    }
}

/// a machine's view as received at `seen_at`, its running job's progress
/// left to [progress]
pub fn state(view: &MachineView, seen_at: Timestamp) -> MachineState {
    let system = &view.system;
    MachineState {
        seen_at,
        platform: view.host.platform.into(),
        system: view.host.system.clone(),
        version: view.host.version.clone(),
        daemon: view.daemon.into(),
        generation: system.generation,
        current: system.current.as_ref().map(|path| path.as_str().to_owned()),
        pending_boot: system.pending_boot,
        reboot_required: system.reboot_required,
        deployed: system.deployed.as_ref().map(SourceView::from),
        follow: system.follow.as_ref().map(FollowView::from),
        running: view.running.as_ref().map(JobCard::from),
        next: view.next.as_ref().map(JobCard::from),
        recent: view.recent.iter().map(JobCard::from).collect(),
        last_deploy: view
            .recent
            .iter()
            .find(|job| job.action.deploys())
            .map(JobCard::from),
        frozen: view.frozen.as_ref().map(FreezeView::from),
    }
}

/// the running job's numbers, if a job runs
pub fn progress(view: &MachineView) -> Option<LiveProgress> {
    let running = view.running.as_ref()?;
    let progress = &running.progress;
    Some(LiveProgress {
        host: view.host.hostname.clone(),
        job: running.summary.id.0,
        builds: progress.builds.into(),
        downloads: progress.downloads.into(),
        downloaded_bytes: progress.downloaded_bytes,
        expected_bytes: progress.expected_bytes,
        active: progress.active.clone(),
    })
}

/// `coeus deploy` orders a wave's machines all at once, so a longer pause
/// between two of an order's jobs starts the next wave
const WAVE_GAP: i64 = 2_000;
/// the most commits a deployment lists
const COMMITS: usize = 30;

/// everything deployments are put together from
#[derive(Clone, Copy)]
pub struct Fleet<'a> {
    /// in inventory order
    pub cards: &'a [Versioned<Arc<MachineCard>>],
    pub past: &'a Past,
    pub commits: &'a Commits,
}

/// a machine's job of an order
struct Ordered<'a> {
    place: Place,
    job: &'a JobCard,
}

impl Fleet<'_> {
    /// one order across the fleet. daemons know only jobs and the order each
    /// belongs to, so a deployment is the jobs that share an order, split into
    /// waves where the orders pause, plus the machines that take its commit by
    /// following a ref.
    pub fn deployment(&self, order: u64) -> Option<DeploymentView> {
        let mut jobs: Vec<Ordered> = self
            .past
            .ordered(order)
            .map(|(place, job)| Ordered { place, job })
            .collect();
        jobs.sort_by_key(|ordered| ordered.job.ordered_at);
        let first = jobs.first()?.job;

        let mut waves: Vec<Vec<&Ordered>> = jobs
            .chunk_by(|earlier, later| {
                later.job.ordered_at.0 - earlier.job.ordered_at.0 <= WAVE_GAP
            })
            .map(|wave| wave.iter().collect())
            .collect();
        for wave in &mut waves {
            // each machine stamps its own job, so the order the jobs of a
            // wave came in says nothing
            wave.sort_by_key(|ordered| ordered.place);
        }

        let mut rows: Vec<DeploymentRow> = waves
            .iter()
            .enumerate()
            .flat_map(|(wave, jobs)| {
                jobs.iter().map(move |ordered| DeploymentRow {
                    host: self.host(ordered.place),
                    wave: Some(wave as u32),
                    verdict: verdict(&ordered.job.state),
                    job: Some(ordered.job.clone()),
                })
            })
            .collect();
        let mut commits = Vec::new();
        if let SourceView::Git { rev, git_ref } = &first.source
            && deploys(first.action)
        {
            rows.extend(self.followers(order, &jobs, rev, git_ref.as_deref()));
            commits = self.brought(order, rev, git_ref.as_deref());
        }

        Some(DeploymentView {
            order: first.order.clone(),
            source: first.source.clone(),
            origin: first.origin.clone(),
            action: first.action,
            commits,
            ordered_at: first.ordered_at,
            settled_at: settled(jobs.iter()),
            waves: waves
                .iter()
                .map(|jobs| WaveView {
                    name: None,
                    hosts: jobs
                        .iter()
                        .map(|ordered| self.host(ordered.place))
                        .collect(),
                    started_at: jobs
                        .iter()
                        .map(|ordered| ordered.job.ordered_at)
                        .min()
                        .unwrap_or(first.ordered_at),
                    settled_at: settled(jobs.iter().copied()),
                })
                .collect(),
            rows,
        })
    }

    /// how many commits the ref a machine follows is ahead of what the
    /// machine runs, when both are known commits
    pub fn behind(&self, state: &MachineState) -> Option<u32> {
        let latest = state.follow.as_ref()?.latest.as_ref()?;
        let SourceView::Git { rev, .. } = state.deployed.as_ref()? else {
            return None;
        };
        let between = self.commits.between(rev, &latest.rev)?;
        let ahead = between.iter().filter(|commit| self.counts(commit)).count();
        Some(ahead as u32)
    }

    /// the commits `deployments` name, newest first
    pub fn named(&self, deployments: &[DeploymentView]) -> Vec<CommitView> {
        let revs = deployments.iter().flat_map(|deployment| {
            let own = match &deployment.source {
                SourceView::Git { rev, .. } => Some(rev),
                _ => None,
            };
            own.into_iter()
                .chain(&deployment.commits)
                .map(String::as_str)
        });
        self.commits.named(revs)
    }

    fn host(&self, place: Place) -> Hostname {
        self.cards[place].value.host.clone()
    }

    /// the commits an order brings on top of the one before it that deployed
    /// the same ref, newest first
    fn brought(&self, order: u64, rev: &str, git_ref: Option<&str>) -> Vec<String> {
        let before = git_ref.and_then(|git_ref| self.past.before(git_ref, order));
        let Some(SourceView::Git { rev: before, .. }) = before.map(|job| &job.source) else {
            return Vec::new();
        };
        let between = self.commits.between(before, rev).unwrap_or_default();
        between
            .iter()
            .filter(|commit| self.counts(commit))
            .take(COMMITS)
            .map(|commit| commit.rev.clone())
            .collect()
    }

    /// the commits known come as one list, those of a branch that previews an
    /// update among the ones deployed, and such a branch brings nothing
    fn counts(&self, commit: &CommitView) -> bool {
        !self.past.is_aside(&commit.rev)
    }

    /// rows for the machines not ordered that took commit `rev` by following
    /// a ref, or will. a deploy from CI orders `main`, then moves the
    /// `deployed` ref that sleeping machines follow to the same commit, so
    /// both the ref deployed and any ref found at the commit lead to it. once
    /// a newer order moved past the commit no machine takes it anymore, and
    /// only those that did have a row. a commit ordered again is followed
    /// from its last order.
    fn followers(
        &self,
        order: u64,
        ordered: &[Ordered],
        rev: &str,
        git_ref: Option<&str>,
    ) -> Vec<DeploymentRow> {
        let caught_up: Vec<(Place, &Arc<JobCard>)> = self.past.caught_up(order).collect();
        let led = |to: &str| {
            git_ref == Some(to)
                || caught_up.iter().any(|(_, job)| {
                    matches!(&job.source, SourceView::Git { git_ref: Some(git_ref), .. } if git_ref == to)
                })
        };
        let newest = git_ref.is_none_or(|git_ref| self.past.is_newest(git_ref, order));
        let last = self.past.is_last(rev, order);

        let row = |(place, card): (Place, &Versioned<Arc<MachineCard>>)| {
            if ordered.iter().any(|ordered| ordered.place == place) {
                return None;
            }
            let state = card.value.state.as_ref()?;
            let runs_it = matches!(
                &state.deployed,
                Some(SourceView::Git { rev: deployed, .. }) if deployed == rev
            );
            let follow = state.follow.as_ref().filter(|follow| !follow.paused);
            let at_target = follow.is_some_and(|follow| self.target(&follow.git_ref) == Some(rev));
            let on_the_way = follow.is_some_and(|follow| led(&follow.git_ref));
            let awaited = at_target || (newest && on_the_way);
            let job = caught_up
                .iter()
                .find(|(caught, _)| *caught == place)
                .map(|(_, job)| *job);

            let verdict = match (job, runs_it) {
                (Some(job), runs_it) => caught(job, runs_it, awaited),
                (None, _) if !last => return None,
                (None, true) if self.past.brought(place, rev, order) => return None,
                (None, true) if at_target || on_the_way => Verdict::CaughtUp,
                (None, false) if awaited => Verdict::Pending,
                (None, _) => return None,
            };
            Some(DeploymentRow {
                host: card.value.host.clone(),
                wave: None,
                verdict,
                job: job.map(|job| (**job).clone()),
            })
        };
        self.cards.iter().enumerate().filter_map(row).collect()
    }

    /// the commit `git_ref` points at, as the machine that saw it move last
    /// found it: one asleep may remember where it pointed long ago
    fn target(&self, git_ref: &str) -> Option<&str> {
        self.cards
            .iter()
            .filter_map(|card| card.value.state.as_ref()?.follow.as_ref())
            .filter(|follow| follow.git_ref == git_ref)
            .filter_map(|follow| follow.latest.as_ref())
            .max_by_key(|latest| latest.committed_at)
            .map(|latest| latest.rev.as_str())
    }
}

fn verdict(state: &JobStateView) -> Verdict {
    match state {
        JobStateView::Queued => Verdict::Waiting,
        JobStateView::Running { .. } => Verdict::Running,
        JobStateView::Finished { outcome } => match outcome {
            OutcomeView::Succeeded | OutcomeView::UpToDate => Verdict::Done,
            OutcomeView::Superseded { .. } => Verdict::Superseded,
            OutcomeView::Failed { .. } => Verdict::Failed,
            OutcomeView::RolledBack { .. } => Verdict::RolledBack,
            OutcomeView::Cancelled => Verdict::Cancelled,
            OutcomeView::Interrupted => Verdict::Interrupted,
        },
    }
}

/// how a catch-up goes. one a newer job replaced says nothing for as long as
/// the machine still means to take the commit
fn caught(job: &JobCard, runs_it: bool, awaited: bool) -> Verdict {
    match &job.state {
        JobStateView::Queued | JobStateView::Running { .. } => Verdict::CatchingUp,
        JobStateView::Finished {
            outcome: OutcomeView::Succeeded | OutcomeView::UpToDate,
        } => Verdict::CaughtUp,
        JobStateView::Finished {
            outcome: OutcomeView::Superseded { .. },
        } if runs_it => Verdict::CaughtUp,
        JobStateView::Finished {
            outcome: OutcomeView::Superseded { .. },
        } if awaited => Verdict::Pending,
        state @ JobStateView::Finished { .. } => verdict(state),
    }
}

/// when the last of `jobs` finished, once all have
fn settled<'a>(mut jobs: impl Iterator<Item = &'a Ordered<'a>>) -> Option<Timestamp> {
    jobs.try_fold(Timestamp(i64::MIN), |last, ordered| {
        Some(last.max(ordered.job.finished_at?))
    })
}

/// whether a job got far enough to write what it changes: a closure is
/// compared once it is built, and one found up to date is not
pub fn may_have_diff(job: &JobCard) -> bool {
    let past_building =
        |phase: PhaseView| matches!(phase, PhaseView::Activating | PhaseView::Verifying);
    match &job.state {
        JobStateView::Queued => false,
        JobStateView::Running { phase } => past_building(*phase),
        JobStateView::Finished { outcome } => match outcome {
            OutcomeView::Succeeded | OutcomeView::Interrupted => true,
            OutcomeView::Failed { phase, .. } | OutcomeView::RolledBack { phase, .. } => {
                past_building(*phase)
            }
            OutcomeView::UpToDate | OutcomeView::Cancelled | OutcomeView::Superseded { .. } => {
                false
            }
        },
    }
}

/// every machine's package changes as one list by name, each change once with
/// the machines that made it alike
pub fn fleet_changes(changes: Vec<(Hostname, DiffView)>) -> Vec<FleetChangeView> {
    type Change = (String, Vec<String>, Vec<String>, i64);
    let mut fleet: BTreeMap<Change, Vec<Hostname>> = BTreeMap::new();
    for (host, diff) in changes {
        for change in diff.changes {
            let change = (change.name, change.before, change.after, change.size_delta);
            fleet.entry(change).or_default().push(host.clone());
        }
    }
    fleet
        .into_iter()
        .map(
            |((name, before, after, size_delta), hosts)| FleetChangeView {
                change: PackageChangeView {
                    name,
                    before,
                    after,
                    size_delta,
                },
                hosts,
            },
        )
        .collect()
}

/// adds to a job's card what its log told. the daemon keeps nix's last error
/// as a failure's message, which may name only what the cause blocked
pub fn tell(job: &mut JobCard, facts: &Facts) {
    job.phases.clone_from(&facts.phases);
    job.diff = facts.diff;
    close(job);
    if let Some(cause) = &facts.cause
        && let JobStateView::Finished {
            outcome: OutcomeView::Failed { message, .. } | OutcomeView::RolledBack { message, .. },
        } = &mut job.state
    {
        message.clone_from(cause);
    }
}

/// hands what the log of a running job told on to the card of the same job
/// finished
pub fn carry(ran: &JobCard, job: &mut JobCard) {
    job.phases.clone_from(&ran.phases);
    job.diff = ran.diff;
    close(job);
}

/// the last phase of a finished job ended with it
fn close(job: &mut JobCard) {
    if let (Some(finished), Some(last)) = (job.finished_at, job.phases.last_mut()) {
        last.ended_at.get_or_insert(finished);
    }
}

impl From<&JobSummary> for JobCard {
    fn from(job: &JobSummary) -> Self {
        Self {
            id: job.id.0,
            order: job.order.to_string(),
            source: (&job.source).into(),
            action: job.action.into(),
            origin: (&job.origin).into(),
            state: (&job.state).into(),
            ordered_at: job.ordered_at,
            started_at: job.started_at,
            finished_at: job.finished_at,
            phase_started_at: None,
            toplevel: job.toplevel.as_ref().map(|path| path.as_str().to_owned()),
            attempt: job.attempt,
            phases: Vec::new(),
            diff: None,
        }
    }
}

impl From<&JobView> for JobCard {
    fn from(view: &JobView) -> Self {
        Self {
            phase_started_at: view.phase_started_at,
            ..Self::from(&view.summary)
        }
    }
}

impl From<&Source> for SourceView {
    fn from(source: &Source) -> Self {
        match source {
            Source::Git { rev, git_ref } => Self::Git {
                rev: rev.to_string(),
                git_ref: git_ref.clone(),
            },
            Source::Snapshot { nar_hash, label } => Self::Snapshot {
                label: label.clone(),
                nar_hash: nar_hash.as_str().to_owned(),
            },
            Source::Generation(number) => Self::Generation { number: *number },
        }
    }
}

impl From<&Origin> for OriginView {
    fn from(origin: &Origin) -> Self {
        match origin {
            Origin::User { user, host } => Self::User {
                user: user.clone(),
                host: host.clone(),
            },
            Origin::Follow => Self::Follow,
            Origin::GitHub {
                repository,
                workflow,
                run_id,
                attempt,
            } => Self::Github {
                repository: repository.clone(),
                workflow: workflow.clone(),
                run_id: *run_id,
                attempt: *attempt,
                url: origin.url().unwrap_or_default(),
            },
        }
    }
}

impl From<&Follow> for FollowView {
    fn from(follow: &Follow) -> Self {
        Self {
            git_ref: follow.git_ref.clone(),
            latest: follow.latest.as_ref().map(|pinned| PinnedView {
                rev: pinned.rev.to_string(),
                committed_at: pinned.committed_at,
            }),
            paused: follow.paused,
            behind: None,
        }
    }
}

impl From<&Freeze> for FreezeView {
    fn from(freeze: &Freeze) -> Self {
        Self {
            by: OriginView::from(&freeze.by),
            reason: freeze.reason.clone(),
            since: freeze.since,
            until: freeze.until,
        }
    }
}

impl VitalsView {
    pub fn new(host: Hostname, vitals: &Vitals) -> Self {
        Self {
            host,
            at: vitals.at,
            cpu: vitals.cpu,
            cores: vitals.cores,
            memory_used: vitals.memory_used,
            memory_total: vitals.memory_total,
            disk_used: vitals.disk_used,
            disk_total: vitals.disk_total,
            booted_at: vitals.booted_at,
        }
    }
}

impl From<Commit> for CommitView {
    fn from(commit: Commit) -> Self {
        Self {
            rev: commit.rev.to_string(),
            subject: commit.subject,
            author: commit.author,
            committed_at: commit.committed_at,
        }
    }
}

impl From<&JobState> for JobStateView {
    fn from(state: &JobState) -> Self {
        match state {
            JobState::Queued => Self::Queued,
            JobState::Running { phase } => Self::Running {
                phase: (*phase).into(),
            },
            JobState::Finished(outcome) => Self::Finished {
                outcome: outcome.into(),
            },
        }
    }
}

impl From<&Outcome> for OutcomeView {
    fn from(outcome: &Outcome) -> Self {
        match outcome {
            Outcome::Succeeded => Self::Succeeded,
            Outcome::UpToDate => Self::UpToDate,
            Outcome::Cancelled => Self::Cancelled,
            Outcome::Interrupted => Self::Interrupted,
            Outcome::Superseded { by } => Self::Superseded { by: by.0 },
            Outcome::Failed(failure) => Self::Failed {
                phase: failure.phase.into(),
                message: failure.message.clone(),
            },
            Outcome::RolledBack(failure) => Self::RolledBack {
                phase: failure.phase.into(),
                message: failure.message.clone(),
            },
        }
    }
}

impl From<Phase> for PhaseView {
    fn from(phase: Phase) -> Self {
        match phase {
            Phase::Preparing => Self::Preparing,
            Phase::Fetching => Self::Fetching,
            Phase::Evaluating => Self::Evaluating,
            Phase::Building => Self::Building,
            Phase::Activating => Self::Activating,
            Phase::Verifying => Self::Verifying,
        }
    }
}

impl From<Action> for ActionView {
    fn from(action: Action) -> Self {
        match action {
            Action::Switch => Self::Switch,
            Action::Boot => Self::Boot,
            Action::Test => Self::Test,
            Action::Build => Self::Build,
        }
    }
}

impl From<Platform> for PlatformView {
    fn from(platform: Platform) -> Self {
        match platform {
            Platform::NixOs => Self::NixOs,
            Platform::Darwin => Self::Darwin,
        }
    }
}

impl From<DaemonState> for DaemonStateView {
    fn from(state: DaemonState) -> Self {
        match state {
            DaemonState::Serving => Self::Serving,
            DaemonState::Restarting => Self::Restarting,
        }
    }
}

impl From<Tally> for TallyView {
    fn from(tally: Tally) -> Self {
        Self {
            done: tally.done,
            expected: tally.expected,
            running: tally.running,
            failed: tally.failed,
        }
    }
}

impl From<&ClosureDiff> for DiffSummary {
    fn from(diff: &ClosureDiff) -> Self {
        Self {
            changes: diff.changes.len() as u32,
            size_delta: diff.size_delta(),
        }
    }
}

impl From<&ClosureDiff> for DiffView {
    fn from(diff: &ClosureDiff) -> Self {
        Self {
            changes: diff
                .changes
                .iter()
                .map(|change| PackageChangeView {
                    name: change.name.clone(),
                    before: change.before.clone(),
                    after: change.after.clone(),
                    size_delta: change.size_delta,
                })
                .collect(),
        }
    }
}
