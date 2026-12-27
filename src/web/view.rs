use serde::{Deserialize, Serialize};

use crate::common::model::{Hostname, Timestamp};

/// the version of these shapes; raised only when a change would break a
/// browser still running the previous build
pub const SCHEMA: u16 = 2;

/// what a browser receives first, and again whenever it cannot resume
#[derive(Clone, Debug, PartialEq, Serialize)]
#[cfg_attr(test, derive(ts_rs::TS))]
pub struct Snapshot {
    pub schema: u16,
    /// the time on the server, which every other time here is told in
    pub now: Timestamp,
    /// the web app build this server serves
    pub build: String,
    pub served_by: Hostname,
    pub viewer: Viewer,
    /// in inventory order
    pub machines: Vec<MachineCard>,
    pub progress: Vec<LiveProgress>,
    pub vitals: Vec<VitalsView>,
    /// newest first; older ones are at `/api/deployments`
    pub deployments: Vec<DeploymentView>,
    /// the commits the fleet's revisions name, newest first
    pub commits: Vec<CommitView>,
}

/// who is signed in, on which device, until when
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
#[cfg_attr(test, derive(ts_rs::TS))]
pub struct Viewer {
    pub login: String,
    pub device: String,
    pub expires_at: Timestamp,
}

/// `/api/hello`, the one thing under `/api` that answers before signing in
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
#[cfg_attr(test, derive(ts_rs::TS))]
pub struct Hello {
    /// the serving hosts' sign-in addresses, reachable only on the tailnet
    pub signin: Vec<String>,
    /// the web app build this server serves
    pub build: String,
    pub schema: u16,
    /// whether the sign-in addresses also take orders for the machines
    pub control: bool,
}

/// `/api/push`: the key a browser subscribes with, and the subscriptions
/// the fleet sends to, each the first 16 hex digits of its endpoint's
/// SHA-256
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
#[cfg_attr(test, derive(ts_rs::TS))]
pub struct PushView {
    /// the VAPID public key, base64url, the browser's `applicationServerKey`
    pub key: String,
    pub subscribed: Vec<String>,
    /// the command that edits the subscription list
    pub edit: Option<String>,
}

/// what signing in on the tailnet answers: the session to send as
/// `Authorization: Coeus <token>`, and who it is for
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
#[cfg_attr(test, derive(ts_rs::TS))]
pub struct SignedIn {
    pub token: String,
    pub viewer: Viewer,
}

/// one message of the fleet stream. every entity travels whole, so a lost or
/// skipped message is repaired by the next one about the same entity
#[derive(Clone, Debug, PartialEq, Serialize)]
#[cfg_attr(test, derive(ts_rs::TS))]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum FleetEvent {
    Snapshot(Snapshot),
    Machine {
        machine: Box<MachineCard>,
    },
    Progress {
        progress: LiveProgress,
    },
    ProgressCleared {
        host: Hostname,
    },
    Vitals {
        vitals: VitalsView,
    },
    /// every commit known, not only the new ones
    Commits {
        commits: Vec<CommitView>,
    },
    Deployment {
        deployment: DeploymentView,
    },
    DeploymentRemoved {
        #[cfg_attr(test, ts(type = "OrderId"))]
        order: String,
    },
    /// the session ended; the stream closes after this
    Expired,
}

/// a machine, all but its running job's progress
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
#[cfg_attr(test, derive(ts_rs::TS))]
pub struct MachineCard {
    pub host: Hostname,
    pub link: LinkView,
    /// what the machine last reported, kept while it is out of reach; unset
    /// until it is first reached, since only the machine knows its platform
    pub state: Option<MachineState>,
}

/// a machine as its daemon last described it
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
#[cfg_attr(test, derive(ts_rs::TS))]
pub struct MachineState {
    pub seen_at: Timestamp,
    pub platform: PlatformView,
    /// `aarch64-darwin`, `x86_64-linux`, ...
    pub system: String,
    /// the daemon's coeus version
    pub version: String,
    pub daemon: DaemonStateView,
    pub generation: Option<u32>,
    /// `/run/current-system`
    pub current: Option<String>,
    pub pending_boot: bool,
    pub reboot_required: bool,
    /// the source of the job that produced the running system, if one did
    pub deployed: Option<SourceView>,
    pub follow: Option<FollowView>,
    pub running: Option<JobCard>,
    pub next: Option<JobCard>,
    /// finished jobs, newest first; older ones are at
    /// `/api/machines/<host>/jobs`
    pub recent: Vec<JobCard>,
    /// the newest finished job meant to change the machine, which `recent`
    /// may no longer hold: a build is only a preview, and says nothing about
    /// what the machine runs
    pub last_deploy: Option<JobCard>,
    /// the freeze it is under, which ends by itself: once `until` passed it
    /// is over, also on a machine that went out of reach before
    pub frozen: Option<FreezeView>,
}

/// a machine kept as it is: it refuses deployments, rollbacks and reboots
/// until `until`, and catches up then
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
#[cfg_attr(test, derive(ts_rs::TS))]
pub struct FreezeView {
    pub by: OriginView,
    pub reason: Option<String>,
    pub since: Timestamp,
    pub until: Timestamp,
}

/// how hard a machine works, read every few seconds while a browser watches
#[derive(Clone, Debug, PartialEq, Serialize)]
#[cfg_attr(test, derive(ts_rs::TS))]
pub struct VitalsView {
    pub host: Hostname,
    pub at: Timestamp,
    /// share of all cores busy since the last reading, 0 to 1
    pub cpu: f32,
    pub cores: u16,
    pub memory_used: u64,
    pub memory_total: u64,
    /// of the file system that holds `/nix/store`
    pub disk_used: u64,
    pub disk_total: u64,
    pub booted_at: Timestamp,
}

/// a commit of the fleet's flake repository
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
#[cfg_attr(test, derive(ts_rs::TS))]
pub struct CommitView {
    pub rev: String,
    pub subject: String,
    pub author: String,
    pub committed_at: Timestamp,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[cfg_attr(test, derive(ts_rs::TS))]
#[serde(rename_all = "lowercase")]
pub enum PlatformView {
    NixOs,
    Darwin,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[cfg_attr(test, derive(ts_rs::TS))]
#[serde(rename_all = "snake_case")]
pub enum DaemonStateView {
    Serving,
    /// draining before exiting into a newer coeusd
    Restarting,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
#[cfg_attr(test, derive(ts_rs::TS))]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum LinkView {
    Connected,
    Connecting,
    Unreachable {
        since: Timestamp,
        reason: UnreachView,
    },
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
#[cfg_attr(test, derive(ts_rs::TS))]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum UnreachView {
    /// tailscale sees it offline, asleep or away; it catches up once back
    Offline {
        last_seen: Option<Timestamp>,
    },
    /// it answered and turned coeus web away
    Refused {
        detail: String,
    },
    Failed {
        detail: String,
    },
}

/// the ref a machine catches up with on its own
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
#[cfg_attr(test, derive(ts_rs::TS))]
pub struct FollowView {
    pub git_ref: String,
    /// where the ref pointed when the machine last looked
    pub latest: Option<PinnedView>,
    pub paused: bool,
    /// how many commits `latest` is ahead of what the machine runs, when
    /// both are known commits
    pub behind: Option<u32>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
#[cfg_attr(test, derive(ts_rs::TS))]
pub struct PinnedView {
    pub rev: String,
    pub committed_at: Timestamp,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
#[cfg_attr(test, derive(ts_rs::TS))]
pub struct JobCard {
    pub id: u64,
    /// 16 hex digits: an order id exceeds what a javascript number holds
    #[cfg_attr(test, ts(type = "OrderId"))]
    pub order: String,
    pub source: SourceView,
    pub action: ActionView,
    pub origin: OriginView,
    pub state: JobStateView,
    pub ordered_at: Timestamp,
    pub started_at: Option<Timestamp>,
    pub finished_at: Option<Timestamp>,
    /// when the running job entered its phase
    pub phase_started_at: Option<Timestamp>,
    pub toplevel: Option<String>,
    pub attempt: u8,
    /// the phases entered so far, in order; empty until the job's log is read
    pub phases: Vec<PhaseSpan>,
    /// what the job changes, once its closure diff is known
    pub diff: Option<DiffSummary>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[cfg_attr(test, derive(ts_rs::TS))]
pub struct PhaseSpan {
    pub phase: PhaseView,
    pub started_at: Timestamp,
    pub ended_at: Option<Timestamp>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
#[cfg_attr(test, derive(ts_rs::TS))]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum SourceView {
    Git {
        rev: String,
        git_ref: Option<String>,
    },
    Snapshot {
        label: String,
        nar_hash: String,
    },
    Generation {
        number: u32,
    },
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
#[cfg_attr(test, derive(ts_rs::TS))]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum OriginView {
    User {
        user: String,
        host: String,
    },
    Follow,
    Github {
        repository: String,
        workflow: String,
        run_id: u64,
        attempt: u32,
        url: String,
    },
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[cfg_attr(test, derive(ts_rs::TS))]
#[serde(rename_all = "snake_case")]
pub enum ActionView {
    Switch,
    Boot,
    Test,
    Build,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[cfg_attr(test, derive(ts_rs::TS))]
#[serde(rename_all = "snake_case")]
pub enum PhaseView {
    Preparing,
    Fetching,
    Evaluating,
    Building,
    Activating,
    Verifying,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
#[cfg_attr(test, derive(ts_rs::TS))]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum JobStateView {
    Queued,
    Running { phase: PhaseView },
    Finished { outcome: OutcomeView },
}

/// how a job ended. a failure's message is its cause in one line, read from
/// the job's log when nix's own last error only names what the cause blocked
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
#[cfg_attr(test, derive(ts_rs::TS))]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum OutcomeView {
    Succeeded,
    UpToDate,
    Cancelled,
    Interrupted,
    Superseded { by: u64 },
    Failed { phase: PhaseView, message: String },
    RolledBack { phase: PhaseView, message: String },
}

/// the running job's numbers, the only entity that changes several times a
/// second
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
#[cfg_attr(test, derive(ts_rs::TS))]
pub struct LiveProgress {
    pub host: Hostname,
    pub job: u64,
    pub builds: TallyView,
    pub downloads: TallyView,
    pub downloaded_bytes: u64,
    pub expected_bytes: u64,
    /// the derivations building right now, by name
    pub active: Vec<String>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[cfg_attr(test, derive(ts_rs::TS))]
pub struct TallyView {
    pub done: u32,
    pub expected: u32,
    pub running: u32,
    pub failed: u32,
}

/// one order across the fleet, put together from the jobs machines report
/// for it
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
#[cfg_attr(test, derive(ts_rs::TS))]
pub struct DeploymentView {
    #[cfg_attr(test, ts(type = "OrderId"))]
    pub order: String,
    pub source: SourceView,
    pub origin: OriginView,
    pub action: ActionView,
    /// the commits it brings on top of the deployment of the same ref before
    /// it, newest first
    pub commits: Vec<String>,
    pub ordered_at: Timestamp,
    /// when the last ordered job finished
    pub settled_at: Option<Timestamp>,
    pub waves: Vec<WaveView>,
    /// ordered machines wave by wave, then the machines that follow the ref
    pub rows: Vec<DeploymentRow>,
}

/// machines ordered together
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
#[cfg_attr(test, derive(ts_rs::TS))]
pub struct WaveView {
    /// what the deploy called this wave; no machine reports it yet
    pub name: Option<String>,
    pub hosts: Vec<Hostname>,
    pub started_at: Timestamp,
    pub settled_at: Option<Timestamp>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
#[cfg_attr(test, derive(ts_rs::TS))]
pub struct DeploymentRow {
    pub host: Hostname,
    /// index into the deployment's waves; unset for a machine that follows
    /// the ref instead of being ordered
    pub wave: Option<u32>,
    pub verdict: Verdict,
    /// the machine's job for it: the one ordered, or the catch-up that took
    /// its commit
    pub job: Option<JobCard>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[cfg_attr(test, derive(ts_rs::TS))]
#[serde(rename_all = "snake_case")]
pub enum Verdict {
    Waiting,
    Running,
    /// succeeded, or was up to date already
    Done,
    /// a newer order took its place before it activated
    Superseded,
    Failed,
    RolledBack,
    Cancelled,
    Interrupted,
    /// follows the ref and has yet to take the commit
    Pending,
    CatchingUp,
    CaughtUp,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[cfg_attr(test, derive(ts_rs::TS))]
pub struct DiffSummary {
    pub changes: u32,
    /// net closure growth in bytes
    pub size_delta: i64,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
#[cfg_attr(test, derive(ts_rs::TS))]
pub struct DiffView {
    pub changes: Vec<PackageChangeView>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
#[cfg_attr(test, derive(ts_rs::TS))]
pub struct PackageChangeView {
    pub name: String,
    /// empty when the package is new
    pub before: Vec<String>,
    /// empty when the package is gone
    pub after: Vec<String>,
    pub size_delta: i64,
}

/// `/api/machines/<host>/jobs`: a page of a machine's finished jobs
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
#[cfg_attr(test, derive(ts_rs::TS))]
pub struct JobPage {
    /// newest first
    pub jobs: Vec<JobCard>,
    /// whether the machine keeps older ones
    pub more: bool,
}

/// `/api/machines/<host>/generations`
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
#[cfg_attr(test, derive(ts_rs::TS))]
pub struct GenerationsView {
    /// newest first
    pub generations: Vec<GenerationView>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
#[cfg_attr(test, derive(ts_rs::TS))]
pub struct GenerationView {
    pub number: u32,
    pub toplevel: String,
    pub created_at: Timestamp,
    /// the running system
    pub current: bool,
    /// the system the machine booted
    pub booted: bool,
    /// what built it, if a job the machine remembers did
    pub source: Option<SourceView>,
}

/// `/api/deployments`: a page of the fleet's deployments
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
#[cfg_attr(test, derive(ts_rs::TS))]
pub struct DeploymentPage {
    /// newest first
    pub deployments: Vec<DeploymentView>,
    /// the commits they name
    pub commits: Vec<CommitView>,
    pub more: bool,
}

/// `/api/deployments/<order>`: one deployment, and what it changed
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
#[cfg_attr(test, derive(ts_rs::TS))]
pub struct DeploymentDetail {
    pub deployment: DeploymentView,
    pub commits: Vec<CommitView>,
    /// the package changes of every machine, by name, one entry for the
    /// machines that change it alike
    pub changes: Vec<FleetChangeView>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
#[cfg_attr(test, derive(ts_rs::TS))]
pub struct FleetChangeView {
    #[serde(flatten)]
    pub change: PackageChangeView,
    pub hosts: Vec<Hostname>,
}

/// `/api/machines/<host>/jobs/<id>`: a job read from its log, so far if it
/// still runs
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
#[cfg_attr(test, derive(ts_rs::TS))]
pub struct JobReport {
    pub job: JobCard,
    /// in the order nix started them
    pub builds: Vec<BuildSpan>,
    pub downloads: DownloadsView,
    /// why it failed
    pub cause: Option<CauseView>,
    /// the line each entry of `job.phases` starts at
    pub phase_lines: Vec<u64>,
    /// how many lines its log has
    pub lines: u64,
}

/// one derivation nix built. nix gives its messages no time, so these are
/// the times of coeus's own events around them, seconds apart
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
#[cfg_attr(test, derive(ts_rs::TS))]
pub struct BuildSpan {
    /// `ripgrep-14.1.0`, as [LogLine::from] names it
    pub name: String,
    pub state: BuildStateView,
    pub started_at: Timestamp,
    pub ended_at: Option<Timestamp>,
    /// the first line about it
    pub line: u64,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[cfg_attr(test, derive(ts_rs::TS))]
#[serde(rename_all = "snake_case")]
pub enum BuildStateView {
    Running,
    Built,
    Failed,
    /// ended with the job, neither built nor failed
    Stopped,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize)]
#[cfg_attr(test, derive(ts_rs::TS))]
pub struct DownloadsView {
    pub paths: u32,
    pub bytes: u64,
}

/// the first thing that went wrong, and what it stopped
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
#[cfg_attr(test, derive(ts_rs::TS))]
pub struct CauseView {
    pub phase: PhaseView,
    /// one line: `cmake-format-0.6.13 failed to build`
    pub title: String,
    /// the builder's or the program's own words for it, if it had any
    pub why: Option<String>,
    /// the derivation that failed, as [LogLine::from] names it
    pub package: Option<String>,
    pub exit_code: Option<i32>,
    /// the last lines it printed
    pub excerpt: Vec<String>,
    /// the line to open the log at
    pub line: Option<u64>,
    /// what nix could not build without it, nearest first
    pub blocked: Vec<String>,
}

/// `/api/machines/<host>/jobs/<id>/log`: the log from a line on, up to now
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
#[cfg_attr(test, derive(ts_rs::TS))]
pub struct LogPage {
    pub lines: Vec<LogLine>,
    /// the number of the line after these, where the live stream takes over
    pub next: u64,
    /// whether more will come
    pub live: bool,
}

/// one message of `/api/machines/<host>/jobs/<id>/log/live`, a running
/// job's log
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
#[cfg_attr(test, derive(ts_rs::TS))]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum LogEvent {
    Lines {
        lines: Vec<LogLine>,
        /// the number of the line after these, where a reconnect resumes
        next: u64,
    },
    /// what the log says so far, whenever that changes
    Report { report: Box<JobReport> },
    /// the job is over and its log complete
    Ended,
    /// the session ended; the stream closes after this
    Expired,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
#[cfg_attr(test, derive(ts_rs::TS))]
pub struct LogLine {
    /// when coeus recorded it; for nix's own lines, the time of the last
    /// thing coeus recorded before them
    pub at: Timestamp,
    pub kind: LineKind,
    pub text: String,
    /// the derivation whose builder printed it
    #[serde(skip_serializing_if = "Option::is_none")]
    pub from: Option<String>,
    /// only worth reading when looking for something: what nix copies, and
    /// what it repeats about a failure already told
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub detail: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[cfg_attr(test, derive(ts_rs::TS))]
#[serde(rename_all = "snake_case")]
pub enum LineKind {
    /// coeus's or nix's own account of the job
    Note,
    /// the job entered a phase; the text is its name
    Phase,
    /// nix copies or downloads something
    Fetch,
    /// a derivation starts building, or ends
    Build,
    /// what a builder or a program printed
    Output,
    Warning,
    Error,
    /// the job succeeded
    Done,
    /// the job did not
    Failed,
}

/// what the app asks a machine to do, at `/control` of a sign-in address
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(test, derive(ts_rs::TS))]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum ControlRequest {
    /// brings machines to a source, all at once
    Deploy {
        /// drawn by the browser, 16 hex digits, so sending it again orders
        /// nothing twice
        #[cfg_attr(test, ts(type = "OrderId"))]
        order: String,
        hosts: Vec<Hostname>,
        source: ControlSource,
        action: ControlAction,
    },
    /// withdraws a queued job, or stops a running one before it activates
    Cancel {
        host: Hostname,
        job: u64,
    },
    /// has a machine look up the ref it follows now
    CatchUp {
        host: Hostname,
    },
    Reboot {
        host: Hostname,
    },
    /// has a machine refuse orders for this long
    Freeze {
        host: Hostname,
        minutes: u32,
        reason: Option<String>,
    },
    /// ends the freeze a machine is under, whoever placed it
    Thaw {
        host: Hostname,
    },
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(test, derive(ts_rs::TS))]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum ControlSource {
    /// where a branch or tag points when the order is placed
    Ref { git_ref: String },
    Commit {
        rev: String,
        git_ref: Option<String>,
    },
    /// an earlier generation of the one machine ordered
    Generation { number: u32 },
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(test, derive(ts_rs::TS))]
#[serde(rename_all = "snake_case")]
pub enum ControlAction {
    Switch,
    Boot,
    Test,
    Build,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
#[cfg_attr(test, derive(ts_rs::TS))]
pub struct ControlReply {
    /// one per machine asked, in the order asked
    pub results: Vec<ControlResult>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
#[cfg_attr(test, derive(ts_rs::TS))]
pub struct ControlResult {
    pub host: Hostname,
    pub outcome: ControlOutcome,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
#[cfg_attr(test, derive(ts_rs::TS))]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum ControlOutcome {
    /// the job runs now
    Started {
        job: u64,
    },
    /// the job waits for the one before it
    Queued {
        job: u64,
        behind: u64,
    },
    /// a queued job was withdrawn
    Withdrawn {
        job: u64,
    },
    /// the running job was asked to stop
    Stopping {
        job: u64,
    },
    /// the job is activating and has to finish
    TooLate {
        job: u64,
    },
    /// there was nothing to cancel
    Nothing,
    /// the ref the machine follows points here; it catches up on its own if
    /// it is behind
    LookedUp {
        rev: String,
    },
    Rebooting,
    /// it takes no orders until then
    Frozen {
        until: Timestamp,
    },
    /// it takes orders again, or did all along
    Thawed,
    /// the machine said no
    Refused {
        detail: String,
    },
    Unreachable {
        detail: String,
    },
}
