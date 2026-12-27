//! what the browser reads, pinned from both ends: `contract/web.json` holds
//! an example of every message as the server serializes it, and
//! `web/src/lib/wire/types.ts` declares the types the browser parses them
//! into, generated from src/web/view.rs. a change to the view fails here
//! until both files are rewritten with `COEUS_BLESS=1 cargo test web::`.

use std::collections::BTreeSet;

use serde_json::Value;

use super::{
    NOW, ORDERED, RELEASE, SHA, card, catch_up, deployments, following, git, host, job, machine,
    release, running,
    session::Browser,
    signin, succeeded,
    typescript::{literals, names, typescript},
    user,
};
use crate::{
    common::model::{
        Action, AttachFrame, ClosureDiff, DaemonState, Failure, Freeze, FreezeId, JobEvent, JobId,
        JobState, JobSummary, Origin, Outcome, PackageChange, Phase, Platform, Progress, Source,
        Stamped, Tally, Timestamp,
    },
    web::{derive, signin::SignIn, transcript::Transcript, view::*},
};

const CONTRACT: &str = concat!(env!("CARGO_MANIFEST_DIR"), "/contract/web.json");
const TYPES: &str = concat!(env!("CARGO_MANIFEST_DIR"), "/web/src/lib/wire/types.ts");

const DAY: i64 = 24 * 60 * 60 * 1000;
const TOPLEVEL: &str = "/nix/store/h0myp2wfggr0x8pfacciv8sfhxyb845d-nixos-system-lab-26.11";

/// the file at `path` holds `generated`, or is rewritten to when blessing
fn pinned(path: &str, generated: &str) {
    if std::env::var_os("COEUS_BLESS").is_some() {
        std::fs::create_dir_all(std::path::Path::new(path).parent().unwrap()).unwrap();
        std::fs::write(path, generated).unwrap();
        return;
    }
    let pinned = std::fs::read_to_string(path).unwrap_or_default();
    assert!(
        pinned == generated,
        "{path} is not what src/web/view.rs generates; rewrite it with `COEUS_BLESS=1 cargo test web::`"
    );
}

#[test]
fn the_contract_holds_what_the_server_sends() {
    pinned(CONTRACT, &contract());
}

#[test]
fn the_typescript_types_are_the_rust_ones() {
    pinned(TYPES, &typescript());
}

/// every tag and every unit variant the types declare appears in an example
#[test]
fn the_contract_shows_every_kind_the_types_declare() {
    let mut strings = BTreeSet::new();
    collect(&serde_json::from_str(&contract()).unwrap(), &mut strings);

    let missing: Vec<String> = literals(&typescript())
        .into_iter()
        .filter(|literal| !strings.contains(literal))
        .collect();

    assert!(missing.is_empty(), "the contract shows no {missing:?}");
}

#[test]
fn every_type_the_typescript_names_is_declared() {
    let types = typescript();
    let declared: BTreeSet<&str> = types
        .lines()
        .filter_map(|line| line.strip_prefix("export type "))
        .filter_map(|line| line.split(' ').next())
        .collect();

    let undeclared: BTreeSet<String> = names(&types)
        .into_iter()
        .filter(|name| name != "Array" && !declared.contains(name.as_str()))
        .collect();

    assert!(undeclared.is_empty(), "undeclared: {undeclared:?}");
}

/// the fleet the contract shows: a release rolling out in two waves, a
/// machine asleep through it, two catching up, and two never reached; with
/// the progress of the release's running build
fn fleet() -> (Vec<MachineCard>, LiveProgress) {
    let earlier = |id, state| job(id, 0x5000 + id, -2 * DAY, state);
    let failure = |phase, message: &str| Failure::new(phase, message);

    let mut lab = following(
        machine("lab", vec![release(62, 0xa1, 0, running())]),
        "deployed",
        RELEASE,
    );
    lab.system.current = Some(TOPLEVEL.parse().unwrap());
    lab.system.deployed = Some(git(SHA, "main"));
    lab.system.reboot_required = true;
    let building = lab.running.as_mut().unwrap();
    building.summary.toplevel = Some(TOPLEVEL.parse().unwrap());
    building.phase_started_at = Some(Timestamp(ORDERED.0 + 90_000));
    building.changes = Some(14);
    building.progress = Progress {
        builds: Tally {
            done: 186,
            expected: 388,
            running: 2,
            failed: 0,
        },
        downloads: Tally {
            done: 12,
            expected: 40,
            running: 1,
            failed: 0,
        },
        downloaded_bytes: 1_288_490_189,
        expected_bytes: 3_650_722_201,
        active: vec!["firefox-121.0".into(), "linux-6.12.4".into()],
    };
    lab.next = Some(JobSummary {
        source: Source::Snapshot {
            nar_hash: "sha256-47DEQpj8HBSa+/TImW+5JCeuQeRkm5NMpJWZG3hSuFU="
                .parse()
                .unwrap(),
            label: "altar:~/nix".into(),
        },
        action: Action::Boot,
        ..job(63, 0xb2, -60_000, JobState::Queued)
    });
    lab.recent = vec![
        JobSummary {
            source: Source::Generation(40),
            action: Action::Build,
            ..earlier(61, JobState::Finished(Outcome::UpToDate))
        },
        JobSummary {
            action: Action::Test,
            origin: Origin::GitHub {
                repository: "r3dlust/nix".into(),
                workflow: "deploy".into(),
                run_id: 19_458_201_337,
                attempt: 1,
            },
            ..earlier(
                60,
                JobState::Finished(Outcome::Superseded { by: JobId(61) }),
            )
        },
        earlier(
            59,
            JobState::Finished(Outcome::RolledBack(failure(
                Phase::Verifying,
                "sshd.service did not come back",
            ))),
        ),
        earlier(
            58,
            JobState::Finished(Outcome::Failed(failure(
                Phase::Evaluating,
                "attribute 'zfs' missing",
            ))),
        ),
        earlier(57, JobState::Finished(Outcome::Cancelled)),
        earlier(56, JobState::Finished(Outcome::Interrupted)),
    ];

    let nova = machine(
        "nova",
        vec![release(
            20,
            0xa1,
            800,
            JobState::Finished(Outcome::Failed(failure(
                Phase::Fetching,
                "could not reach the forge",
            ))),
        )],
    );
    let mut altar = machine("altar", vec![release(30, 0xa1, 6_000, succeeded())]);
    altar.host.platform = Platform::Darwin;
    altar.host.system = "aarch64-darwin".into();
    altar.frozen = Some(Freeze {
        id: FreezeId(0xf1),
        by: user(),
        reason: Some("benchmarks".into()),
        since: Timestamp(ORDERED.0 + 70_000),
        until: Timestamp(ORDERED.0 + DAY),
    });
    let activating = JobState::Running {
        phase: Phase::Activating,
    };
    let mut oracle = machine("oracle", vec![release(40, 0xa1, 6_500, activating)]);
    oracle.daemon = DaemonState::Restarting;

    let mut laptop = following(machine("laptop", vec![]), "deployed", SHA);
    laptop.system.deployed = Some(git(SHA, "deployed"));
    let preparing = JobState::Running {
        phase: Phase::Preparing,
    };
    let mut tower = following(
        machine("tower", vec![catch_up(50, "deployed", preparing)]),
        "deployed",
        RELEASE,
    );
    tower.system.pending_boot = true;
    let mini = following(
        machine("mini", vec![catch_up(51, "deployed", succeeded())]),
        "deployed",
        RELEASE,
    );

    let mut cards: Vec<MachineCard> = [&lab, &nova, &altar, &oracle, &laptop, &tower, &mini]
        .into_iter()
        .map(card)
        .collect();
    cards[4].link = LinkView::Unreachable {
        since: Timestamp(ORDERED.0 - DAY),
        reason: UnreachView::Offline {
            last_seen: Some(Timestamp(ORDERED.0 - DAY - 60_000)),
        },
    };
    cards.push(MachineCard {
        host: host("spare"),
        link: LinkView::Connecting,
        state: None,
    });
    cards.push(MachineCard {
        host: host("relay"),
        link: LinkView::Unreachable {
            since: ORDERED,
            reason: UnreachView::Refused {
                detail: "the handshake failed: another fleet key, or not coeusd".into(),
            },
        },
        state: None,
    });
    (cards, derive::progress(&lab).unwrap())
}

/// the log of a job that fetched, built and succeeded
fn log() -> Vec<LogLine> {
    let at = |offset| Timestamp(ORDERED.0 + offset);
    let event = |offset, event| {
        AttachFrame::Event(Stamped {
            at: at(offset),
            event,
        })
    };
    let nix = |lines: &[&str]| AttachFrame::Nix(lines.join("\n").into_bytes());

    Transcript::default().lines(&[
        event(
            1_000,
            JobEvent::Started {
                attempt: 1,
                pid: 4242,
                version: "0.6.0".into(),
            },
        ),
        event(1_200, JobEvent::Phase(Phase::Fetching)),
        nix(&[
            r#"@nix {"action":"start","id":7,"level":3,"type":100,"text":"copying path '/nix/store/fv6rgzamfwj334kf1xv8ms3y6x8nvirn-hello-2.12.3' from 'https://cache.nixos.org'","fields":[]}"#,
        ]),
        event(30_000, JobEvent::Phase(Phase::Building)),
        nix(&[
            r#"@nix {"action":"start","id":9,"level":3,"type":105,"text":"building '/nix/store/9rfvhi1nqszqmny102jqxp2vmb6n0mk7-zfs-kernel-2.3.4.drv'","fields":["/nix/store/9rfvhi1nqszqmny102jqxp2vmb6n0mk7-zfs-kernel-2.3.4.drv","",1,1]}"#,
            r#"@nix {"action":"result","id":9,"type":101,"fields":["CC [M]  module/zfs/arc.o"]}"#,
            r#"@nix {"action":"msg","level":0,"msg":"\u001b[31;1merror:\u001b[0m cannot connect to 'ssh-ng://builder'"}"#,
        ]),
        event(
            200_000,
            JobEvent::Note("the build fell back to building locally".into()),
        ),
        event(241_000, JobEvent::Finished(Outcome::Succeeded)),
    ])
}

fn diff() -> ClosureDiff {
    let change = |name: &str, before: &[&str], after: &[&str], size_delta| PackageChange {
        name: name.into(),
        before: before.iter().map(|&version| version.into()).collect(),
        after: after.iter().map(|&version| version.into()).collect(),
        size_delta,
    };
    ClosureDiff {
        changes: vec![
            change("firefox", &["120.0"], &["121.0"], 1_258_291),
            change("zfs-kernel", &[], &["2.3.4"], 9_437_184),
            change("python3.11", &["3.11.9"], &[], -104_857_600),
        ],
    }
}

fn commits() -> Vec<CommitView> {
    let commit = |rev: &str, subject: &str, ago| CommitView {
        rev: rev.into(),
        subject: subject.into(),
        author: "r3dlust".into(),
        committed_at: Timestamp(ORDERED.0 - ago),
    };
    vec![
        commit(RELEASE, "flake.lock: update", 60_000),
        commit(SHA, "lab: serve the photo library", 2 * DAY),
    ]
}

fn vitals() -> VitalsView {
    VitalsView {
        host: host("lab"),
        at: NOW,
        cpu: 0.8125,
        cores: 16,
        memory_used: 21_474_836_480,
        memory_total: 67_108_864_000,
        disk_used: 412_316_860_416,
        disk_total: 1_000_204_886_016,
        booted_at: Timestamp(ORDERED.0 - 12 * DAY),
    }
}

/// a job whose first broken build stopped the ones that needed it
fn report() -> JobReport {
    let at = |offset| Timestamp(ORDERED.0 + offset);
    let build = |name: &str, state, started, ended: Option<i64>, line| BuildSpan {
        name: name.into(),
        state,
        started_at: at(started),
        ended_at: ended.map(at),
        line,
    };
    let title = "zfs-kernel-2.3.4 failed to build";
    let failed = release(
        64,
        0xa3,
        0,
        JobState::Finished(Outcome::Failed(Failure::new(Phase::Building, title))),
    );
    let mut job = JobCard::from(&failed);
    job.phases = vec![
        PhaseSpan {
            phase: PhaseView::Fetching,
            started_at: at(1_200),
            ended_at: Some(at(30_000)),
        },
        PhaseSpan {
            phase: PhaseView::Building,
            started_at: at(30_000),
            ended_at: Some(at(200_000)),
        },
    ];
    JobReport {
        job,
        builds: vec![
            build("hello-2.12.3", BuildStateView::Built, 30_000, Some(94_000), 5),
            build("zfs-kernel-2.3.4", BuildStateView::Failed, 30_000, Some(199_000), 6),
            build("firefox-121.0", BuildStateView::Stopped, 94_000, Some(200_000), 11),
            build("linux-6.12.4", BuildStateView::Running, 94_000, None, 12),
        ],
        downloads: DownloadsView {
            paths: 118,
            bytes: 421_527_552,
        },
        cause: Some(CauseView {
            phase: PhaseView::Building,
            title: title.into(),
            why: Some("fatal error: linux/blkdev.h: No such file or directory".into()),
            package: Some("zfs-kernel-2.3.4".into()),
            exit_code: Some(2),
            excerpt: vec![
                "module/os/linux/zfs/abd_os.c:46:10: fatal error: linux/blkdev.h: No such file or directory".into(),
                "make: *** [Makefile:871: all] Error 2".into(),
            ],
            line: Some(231),
            blocked: vec!["linux-6.12.4-modules".into(), "nixos-system-lab-26.11".into()],
        }),
        phase_lines: vec![1, 4],
        lines: 240,
    }
}

fn log_lines() -> Vec<LogLine> {
    let mut lines = log();
    let line = |kind, text: &str, from: Option<&str>| LogLine {
        at: ORDERED,
        kind,
        text: text.into(),
        from: from.map(Into::into),
        detail: false,
    };
    lines.push(line(
        LineKind::Warning,
        "warning: unused variable `arc`",
        Some("zfs-kernel-2.3.4"),
    ));
    lines.push(line(
        LineKind::Failed,
        "failed while building: zfs-kernel-2.3.4 failed to build",
        None,
    ));
    lines
}

/// what a machine keeps of its past, and what the fleet's orders changed
fn past(cards: &[MachineCard], deployments: &[DeploymentView]) -> Past {
    let change = &DiffView::from(&diff()).changes[0];
    let jobs = &cards[0].state.as_ref().unwrap().recent;
    Past {
        deployments: DeploymentPage {
            deployments: deployments.to_vec(),
            commits: commits(),
            more: true,
        },
        deployment: DeploymentDetail {
            deployment: deployments[0].clone(),
            commits: commits(),
            changes: vec![FleetChangeView {
                change: change.clone(),
                hosts: vec![host("lab"), host("altar")],
            }],
        },
        jobs: JobPage {
            jobs: jobs.clone(),
            more: false,
        },
        generations: GenerationsView {
            generations: vec![GenerationView {
                number: 41,
                toplevel: TOPLEVEL.into(),
                created_at: Timestamp(ORDERED.0 - 2 * DAY),
                current: true,
                booted: false,
                source: Some(SourceView::Git {
                    rev: SHA.into(),
                    git_ref: Some("main".into()),
                }),
            }],
        },
    }
}

#[derive(serde::Serialize)]
struct Past {
    deployments: DeploymentPage,
    deployment: DeploymentDetail,
    jobs: JobPage,
    generations: GenerationsView,
}

#[derive(serde::Serialize)]
struct Control {
    requests: Vec<ControlRequest>,
    reply: ControlReply,
}

fn control() -> Control {
    let deploy = |hosts: &[&str], source, action| ControlRequest::Deploy {
        order: "00000000000000c4".into(),
        hosts: hosts.iter().map(|name| host(name)).collect(),
        source,
        action,
    };
    let results = [
        ControlOutcome::Started { job: 65 },
        ControlOutcome::Queued {
            job: 66,
            behind: 65,
        },
        ControlOutcome::Withdrawn { job: 66 },
        ControlOutcome::Stopping { job: 65 },
        ControlOutcome::TooLate { job: 65 },
        ControlOutcome::Nothing,
        ControlOutcome::LookedUp {
            rev: RELEASE.into(),
        },
        ControlOutcome::Rebooting,
        ControlOutcome::Frozen {
            until: Timestamp(ORDERED.0 + DAY),
        },
        ControlOutcome::Thawed,
        ControlOutcome::Refused {
            detail: "the key may only read".into(),
        },
        ControlOutcome::Unreachable {
            detail: "asleep".into(),
        },
    ];
    Control {
        requests: vec![
            deploy(
                &["lab", "altar"],
                ControlSource::Ref {
                    git_ref: "main".into(),
                },
                ControlAction::Switch,
            ),
            deploy(
                &["lab"],
                ControlSource::Commit {
                    rev: SHA.into(),
                    git_ref: Some("main".into()),
                },
                ControlAction::Test,
            ),
            deploy(
                &["lab"],
                ControlSource::Generation { number: 40 },
                ControlAction::Boot,
            ),
            deploy(
                &["lab"],
                ControlSource::Ref {
                    git_ref: "main".into(),
                },
                ControlAction::Build,
            ),
            ControlRequest::Cancel {
                host: host("lab"),
                job: 65,
            },
            ControlRequest::CatchUp { host: host("mini") },
            ControlRequest::Reboot { host: host("lab") },
            ControlRequest::Freeze {
                host: host("lab"),
                minutes: 960,
                reason: Some("benchmarks".into()),
            },
            ControlRequest::Thaw { host: host("lab") },
        ],
        reply: ControlReply {
            results: results
                .into_iter()
                .map(|outcome| ControlResult {
                    host: host("lab"),
                    outcome,
                })
                .collect(),
        },
    }
}

/// one order whose machines ended every way an order can end
fn endings(deployment: &DeploymentView) -> DeploymentView {
    let verdicts = [
        Verdict::Waiting,
        Verdict::Done,
        Verdict::Superseded,
        Verdict::Failed,
        Verdict::RolledBack,
        Verdict::Cancelled,
        Verdict::Interrupted,
    ];
    DeploymentView {
        rows: verdicts
            .into_iter()
            .map(|verdict| DeploymentRow {
                host: host("lab"),
                wave: Some(0),
                verdict,
                job: None,
            })
            .collect(),
        ..deployment.clone()
    }
}

/// one example of every message, as the server serializes it
fn contract() -> String {
    let (cards, progress) = fleet();
    // the orders before these would show nothing they do not
    let mut deployments = deployments(&cards)[..2].to_vec();
    // altar finished, so its closure diff was read
    deployments[0].rows[2].job.as_mut().unwrap().diff = Some(DiffSummary::from(&diff()));
    deployments[0].commits = vec![RELEASE.into()];

    let fleet = vec![
        FleetEvent::Snapshot(Snapshot {
            schema: SCHEMA,
            now: Timestamp(1_758_000_000_000),
            build: "0.6.0-4f2a9c1".into(),
            served_by: host("lab"),
            viewer: Viewer {
                login: "r3dlust@github".into(),
                device: "iphone".into(),
                expires_at: Timestamp(ORDERED.0 + 7 * DAY),
            },
            machines: cards.clone(),
            progress: vec![progress.clone()],
            vitals: vec![vitals()],
            deployments: deployments.clone(),
            commits: commits(),
        }),
        FleetEvent::Machine {
            machine: Box::new(MachineCard {
                host: host("relay"),
                link: LinkView::Unreachable {
                    since: NOW,
                    reason: UnreachView::Failed {
                        detail: "connection reset by peer".into(),
                    },
                },
                state: None,
            }),
        },
        FleetEvent::Progress { progress },
        FleetEvent::ProgressCleared { host: host("lab") },
        FleetEvent::Vitals { vitals: vitals() },
        FleetEvent::Commits { commits: commits() },
        FleetEvent::Deployment {
            deployment: deployments[0].clone(),
        },
        FleetEvent::Deployment {
            deployment: endings(&deployments[0]),
        },
        FleetEvent::DeploymentRemoved {
            order: "0000000000005038".into(),
        },
        FleetEvent::Expired,
    ];
    let log = vec![
        LogEvent::Lines {
            lines: log_lines(),
            next: 240,
        },
        LogEvent::Report {
            report: Box::new(report()),
        },
        LogEvent::Ended,
        LogEvent::Expired,
    ];

    #[derive(serde::Serialize)]
    struct Auth {
        hello: Hello,
        signin: SignIn,
        signed_in: SignedIn,
    }
    // RFC 6979 signs deterministically, so a fixed key signs the same bytes
    let browser = Browser::seeded(7);
    let auth = Auth {
        hello: Hello {
            signin: vec![
                "https://lab.tail0000.ts.net:45730".into(),
                "https://oracle.tail0000.ts.net:45730".into(),
            ],
            build: "0.6.0-4f2a9c1".into(),
            schema: SCHEMA,
            control: true,
        },
        signin: signin::request(&browser, "https://coeus.example.com", NOW),
        signed_in: SignedIn {
            token: "v1.eyJ2IjoxfQ.c2lnbmF0dXJl".into(),
            viewer: Viewer {
                login: "r3dlust@github".into(),
                device: "iphone".into(),
                expires_at: Timestamp(NOW.0 + 7 * DAY),
            },
        },
    };

    #[derive(serde::Serialize)]
    struct Contract {
        fleet: Vec<FleetEvent>,
        log: Vec<LogEvent>,
        diff: DiffView,
        page: LogPage,
        past: Past,
        control: Control,
        auth: Auth,
    }
    let contract = Contract {
        fleet,
        log,
        diff: DiffView::from(&diff()),
        page: LogPage {
            lines: log_lines(),
            next: 240,
            live: false,
        },
        past: past(&cards, &deployments),
        control: control(),
        auth,
    };
    serde_json::to_string_pretty(&contract).unwrap() + "\n"
}

fn collect(value: &Value, strings: &mut BTreeSet<String>) {
    match value {
        Value::String(string) => {
            strings.insert(string.clone());
        }
        Value::Array(values) => values.iter().for_each(|value| collect(value, strings)),
        Value::Object(map) => {
            for (key, value) in map {
                strings.insert(key.clone());
                collect(value, strings);
            }
        }
        _ => {}
    }
}
