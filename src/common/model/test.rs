use std::time::Duration;

use serde::{Deserialize, Serialize};

use super::*;

const SHA: &str = "caf4e2b9a1d6c3e8f0b2a4c6d8e0f1a3b5c7d9e1";
const TOPLEVEL: &str = "/nix/store/h0myp2wfggr0x8pfacciv8sfhxyb845d-nixos-system-lab-26.11";

fn summary() -> JobSummary {
    JobSummary {
        id: JobId(42),
        order: OrderId(7),
        source: Source::Git {
            rev: SHA.parse().unwrap(),
            git_ref: Some("main".into()),
        },
        action: Action::Switch,
        origin: Origin::Follow,
        state: JobState::Queued,
        ordered_at: Timestamp(1_000),
        started_at: None,
        finished_at: None,
        toplevel: None,
        attempt: 0,
    }
}

#[test]
fn parses_job_ids_with_or_without_a_hash() {
    assert_eq!("#42".parse::<JobId>().unwrap(), JobId(42));
    assert_eq!("42".parse::<JobId>().unwrap(), JobId(42));
    assert_eq!(JobId(42).to_string(), "#42");
    assert!("#x".parse::<JobId>().is_err());
}

#[test]
fn commit_hashes_round_trip_and_shorten() {
    let sha: CommitSha = SHA.parse().unwrap();
    assert_eq!(sha.to_string(), SHA);
    assert_eq!(sha.short(), "caf4e2b");
    assert!("caf4e2b".parse::<CommitSha>().is_err());
    assert!(SHA.replace('c', "z").parse::<CommitSha>().is_err());
}

#[test]
fn store_paths_expose_their_name() {
    let path: StorePath = TOPLEVEL.parse().unwrap();
    assert_eq!(path.name(), "nixos-system-lab-26.11");
    assert!("/tmp/nix/store/x".parse::<StorePath>().is_err());
    assert!("/nix/store/short-name".parse::<StorePath>().is_err());
}

#[test]
fn nar_hashes_become_single_path_components() {
    let hash = NarHash::try_from("sha256-Qk3+/abcdefghijklmnopqrstuvwxyz0123456789AB=".to_owned())
        .unwrap();
    assert!(!hash.file_name().contains('/'));
    assert!(NarHash::try_from("sha256-../../etc".to_owned()).is_err());
}

#[test]
fn sources_read_like_refs() {
    assert_eq!(summary().source.to_string(), "main@caf4e2b");
    assert_eq!(Source::Generation(41).to_string(), "generation 41");
}

#[test]
fn outcomes_read_as_words_with_why_they_failed() {
    assert_eq!(Outcome::Succeeded.to_string(), "succeeded");
    assert_eq!(
        Outcome::Superseded { by: JobId(12) }.to_string(),
        "superseded by #12"
    );
    assert_eq!(
        Outcome::Failed(Failure::new(Phase::Fetching, "cannot reach github.com")).to_string(),
        "failed while fetching: cannot reach github.com"
    );
    assert_eq!(
        Outcome::RolledBack(Failure::new(Phase::Verifying, "coeusd unreachable")).to_string(),
        "rolled back after verifying: coeusd unreachable"
    );
}

#[test]
fn only_phases_before_activation_are_cancellable() {
    assert!(Phase::Building.is_cancellable());
    assert!(!Phase::Activating.is_cancellable());
    assert!(!Phase::Verifying.is_cancellable());
}

#[test]
fn a_job_view_folds_its_events() {
    let mut view = JobView::queued(summary());
    let events = [
        Stamped {
            at: Timestamp(2_000),
            event: JobEvent::Started {
                attempt: 1,
                pid: 99,
                version: "0.2.0".into(),
            },
        },
        Stamped {
            at: Timestamp(3_000),
            event: JobEvent::Phase(Phase::Building),
        },
        Stamped {
            at: Timestamp(3_500),
            event: JobEvent::Evaluated {
                drv: TOPLEVEL.parse().unwrap(),
                toplevel: TOPLEVEL.parse().unwrap(),
            },
        },
        Stamped {
            at: Timestamp(9_000),
            event: JobEvent::Finished(Outcome::Succeeded),
        },
    ];

    for event in &events[..2] {
        view.apply(event);
    }
    assert_eq!(view.summary.state.phase(), Some(Phase::Building));
    assert_eq!(view.phase_started_at, Some(Timestamp(3_000)));

    for event in &events[2..] {
        view.apply(event);
    }
    assert_eq!(view.summary.state, JobState::Finished(Outcome::Succeeded));
    assert_eq!(view.summary.toplevel.as_ref().unwrap().as_str(), TOPLEVEL);
    assert_eq!(
        view.summary.duration(),
        Some(std::time::Duration::from_secs(7))
    );
}

#[test]
fn job_events_keep_a_stable_json_shape() {
    let stamped = Stamped {
        at: Timestamp(1_794_443_502_123),
        event: JobEvent::Phase(Phase::Activating),
    };

    let json = serde_json::to_string(&stamped).unwrap();
    assert_eq!(
        json,
        r#"{"at":1794443502123,"event":{"phase":"Activating"}}"#
    );
    assert_eq!(
        serde_json::from_str::<Stamped<JobEvent>>(&json).unwrap(),
        stamped
    );
}

#[test]
fn progress_is_unknown_until_nix_announces_work() {
    let mut progress = Progress::default();
    assert_eq!(progress.fraction(), None);

    progress.builds = Tally {
        done: 1,
        expected: 4,
        running: 1,
        failed: 0,
    };
    progress.downloads = Tally {
        done: 3,
        expected: 4,
        running: 0,
        failed: 0,
    };
    assert_eq!(progress.fraction(), Some(0.5));
}

#[test]
fn only_plain_branch_and_tag_names_are_refs() {
    for good in ["main", "feat/coeus", "v1.2.3", "release_2026-11"] {
        assert!(valid_ref(good), "{good}");
    }
    for bad in [
        "", "-x", "/main", "a..b", "a//b", "main.", "a&rev=x", "a?b", "a b", "@{1}",
    ] {
        assert!(!valid_ref(bad), "{bad}");
    }
}

#[test]
fn order_ids_round_trip_through_their_hex() {
    let order = OrderId(0x5f0e_0000_00ab_cdef);
    assert_eq!(order.to_string(), "5f0e000000abcdef");
    assert_eq!("5f0e000000abcdef".parse::<OrderId>().unwrap(), order);
    assert!("5f0e".parse::<OrderId>().is_err());
    assert!("5f0e000000abcdeg".parse::<OrderId>().is_err());
    assert!("+f0e000000abcdef".parse::<OrderId>().is_err());
}

const SNAPSHOT: &str = "sha256-Qk3+/abcdefghijklmnopqrstuvwxyz0123456789AB=";

fn try_of(attempt: u8, id: u64, state: JobState) -> JobSummary {
    let nar_hash: NarHash = SNAPSHOT.parse().unwrap();
    JobSummary {
        id: JobId(id),
        order: bootstrap_order(&nar_hash, attempt),
        state,
        ..summary()
    }
}

fn failed() -> JobState {
    JobState::Finished(Outcome::Failed(Failure::new(Phase::Building, "no")))
}

#[test]
fn bootstrap_orders_are_the_same_for_a_snapshot_and_differ_per_try() {
    let nar_hash: NarHash = SNAPSHOT.parse().unwrap();
    let other: NarHash = SNAPSHOT.replace('Q', "R").parse().unwrap();

    assert_eq!(bootstrap_order(&nar_hash, 0), bootstrap_order(&nar_hash, 0));
    assert_ne!(bootstrap_order(&nar_hash, 0), bootstrap_order(&nar_hash, 1));
    assert_ne!(bootstrap_order(&nar_hash, 0), bootstrap_order(&other, 0));
}

#[test]
fn a_snapshot_never_ordered_is_fresh_with_its_first_order() {
    let nar_hash: NarHash = SNAPSHOT.parse().unwrap();
    let unrelated = summary();

    assert_eq!(
        Attempt::of([&unrelated], &nar_hash),
        Attempt::Fresh(bootstrap_order(&nar_hash, 0))
    );
}

#[test]
fn the_newest_try_of_a_snapshot_decides() {
    let nar_hash: NarHash = SNAPSHOT.parse().unwrap();
    let first = try_of(0, 1, failed());
    let running = try_of(
        1,
        2,
        JobState::Running {
            phase: Phase::Building,
        },
    );
    let done = try_of(1, 2, JobState::Finished(Outcome::Succeeded));

    assert_eq!(
        Attempt::of([&running, &first], &nar_hash),
        Attempt::Running(running.clone())
    );
    assert_eq!(
        Attempt::of([&first, &done], &nar_hash),
        Attempt::Succeeded(done.clone())
    );
    assert_eq!(
        Attempt::of([&first], &nar_hash),
        Attempt::Failed {
            last: first.clone(),
            next: Some(bootstrap_order(&nar_hash, 1)),
        }
    );
}

#[test]
fn a_superseded_try_did_not_switch_the_machine() {
    let nar_hash: NarHash = SNAPSHOT.parse().unwrap();
    let superseded = try_of(
        0,
        1,
        JobState::Finished(Outcome::Superseded { by: JobId(2) }),
    );

    assert!(matches!(
        Attempt::of([&superseded], &nar_hash),
        Attempt::Failed { .. }
    ));
}

#[test]
fn the_last_try_failing_leaves_no_next_order() {
    let nar_hash: NarHash = SNAPSHOT.parse().unwrap();
    let last = try_of(ATTEMPTS - 1, 8, failed());

    assert_eq!(
        Attempt::of([&last], &nar_hash),
        Attempt::Failed { last, next: None }
    );
}

#[test]
fn only_a_release_known_to_answer_is_asked() {
    let lab = |version: &str| HostInfo {
        hostname: "lab".parse().unwrap(),
        platform: Platform::NixOs,
        system: "x86_64-linux".into(),
        version: version.into(),
    };

    for (version, vitals_and_commits, freezes) in [
        ("0.22.99", false, false),
        ("0.3.0", false, false),
        ("0.23.0", true, false),
        ("0.23.5", true, false),
        ("0.24.0", true, true),
        ("0.24.1", true, true),
        ("0.100.0", true, true),
        ("1.0.0", true, true),
        ("0.24.0-rc.1", false, false),
        ("0.24", false, false),
        ("test", false, false),
        ("", false, false),
    ] {
        let host = lab(version);
        assert_eq!(
            host.answers_vitals_and_commits(),
            vitals_and_commits,
            "{version}"
        );
        assert_eq!(host.answers_freezes(), freezes, "{version}");
    }
}

#[test]
fn a_time_too_far_off_is_the_last_one_and_never_wraps() {
    let now = Timestamp(1_800_000_000_000);
    assert_eq!(now.after(Duration::MAX), Timestamp(i64::MAX));
    assert_eq!(
        now.after(Duration::from_millis(u64::MAX)),
        Timestamp(i64::MAX)
    );
}

/// a view as daemons before 0.24 send it, which ends with the recent jobs
#[derive(Serialize, Deserialize)]
struct OldView {
    host: HostInfo,
    system: SystemInfo,
    daemon: DaemonState,
    running: Option<JobView>,
    next: Option<JobSummary>,
    recent: Vec<JobSummary>,
}

fn frozen_view() -> MachineView {
    MachineView {
        host: HostInfo {
            hostname: "lab".parse().unwrap(),
            platform: Platform::NixOs,
            system: "x86_64-linux".into(),
            version: "0.24.0".into(),
        },
        system: SystemInfo {
            current: None,
            generation: Some(41),
            pending_boot: false,
            reboot_required: false,
            deployed: None,
            follow: None,
            fda: FdaStatus::NotApplicable,
            checked_at: Timestamp(1_000),
        },
        daemon: DaemonState::Serving,
        running: None,
        next: None,
        recent: vec![summary()],
        frozen: Some(Freeze {
            id: FreezeId(9),
            by: Origin::Follow,
            reason: Some("benchmarks".into()),
            since: Timestamp(1_000),
            until: Timestamp(2_000),
        }),
    }
}

#[test]
fn old_and_new_daemons_and_clients_read_each_others_views() {
    let new = frozen_view();
    let thawed = MachineView {
        frozen: None,
        ..new.clone()
    };

    let sent = postcard::to_stdvec(&new).unwrap();
    assert_eq!(postcard::from_bytes::<MachineView>(&sent).unwrap(), new);

    let old: OldView = postcard::from_bytes(&sent).unwrap();
    assert_eq!(old.recent, new.recent);
    let sent = postcard::to_stdvec(&old).unwrap();
    assert_eq!(postcard::from_bytes::<MachineView>(&sent).unwrap(), thawed);

    let json = serde_json::to_string(&old).unwrap();
    assert_eq!(serde_json::from_str::<MachineView>(&json).unwrap(), thawed);
}
