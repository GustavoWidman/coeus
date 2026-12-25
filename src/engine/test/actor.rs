use std::{
    collections::VecDeque,
    sync::{Arc, Mutex},
    time::Duration,
};

use gjallar::{Receiver, VapidKey};

use crate::{
    common::model::{
        Action, CancelReport, DaemonState, Failure, JobId, JobSelector, JobState, JobSummary,
        MachineView, NixOptions, Order, OrderId, Origin, Outcome, Phase, Placement, Source,
        StorePath, Timestamp,
    },
    config::PushSettings,
    engine::{SystemFacts, follow::deployed},
    testing::{
        Harness, TOPLEVEL,
        push::{Seen, entry, fake_push_service, settings},
    },
};

fn order(id: u64) -> Order {
    Order {
        id: OrderId(id),
        source: Source::Git {
            rev: "caf4e2b9a1d6c3e8f0b2a4c6d8e0f1a3b5c7d9e1".parse().unwrap(),
            git_ref: Some("main".into()),
        },
        action: Action::Switch,
        options: NixOptions::default(),
        origin: Origin::Follow,
        now: false,
    }
}

fn finished(view: &MachineView, id: u64) -> Option<Outcome> {
    view.recent
        .iter()
        .find(|job| job.id == JobId(id))
        .and_then(|job| match &job.state {
            JobState::Finished(outcome) => Some(outcome.clone()),
            _ => None,
        })
}

#[tokio::test]
async fn runs_an_order_to_completion() {
    let harness = Harness::start(tempfile::tempdir().unwrap()).await;

    let admission = harness.engine.deploy(order(1)).await.unwrap().unwrap();
    assert_eq!(admission.placement, Placement::Started);

    let view = harness
        .until(|view| {
            view.running
                .as_ref()
                .is_some_and(|job| job.summary.state.phase() == Some(Phase::Building))
        })
        .await;
    assert_eq!(
        view.running.unwrap().summary.toplevel.unwrap().as_str(),
        TOPLEVEL
    );

    harness.release.notify_one();
    let view = harness.until(|view| finished(view, 1).is_some()).await;
    assert_eq!(finished(&view, 1), Some(Outcome::Succeeded));
    assert!(view.running.is_none());
    harness.shutdown.cancel();
}

#[tokio::test]
async fn the_newest_order_replaces_the_waiting_one_and_duplicates_are_recognized() {
    let harness = Harness::start(tempfile::tempdir().unwrap()).await;
    harness.engine.deploy(order(1)).await.unwrap().unwrap();
    harness.engine.deploy(order(2)).await.unwrap().unwrap();
    let third = harness.engine.deploy(order(3)).await.unwrap().unwrap();

    assert_eq!(
        third.placement,
        Placement::Queued {
            behind: JobId(1),
            replaced: Some(JobId(2))
        }
    );
    assert_eq!(
        harness
            .engine
            .deploy(order(3))
            .await
            .unwrap()
            .unwrap()
            .placement,
        Placement::Duplicate
    );

    let view = harness.until(|view| finished(view, 2).is_some()).await;
    assert_eq!(
        finished(&view, 2),
        Some(Outcome::Superseded { by: JobId(3) })
    );

    harness.release.notify_one();
    harness.until(|view| finished(view, 1).is_some()).await;
    harness.release.notify_one();
    let view = harness.until(|view| finished(view, 3).is_some()).await;
    assert_eq!(finished(&view, 3), Some(Outcome::Succeeded));
    harness.shutdown.cancel();
}

#[tokio::test]
async fn a_build_waits_behind_a_deployment_instead_of_replacing_it() {
    let first = Harness::start(tempfile::tempdir().unwrap()).await;
    for id in 1..=3 {
        let mut order = order(id);
        if id == 3 {
            order.action = Action::Build;
        }
        first.engine.deploy(order).await.unwrap().unwrap();
    }

    let view = first.until(|view| view.next.is_some()).await;
    assert_eq!(view.next.as_ref().unwrap().id, JobId(2));
    assert_eq!(finished(&view, 2), None);
    // the view names one waiting job, and the other is still to be found
    let (build, _) = first.engine.locate(JobSelector::Id(JobId(3))).unwrap();
    assert_eq!(build.state, JobState::Queued);
    assert!(first.engine.locate(JobSelector::Id(JobId(4))).is_none());

    // both outlive the daemon
    first.shutdown.cancel();
    let second = Harness::start_with(first.state, first.release.clone()).await;
    for id in 1..=3 {
        second.release.notify_one();
        let view = second.until(|view| finished(view, id).is_some()).await;
        assert_eq!(finished(&view, id), Some(Outcome::Succeeded));
    }
    second.shutdown.cancel();
}

#[tokio::test]
async fn cancels_waiting_and_running_jobs() {
    let harness = Harness::start(tempfile::tempdir().unwrap()).await;
    harness.engine.deploy(order(1)).await.unwrap().unwrap();
    harness.engine.deploy(order(2)).await.unwrap().unwrap();

    assert_eq!(
        harness
            .engine
            .cancel(JobSelector::Id(JobId(2)))
            .await
            .unwrap(),
        CancelReport::Withdrawn(JobId(2))
    );
    assert_eq!(
        harness.engine.cancel(JobSelector::Current).await.unwrap(),
        CancelReport::Stopping(JobId(1))
    );

    harness.release.notify_one();
    let view = harness.until(|view| finished(view, 1).is_some()).await;
    assert_eq!(finished(&view, 1), Some(Outcome::Cancelled));
    assert_eq!(finished(&view, 2), Some(Outcome::Cancelled));
    harness.shutdown.cancel();
}

#[tokio::test]
async fn rejects_what_the_platform_cannot_do() {
    let harness = Harness::start(tempfile::tempdir().unwrap()).await;
    let mut boot = order(1);
    boot.action = Action::Boot;

    assert!(harness.engine.deploy(boot).await.unwrap().is_err());
    harness.shutdown.cancel();
}

#[tokio::test]
async fn picks_up_the_jobs_left_on_disk() {
    let state = tempfile::tempdir().unwrap();
    {
        let harness = Harness::start(tempfile::TempDir::new_in(state.path()).unwrap()).await;
        drop(harness);
    }

    let first = Harness::start(state).await;
    first.engine.deploy(order(1)).await.unwrap().unwrap();
    first.engine.deploy(order(2)).await.unwrap().unwrap();
    first.until(|view| view.next.is_some()).await;
    first.shutdown.cancel();
    first.release.notify_one();
    tokio::time::sleep(Duration::from_millis(200)).await;

    let second = Harness::start_with(first.state, first.release.clone()).await;
    let view = second
        .until(|view| finished(view, 1).is_some() && view.running.is_some())
        .await;
    assert_eq!(finished(&view, 1), Some(Outcome::Succeeded));
    assert_eq!(view.running.unwrap().summary.id, JobId(2));

    second.release.notify_one();
    second.until(|view| finished(view, 2).is_some()).await;
    second.shutdown.cancel();
}

#[tokio::test(start_paused = true)]
async fn gives_up_on_runners_that_never_start() {
    let harness = Harness::start(tempfile::tempdir().unwrap()).await;
    harness
        .stillborn
        .store(true, std::sync::atomic::Ordering::SeqCst);

    harness.engine.deploy(order(1)).await.unwrap().unwrap();
    let view = harness.until(|view| finished(view, 1).is_some()).await;

    let Some(Outcome::Failed(failure)) = finished(&view, 1) else {
        panic!("the job must fail");
    };
    assert_eq!(failure.phase, Phase::Preparing);
    assert!(
        failure.message.contains("runner.log"),
        "{}",
        failure.message
    );
    harness.shutdown.cancel();
}

#[tokio::test]
async fn a_summary_that_cannot_be_written_does_not_wedge_the_machine() {
    use std::os::unix::fs::PermissionsExt;

    let harness = Harness::start(tempfile::tempdir().unwrap()).await;
    harness.engine.deploy(order(1)).await.unwrap().unwrap();
    harness
        .until(|view| {
            view.running
                .as_ref()
                .is_some_and(|job| job.summary.toplevel.is_some())
        })
        .await;

    let job = harness.state.path().join("jobs/000001");
    let mode =
        |bits| std::fs::set_permissions(&job, std::fs::Permissions::from_mode(bits)).unwrap();
    mode(0o555);
    harness.release.notify_one();

    let view = harness.until(|view| finished(view, 1).is_some()).await;
    mode(0o755);
    assert_eq!(finished(&view, 1), Some(Outcome::Succeeded));
    assert!(
        !job.join("summary.json").exists(),
        "the summary could not be written"
    );

    let admission = harness.engine.deploy(order(2)).await.unwrap().unwrap();
    assert_eq!(
        admission.placement,
        Placement::Started,
        "the lane is free again"
    );
    harness.shutdown.cancel();
}

#[tokio::test]
async fn refuses_refs_that_are_not_branch_or_tag_names() {
    let harness = Harness::start(tempfile::tempdir().unwrap()).await;
    let mut sneaky = order(1);
    sneaky.source = Source::Git {
        rev: "caf4e2b9a1d6c3e8f0b2a4c6d8e0f1a3b5c7d9e1".parse().unwrap(),
        git_ref: Some("main&dir=../../etc".into()),
    };

    assert!(matches!(
        harness.engine.deploy(sneaky).await.unwrap(),
        Err(crate::common::model::Rejection::InvalidRef(_))
    ));
    harness.shutdown.cancel();
}

#[test]
fn a_boot_the_machine_rebooted_into_is_its_deployment() {
    let toplevel: StorePath = TOPLEVEL.parse().unwrap();
    let boot = JobSummary {
        id: JobId(2),
        order: OrderId(9),
        source: order(1).source,
        action: Action::Boot,
        origin: Origin::Follow,
        state: JobState::Finished(Outcome::Succeeded),
        ordered_at: Timestamp(1_000),
        started_at: Some(Timestamp(1_000)),
        finished_at: Some(Timestamp(2_000)),
        toplevel: Some(toplevel.clone()),
        attempt: 1,
    };
    let recent = VecDeque::from([boot.clone()]);
    let facts = |current: Option<StorePath>| SystemFacts {
        current,
        switched_at: Some(Timestamp(1_500)),
        ..SystemFacts::default()
    };

    let rebooted = deployed(&recent, &facts(Some(toplevel))).unwrap();
    assert_eq!(rebooted.source, Some(&boot.source));
    assert_eq!(rebooted.at, Timestamp(2_000));

    // not rebooted yet: the machine runs what it ran, switched outside coeus
    let stock = "/nix/store/0123456789abcdfghijklmnpqrsvwxyz-nixos-system-nixos-25.11";
    let pending = deployed(&recent, &facts(Some(stock.parse().unwrap()))).unwrap();
    assert_eq!(pending.source, None);
    assert_eq!(pending.at, Timestamp(1_500));
}

/// orders job `id` and lets its runner finish it
async fn run(harness: &Harness, order: Order) {
    let id = order.id.0;
    harness.engine.deploy(order).await.unwrap().unwrap();
    harness.release.notify_one();
    harness.until(|view| finished(view, id).is_some()).await;
}

/// a push service, and settings that reach it with `device` subscribed
async fn subscribed(device: &str) -> (PushSettings, Arc<Mutex<Seen>>, tempfile::TempDir) {
    let receiver = Receiver::generate().unwrap();
    let (service, seen) = fake_push_service(receiver.clone()).await;
    let files = tempfile::tempdir().unwrap();
    let entries = [entry(
        device,
        &receiver,
        &format!("{service}/push/{device}"),
    )];
    let push = settings(files.path(), &VapidKey::generate().unwrap(), &entries);
    (push, seen, files)
}

/// each notification the service received with its urgency, once there are
/// `count` of them
async fn received(seen: &Mutex<Seen>, count: usize) -> Vec<(serde_json::Value, String)> {
    let all = || {
        let seen = seen.lock().unwrap();
        let notifications = seen.payloads.values().flatten();
        notifications
            .map(|payload| payload["notification"].clone())
            .zip(seen.urgencies.iter().cloned())
            .collect::<Vec<_>>()
    };
    let reached = tokio::time::timeout(Duration::from_secs(30), async {
        loop {
            let received = all();
            if received.len() >= count {
                return received;
            }
            tokio::time::sleep(Duration::from_millis(20)).await;
        }
    })
    .await;
    reached.unwrap_or_else(|_| panic!("received only {:?}", all()))
}

#[tokio::test(flavor = "multi_thread")]
async fn a_catch_up_is_pushed_and_a_deploy_is_not() {
    let (push, seen, _files) = subscribed("phone").await;
    let harness = Harness::pushing(tempfile::tempdir().unwrap(), push).await;

    let mut deploy = order(1);
    deploy.origin = Origin::User {
        user: "gustavo".into(),
        host: "altar".into(),
    };
    run(&harness, deploy).await;
    run(&harness, order(2)).await;

    let received = received(&seen, 1).await;
    assert_eq!(received.len(), 1, "{received:?}");
    let (notice, urgency) = &received[0];
    assert_eq!(notice["title"], "lab caught up to caf4e2b");
    assert_eq!(
        notice["navigate"],
        "https://coeus.example.com/machines/lab/jobs/2"
    );
    assert_eq!(notice["tag"], "catch-up/lab");
    assert_eq!(urgency, "normal");
    harness.shutdown.cancel();
}

#[tokio::test(flavor = "multi_thread")]
async fn a_failing_catch_up_is_pushed_once_its_tries_run_out() {
    let (push, seen, _files) = subscribed("phone").await;
    let harness = Harness::pushing(tempfile::tempdir().unwrap(), push).await;
    *harness.outcome.lock().unwrap() = Outcome::Failed(Failure::new(
        Phase::Fetching,
        "could not resolve github.com",
    ));

    run(&harness, order(1)).await;
    run(&harness, order(2)).await;
    run(&harness, order(3)).await;

    let received = received(&seen, 1).await;
    assert_eq!(received.len(), 1, "{received:?}");
    let (notice, urgency) = &received[0];
    assert_eq!(notice["title"], "lab stopped catching up to caf4e2b");
    assert_eq!(
        notice["body"],
        "failed fetching 3 times: could not resolve github.com\ntries again when main moves"
    );
    assert_eq!(
        notice["navigate"],
        "https://coeus.example.com/machines/lab/jobs/3"
    );
    assert_eq!(urgency, "high");
    harness.shutdown.cancel();
}

#[tokio::test(flavor = "multi_thread")]
async fn a_restart_waits_for_the_push_in_flight() {
    let (push, seen, _files) = subscribed("held").await;
    seen.lock().unwrap().hold.send_replace(true);
    let harness = Harness::pushing(tempfile::tempdir().unwrap(), push).await;

    harness.engine.deploy(order(1)).await.unwrap().unwrap();
    // a newer configuration lands while the job runs
    std::fs::write(harness.state.path().join("coeusd.toml"), "[settings]\n").unwrap();
    harness.release.notify_one();
    harness.until(|view| finished(view, 1).is_some()).await;

    received(&seen, 1).await;
    harness
        .until(|view| view.daemon == DaemonState::Restarting)
        .await;
    assert!(
        !harness.restart.is_cancelled(),
        "coeusd exits with the push still unanswered"
    );

    seen.lock().unwrap().hold.send_replace(false);
    tokio::time::timeout(Duration::from_secs(10), harness.restart.cancelled())
        .await
        .expect("coeusd never exits once the push is answered");
    harness.shutdown.cancel();
}
