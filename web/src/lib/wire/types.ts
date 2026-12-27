// generated from src/web/view.rs by `COEUS_BLESS=1 cargo test web::`; change the rust types, not this file

/** epoch milliseconds */
export type Ms = number;
export type Hostname = string & { readonly __host: unique symbol };
/** 16 hex digits */
export type OrderId = string & { readonly __order: unique symbol };

/** one message of the fleet stream. every entity travels whole, so a lost or skipped message is repaired by the next one about the same entity */
export type FleetEvent =
  | { kind: "snapshot" } & Snapshot
  | { kind: "machine"; machine: MachineCard }
  | { kind: "progress"; progress: LiveProgress }
  | { kind: "progress_cleared"; host: Hostname }
  | { kind: "vitals"; vitals: VitalsView }
  | { kind: "commits"; commits: Array<CommitView> }
  | { kind: "deployment"; deployment: DeploymentView }
  | { kind: "deployment_removed"; order: OrderId }
  | { kind: "expired" };

/** what a browser receives first, and again whenever it cannot resume */
export type Snapshot = {
  schema: number;
  /** the time on the server, which every other time here is told in */
  now: Ms;
  /** the web app build this server serves */
  build: string;
  served_by: Hostname;
  viewer: Viewer;
  /** in inventory order */
  machines: Array<MachineCard>;
  progress: Array<LiveProgress>;
  vitals: Array<VitalsView>;
  /** newest first; older ones are at `/api/deployments` */
  deployments: Array<DeploymentView>;
  /** the commits the fleet's revisions name, newest first */
  commits: Array<CommitView>;
};

/** who is signed in, on which device, until when */
export type Viewer = {
  login: string;
  device: string;
  expires_at: Ms;
};

/** `/api/hello`, the one thing under `/api` that answers before signing in */
export type Hello = {
  /** the serving hosts' sign-in addresses, reachable only on the tailnet */
  signin: Array<string>;
  /** the web app build this server serves */
  build: string;
  schema: number;
  /** whether the sign-in addresses also take orders for the machines */
  control: boolean;
};

/** `/api/push`: the key a browser subscribes with, and the subscriptions the fleet sends to, each the first 16 hex digits of its endpoint's SHA-256 */
export type PushView = {
  /** the VAPID public key, base64url, the browser's `applicationServerKey` */
  key: string;
  subscribed: Array<string>;
  /** the command that edits the subscription list */
  edit: string | null;
};

/** what a browser sends to sign in: its public key, and its signature over `coeus-signin-v1\n<public origin>\n<ts>` by the matching private key */
export type SignIn = {
  key: Jwk;
  ts: Ms;
  /** `r || s`, base64url, as WebCrypto signs */
  sig: string;
};

/** a public key as a JSON Web Key */
export type Jwk = {
  kty: string;
  crv: string;
  x: string;
  y: string;
};

/** what signing in on the tailnet answers: the session to send as `Authorization: Coeus <token>`, and who it is for */
export type SignedIn = {
  token: string;
  viewer: Viewer;
};

/** a machine, all but its running job's progress */
export type MachineCard = {
  host: Hostname;
  link: LinkView;
  /** what the machine last reported, kept while it is out of reach; unset until it is first reached, since only the machine knows its platform */
  state: MachineState | null;
};

/** a machine as its daemon last described it */
export type MachineState = {
  seen_at: Ms;
  platform: PlatformView;
  /** `aarch64-darwin`, `x86_64-linux`, ... */
  system: string;
  /** the daemon's coeus version */
  version: string;
  daemon: DaemonStateView;
  generation: number | null;
  /** `/run/current-system` */
  current: string | null;
  pending_boot: boolean;
  reboot_required: boolean;
  /** the source of the job that produced the running system, if one did */
  deployed: SourceView | null;
  follow: FollowView | null;
  running: JobCard | null;
  next: JobCard | null;
  /** finished jobs, newest first; older ones are at `/api/machines/<host>/jobs` */
  recent: Array<JobCard>;
  /** the newest finished job meant to change the machine, which `recent` may no longer hold: a build is only a preview, and says nothing about what the machine runs */
  last_deploy: JobCard | null;
  /** the freeze it is under, which ends by itself: once `until` passed it is over, also on a machine that went out of reach before */
  frozen: FreezeView | null;
};

/** a machine kept as it is: it refuses deployments, rollbacks and reboots until `until`, and catches up then */
export type FreezeView = {
  by: OriginView;
  reason: string | null;
  since: Ms;
  until: Ms;
};

export type PlatformView = "nixos" | "darwin";

export type DaemonStateView = "serving" | "restarting";

export type LinkView =
  | { kind: "connected" }
  | { kind: "connecting" }
  | { kind: "unreachable"; since: Ms; reason: UnreachView };

export type UnreachView =
  | { kind: "offline"; last_seen: Ms | null }
  | { kind: "refused"; detail: string }
  | { kind: "failed"; detail: string };

/** the ref a machine catches up with on its own */
export type FollowView = {
  git_ref: string;
  /** where the ref pointed when the machine last looked */
  latest: PinnedView | null;
  paused: boolean;
  /** how many commits `latest` is ahead of what the machine runs, when both are known commits */
  behind: number | null;
};

export type PinnedView = {
  rev: string;
  committed_at: Ms;
};

export type JobCard = {
  id: number;
  /** 16 hex digits: an order id exceeds what a javascript number holds */
  order: OrderId;
  source: SourceView;
  action: ActionView;
  origin: OriginView;
  state: JobStateView;
  ordered_at: Ms;
  started_at: Ms | null;
  finished_at: Ms | null;
  /** when the running job entered its phase */
  phase_started_at: Ms | null;
  toplevel: string | null;
  attempt: number;
  /** the phases entered so far, in order; empty until the job's log is read */
  phases: Array<PhaseSpan>;
  /** what the job changes, once its closure diff is known */
  diff: DiffSummary | null;
};

export type SourceView =
  | { kind: "git"; rev: string; git_ref: string | null }
  | { kind: "snapshot"; label: string; nar_hash: string }
  | { kind: "generation"; number: number };

export type OriginView =
  | { kind: "user"; user: string; host: string }
  | { kind: "follow" }
  | { kind: "github"; repository: string; workflow: string; run_id: number; attempt: number; url: string };

export type ActionView = "switch" | "boot" | "test" | "build";

export type PhaseView =
  | "preparing"
  | "fetching"
  | "evaluating"
  | "building"
  | "activating"
  | "verifying";

export type JobStateView =
  | { kind: "queued" }
  | { kind: "running"; phase: PhaseView }
  | { kind: "finished"; outcome: OutcomeView };

/** how a job ended. a failure's message is its cause in one line, read from the job's log when nix's own last error only names what the cause blocked */
export type OutcomeView =
  | { kind: "succeeded" }
  | { kind: "up_to_date" }
  | { kind: "cancelled" }
  | { kind: "interrupted" }
  | { kind: "superseded"; by: number }
  | { kind: "failed"; phase: PhaseView; message: string }
  | { kind: "rolled_back"; phase: PhaseView; message: string };

/** the running job's numbers, the only entity that changes several times a second */
export type LiveProgress = {
  host: Hostname;
  job: number;
  builds: TallyView;
  downloads: TallyView;
  downloaded_bytes: number;
  expected_bytes: number;
  /** the derivations building right now, by name */
  active: Array<string>;
};

export type TallyView = {
  done: number;
  expected: number;
  running: number;
  failed: number;
};

/** one order across the fleet, put together from the jobs machines report for it */
export type DeploymentView = {
  order: OrderId;
  source: SourceView;
  origin: OriginView;
  action: ActionView;
  /** the commits it brings on top of the deployment of the same ref before it, newest first */
  commits: Array<string>;
  ordered_at: Ms;
  /** when the last ordered job finished */
  settled_at: Ms | null;
  waves: Array<WaveView>;
  /** ordered machines wave by wave, then the machines that follow the ref */
  rows: Array<DeploymentRow>;
};

/** machines ordered together */
export type WaveView = {
  /** what the deploy called this wave; no machine reports it yet */
  name: string | null;
  hosts: Array<Hostname>;
  started_at: Ms;
  settled_at: Ms | null;
};

export type DeploymentRow = {
  host: Hostname;
  /** index into the deployment's waves; unset for a machine that follows the ref instead of being ordered */
  wave: number | null;
  verdict: Verdict;
  /** the machine's job for it: the one ordered, or the catch-up that took its commit */
  job: JobCard | null;
};

export type Verdict =
  | "waiting"
  | "running"
  | "done"
  | "superseded"
  | "failed"
  | "rolled_back"
  | "cancelled"
  | "interrupted"
  | "pending"
  | "catching_up"
  | "caught_up";

export type DiffSummary = {
  changes: number;
  /** net closure growth in bytes */
  size_delta: number;
};

export type DiffView = {
  changes: Array<PackageChangeView>;
};

export type PackageChangeView = {
  name: string;
  /** empty when the package is new */
  before: Array<string>;
  /** empty when the package is gone */
  after: Array<string>;
  size_delta: number;
};

/** one message of `/api/machines/<host>/jobs/<id>/log/live`, a running job's log */
export type LogEvent =
  | {
      kind: "lines";
      lines: Array<LogLine>;
      /** the number of the line after these, where a reconnect resumes */
      next: number;
    }
  | { kind: "report"; report: JobReport }
  | { kind: "ended" }
  | { kind: "expired" };

export type LogLine = {
  /** when coeus recorded it; for nix's own lines, the time of the last thing coeus recorded before them */
  at: Ms;
  kind: LineKind;
  text: string;
  /** the derivation whose builder printed it */
  from: string | null;
  /** only worth reading when looking for something: what nix copies, and what it repeats about a failure already told */
  detail: boolean;
};

export type LineKind =
  | "note"
  | "phase"
  | "fetch"
  | "build"
  | "output"
  | "warning"
  | "error"
  | "done"
  | "failed";

/** how hard a machine works, read every few seconds while a browser watches */
export type VitalsView = {
  host: Hostname;
  at: Ms;
  /** share of all cores busy since the last reading, 0 to 1 */
  cpu: number;
  cores: number;
  memory_used: number;
  memory_total: number;
  /** of the file system that holds `/nix/store` */
  disk_used: number;
  disk_total: number;
  booted_at: Ms;
};

/** a commit of the fleet's flake repository */
export type CommitView = {
  rev: string;
  subject: string;
  author: string;
  committed_at: Ms;
};

export type PhaseSpan = {
  phase: PhaseView;
  started_at: Ms;
  ended_at: Ms | null;
};

/** `/api/machines/<host>/jobs`: a page of a machine's finished jobs */
export type JobPage = {
  /** newest first */
  jobs: Array<JobCard>;
  /** whether the machine keeps older ones */
  more: boolean;
};

/** `/api/machines/<host>/generations` */
export type GenerationsView = {
  /** newest first */
  generations: Array<GenerationView>;
};

export type GenerationView = {
  number: number;
  toplevel: string;
  created_at: Ms;
  /** the running system */
  current: boolean;
  /** the system the machine booted */
  booted: boolean;
  /** what built it, if a job the machine remembers did */
  source: SourceView | null;
};

/** `/api/deployments`: a page of the fleet's deployments */
export type DeploymentPage = {
  /** newest first */
  deployments: Array<DeploymentView>;
  /** the commits they name */
  commits: Array<CommitView>;
  more: boolean;
};

/** `/api/deployments/<order>`: one deployment, and what it changed */
export type DeploymentDetail = {
  deployment: DeploymentView;
  commits: Array<CommitView>;
  /** the package changes of every machine, by name, one entry for the machines that change it alike */
  changes: Array<FleetChangeView>;
};

export type FleetChangeView = {
  hosts: Array<Hostname>;
  name: string;
  /** empty when the package is new */
  before: Array<string>;
  /** empty when the package is gone */
  after: Array<string>;
  size_delta: number;
};

/** `/api/machines/<host>/jobs/<id>`: a job read from its log, so far if it still runs */
export type JobReport = {
  job: JobCard;
  /** in the order nix started them */
  builds: Array<BuildSpan>;
  downloads: DownloadsView;
  /** why it failed */
  cause: CauseView | null;
  /** the line each entry of `job.phases` starts at */
  phase_lines: Array<number>;
  /** how many lines its log has */
  lines: number;
};

/** one derivation nix built. nix gives its messages no time, so these are the times of coeus's own events around them, seconds apart */
export type BuildSpan = {
  /** `ripgrep-14.1.0`, as [LogLine::from] names it */
  name: string;
  state: BuildStateView;
  started_at: Ms;
  ended_at: Ms | null;
  /** the first line about it */
  line: number;
};

export type BuildStateView = "running" | "built" | "failed" | "stopped";

export type DownloadsView = {
  paths: number;
  bytes: number;
};

/** the first thing that went wrong, and what it stopped */
export type CauseView = {
  phase: PhaseView;
  /** one line: `cmake-format-0.6.13 failed to build` */
  title: string;
  /** the builder's or the program's own words for it, if it had any */
  why: string | null;
  /** the derivation that failed, as [LogLine::from] names it */
  package: string | null;
  exit_code: number | null;
  /** the last lines it printed */
  excerpt: Array<string>;
  /** the line to open the log at */
  line: number | null;
  /** what nix could not build without it, nearest first */
  blocked: Array<string>;
};

/** `/api/machines/<host>/jobs/<id>/log`: the log from a line on, up to now */
export type LogPage = {
  lines: Array<LogLine>;
  /** the number of the line after these, where the live stream takes over */
  next: number;
  /** whether more will come */
  live: boolean;
};

/** what the app asks a machine to do, at `/control` of a sign-in address */
export type ControlRequest =
  | {
      kind: "deploy";
      /** drawn by the browser, 16 hex digits, so sending it again orders nothing twice */
      order: OrderId;
      hosts: Array<Hostname>;
      source: ControlSource;
      action: ControlAction;
    }
  | { kind: "cancel"; host: Hostname; job: number }
  | { kind: "catch_up"; host: Hostname }
  | { kind: "reboot"; host: Hostname }
  | { kind: "freeze"; host: Hostname; minutes: number; reason: string | null }
  | { kind: "thaw"; host: Hostname };

export type ControlSource =
  | { kind: "ref"; git_ref: string }
  | { kind: "commit"; rev: string; git_ref: string | null }
  | { kind: "generation"; number: number };

export type ControlAction = "switch" | "boot" | "test" | "build";

export type ControlReply = {
  /** one per machine asked, in the order asked */
  results: Array<ControlResult>;
};

export type ControlResult = {
  host: Hostname;
  outcome: ControlOutcome;
};

export type ControlOutcome =
  | { kind: "started"; job: number }
  | { kind: "queued"; job: number; behind: number }
  | { kind: "withdrawn"; job: number }
  | { kind: "stopping"; job: number }
  | { kind: "too_late"; job: number }
  | { kind: "nothing" }
  | { kind: "looked_up"; rev: string }
  | { kind: "rebooting" }
  | { kind: "frozen"; until: Ms }
  | { kind: "thawed" }
  | { kind: "refused"; detail: string }
  | { kind: "unreachable"; detail: string };
