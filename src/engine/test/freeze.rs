use std::time::Duration;

use crate::{
    common::model::{
        Action, Freeze, FreezeId, FreezeReport, JobId, JobSelector, JobState, MachineView,
        NixOptions, Order, OrderId, Origin, Outcome, Placement, Rejection, Source, Timestamp,
    },
    config::FollowSettings,
    engine::freeze::Freezer,
    testing::{GitFlake, Harness},
};

const HOUR: Duration = Duration::from_secs(3600);
const NOW: Timestamp = Timestamp(1_800_000_000_000);

const MINE: FreezeId = FreezeId(1);
const THEIRS: FreezeId = FreezeId(2);

fn someone() -> Origin {
    Origin::User {
        user: "r3dlust".into(),
        host: "altar".into(),
    }
}

/// a machine's freezer, and how each test asks it
struct Frozen {
    freezer: Freezer,
    state: tempfile::TempDir,
}

impl Frozen {
    fn thawed() -> Self {
        let state = tempfile::tempdir().unwrap();
        Self {
            freezer: Freezer::load(state.path()),
            state,
        }
    }

    /// frozen by [MINE] for an hour from [NOW]
    fn mine() -> Self {
        let mut frozen = Self::thawed();
        frozen.place(MINE, HOUR, NOW);
        frozen
    }

    fn place(&mut self, id: FreezeId, lasts: Duration, now: Timestamp) -> FreezeReport {
        let reason = Some("benchmarks".into());
        self.freezer
            .place(id, someone(), reason, lasts, now)
            .unwrap()
    }

    fn because(reason: Option<&str>) -> Option<String> {
        let mut frozen = Self::thawed();
        let reason = reason.map(str::to_owned);
        let report = frozen
            .freezer
            .place(MINE, someone(), reason, HOUR, NOW)
            .unwrap();
        match report {
            FreezeReport::Frozen(freeze) => freeze.reason,
            other => panic!("not frozen: {other:?}"),
        }
    }

    /// until when the machine is frozen at `now`, also after a restart
    fn until(&self, now: Timestamp) -> Option<Timestamp> {
        let until = |freezer: &Freezer| freezer.current(now).map(|freeze| freeze.until);
        let kept = until(&Freezer::load(self.state.path()));
        assert_eq!(kept, until(&self.freezer), "the file says otherwise");
        kept
    }
}

#[test]
fn a_freeze_holds_until_its_deadline_and_not_a_moment_longer() {
    let mut frozen = Frozen::mine();
    let end = NOW.after(HOUR);
    let last = Timestamp(end.0 - 1);

    assert_eq!(frozen.until(last), Some(end));
    assert_eq!(frozen.until(end), None, "over before anyone cleared it");

    assert_eq!(frozen.freezer.expire(last), None);
    assert_eq!(frozen.freezer.expire(end).map(|over| over.id), Some(MINE));
    assert_eq!(frozen.freezer.expire(end), None, "it ends once");
    assert_eq!(
        frozen.until(NOW),
        None,
        "an ended freeze leaves nothing behind"
    );
}

#[test]
fn a_second_freeze_finds_the_place_taken_until_the_first_ends() {
    let mut frozen = Frozen::mine();
    let end = NOW.after(HOUR);

    let later = NOW.after(HOUR / 2);
    match frozen.place(THEIRS, 2 * HOUR, later) {
        FreezeReport::Taken(freeze) => assert_eq!((freeze.id, freeze.until), (MINE, end)),
        other => panic!("not taken: {other:?}"),
    }
    assert_eq!(frozen.until(later), Some(end));

    assert!(matches!(
        frozen.place(THEIRS, HOUR, end),
        FreezeReport::Frozen(freeze) if freeze.id == THEIRS
    ));
}

#[test]
fn a_repeated_request_finds_its_own_freeze_unchanged() {
    let mut frozen = Frozen::mine();
    let later = NOW.after(HOUR / 2);
    match frozen.place(MINE, HOUR, later) {
        FreezeReport::Frozen(freeze) => {
            assert_eq!((freeze.since, freeze.until), (NOW, NOW.after(HOUR)));
        }
        other => panic!("not frozen: {other:?}"),
    }
}

#[test]
fn extending_moves_the_end_later_and_never_sooner() {
    let mut frozen = Frozen::mine();
    let later = NOW.after(HOUR / 2);
    for (id, lasts, end) in [
        (Some(MINE), HOUR / 4, NOW.after(HOUR)),
        (Some(MINE), HOUR, later.after(HOUR)),
        (None, 2 * HOUR, later.after(2 * HOUR)),
        (None, HOUR, later.after(2 * HOUR)),
    ] {
        assert!(matches!(
            frozen.freezer.extend(id, lasts, later).unwrap(),
            FreezeReport::Frozen(freeze) if freeze.until == end
        ));
        assert_eq!(frozen.until(later), Some(end));
    }
}

#[test]
fn a_freeze_that_is_over_or_someone_elses_cannot_be_extended() {
    let mut frozen = Frozen::mine();
    let gone = |frozen: &mut Frozen, id, now| {
        let report = frozen.freezer.extend(id, HOUR, now).unwrap();
        assert_eq!(report, FreezeReport::Gone, "{id:?}");
    };

    gone(&mut frozen, Some(THEIRS), NOW);
    let end = NOW.after(HOUR);
    gone(&mut frozen, Some(MINE), end);
    gone(&mut frozen, None, end);

    assert!(frozen.freezer.lift(Some(MINE), NOW).unwrap().is_some());
    gone(&mut frozen, Some(MINE), NOW);
    gone(&mut frozen, None, NOW);
}

#[test]
fn only_its_own_id_or_none_lifts_a_freeze() {
    let mut frozen = Frozen::mine();
    assert_eq!(frozen.freezer.lift(Some(THEIRS), NOW).unwrap(), None);
    assert_eq!(frozen.until(NOW), Some(NOW.after(HOUR)));

    let lifted = frozen.freezer.lift(Some(MINE), NOW).unwrap();
    assert_eq!(lifted.map(|freeze| freeze.id), Some(MINE));
    assert_eq!(frozen.until(NOW), None);

    frozen.place(THEIRS, HOUR, NOW);
    let lifted = frozen.freezer.lift(None, NOW).unwrap();
    assert_eq!(lifted.map(|freeze| freeze.id), Some(THEIRS));
    assert_eq!(frozen.freezer.lift(None, NOW).unwrap(), None);
}

#[test]
fn a_reason_is_kept_as_one_short_line() {
    assert_eq!(Frozen::because(None), None);
    assert_eq!(Frozen::because(Some(" \n ")), None);
    assert_eq!(
        Frozen::because(Some(" upstreamer\nbenchmarks ")).as_deref(),
        Some("upstreamer benchmarks")
    );
    let long = format!("x{}", "é".repeat(200));
    assert_eq!(
        Frozen::because(Some(&long)),
        Some(format!("x{}…", "é".repeat(99)))
    );
}

#[test]
fn a_freeze_for_ever_does_not_wrap_around() {
    let mut frozen = Frozen::thawed();
    frozen.place(MINE, Duration::MAX, NOW);
    assert_eq!(frozen.until(NOW), Some(Timestamp(i64::MAX)));
}

#[test]
fn an_unreadable_file_is_no_freeze_and_an_unwritable_one_refuses() {
    let mut frozen = Frozen::mine();
    let file = frozen.state.path().join("freeze.json");
    std::fs::write(&file, "{").unwrap();
    assert!(Freezer::load(frozen.state.path()).current(NOW).is_none());

    // a directory in the file's place takes neither a write nor a removal
    frozen.freezer.lift(None, NOW).unwrap();
    std::fs::create_dir(&file).unwrap();
    let placed = frozen.freezer.place(MINE, someone(), None, HOUR, NOW);
    assert!(placed.is_err());
    assert!(frozen.freezer.current(NOW).is_none());
}

fn order(id: u64, action: Action, source: Source) -> Order {
    Order {
        id: OrderId(id),
        source,
        action,
        options: NixOptions::default(),
        origin: someone(),
        now: false,
    }
}

fn switch(id: u64) -> Order {
    let source = Source::Git {
        rev: "caf4e2b9a1d6c3e8f0b2a4c6d8e0f1a3b5c7d9e1".parse().unwrap(),
        git_ref: Some("main".into()),
    };
    order(id, Action::Switch, source)
}

async fn freeze(harness: &Harness, lasts: Duration) -> Freeze {
    let placed = harness.engine.freeze(MINE, someone(), None, lasts).await;
    match placed.unwrap() {
        FreezeReport::Frozen(freeze) => freeze,
        other => panic!("not frozen: {other:?}"),
    }
}

fn succeeded(view: &MachineView, id: u64) -> bool {
    view.job(JobId(id))
        .is_some_and(|job| job.state == JobState::Finished(Outcome::Succeeded))
}

#[tokio::test]
async fn a_frozen_machine_refuses_every_order_until_it_thaws() {
    let harness = Harness::start(tempfile::tempdir().unwrap()).await;
    let placed = freeze(&harness, HOUR).await;
    assert_eq!(
        harness.engine.watch().borrow().frozen.as_ref(),
        Some(&placed)
    );

    let build = Order {
        action: Action::Build,
        ..switch(2)
    };
    let rollback = order(3, Action::Switch, Source::Generation(3));
    let urgent = Order {
        now: true,
        ..switch(4)
    };
    for order in [switch(1), build, rollback, urgent] {
        assert_eq!(
            harness.engine.deploy(order).await.unwrap(),
            Err(Rejection::Frozen(placed.clone()))
        );
    }

    assert_eq!(harness.engine.thaw(None).await.unwrap(), Some(placed));
    assert_eq!(harness.engine.watch().borrow().frozen, None);
    assert!(harness.engine.deploy(switch(1)).await.unwrap().is_ok());
    harness.shutdown.cancel();
}

#[tokio::test]
async fn jobs_from_before_a_freeze_run_to_their_end() {
    let harness = Harness::start(tempfile::tempdir().unwrap()).await;
    harness.engine.deploy(switch(1)).await.unwrap().unwrap();
    harness.engine.deploy(switch(2)).await.unwrap().unwrap();
    freeze(&harness, HOUR).await;

    let repeated = harness.engine.deploy(switch(2)).await.unwrap().unwrap();
    assert_eq!(
        (repeated.job, repeated.placement),
        (JobId(2), Placement::Duplicate)
    );

    for id in [1, 2] {
        harness.release.notify_one();
        harness.until(|view| succeeded(view, id)).await;
    }
    assert!(harness.engine.deploy(switch(3)).await.unwrap().is_err());
    harness.shutdown.cancel();
}

#[tokio::test]
async fn a_waiting_job_can_still_be_cancelled_while_frozen() {
    let harness = Harness::start(tempfile::tempdir().unwrap()).await;
    harness.engine.deploy(switch(1)).await.unwrap().unwrap();
    harness.engine.deploy(switch(2)).await.unwrap().unwrap();
    freeze(&harness, HOUR).await;

    let second = JobSelector::Id(JobId(2));
    harness.engine.cancel(second).await.unwrap();
    harness
        .until(|view| {
            view.job(JobId(2))
                .is_some_and(|job| job.state == JobState::Finished(Outcome::Cancelled))
        })
        .await;
    harness.shutdown.cancel();
}

#[tokio::test]
async fn a_freeze_outlives_the_daemon() {
    let first = Harness::start(tempfile::tempdir().unwrap()).await;
    let placed = freeze(&first, HOUR).await;
    first.shutdown.cancel();

    let second = Harness::start_with(first.state, first.release.clone()).await;
    assert_eq!(
        second.engine.watch().borrow().frozen.as_ref(),
        Some(&placed)
    );
    assert_eq!(
        second.engine.deploy(switch(1)).await.unwrap(),
        Err(Rejection::Frozen(placed))
    );
    second.shutdown.cancel();
}

/// a frozen machine behind the ref it follows, which it looked up, or `None`
/// where nix cannot look one up
async fn behind(repo: &GitFlake, lasts: Duration) -> Option<(Harness, Freeze)> {
    if !repo.resolvable() {
        return None;
    }
    let follow = FollowSettings {
        git_ref: "deployed".into(),
        interval: Duration::from_secs(15 * 60),
        state_file: None,
    };
    let harness = Harness::following(tempfile::tempdir().unwrap(), repo.url(), follow).await;
    let placed = freeze(&harness, lasts).await;

    let seen = harness.engine.catch_up().await.unwrap().unwrap();
    assert_eq!(seen.rev.to_string(), repo.git(&["rev-parse", "HEAD"]));
    Some((harness, placed))
}

/// when the machine ordered its own catch-up
async fn caught_up(harness: &Harness) -> Timestamp {
    let view = harness.until(|view| view.running.is_some()).await;
    let job = view.running.unwrap().summary;
    assert_eq!(job.origin, Origin::Follow);
    job.ordered_at
}

#[tokio::test]
async fn a_thawed_machine_catches_up_with_what_it_missed() {
    let repo = GitFlake::init();
    let Some((harness, _)) = behind(&repo, HOUR).await else {
        return;
    };
    // several ticks, each of which would order the catch-up
    tokio::time::sleep(Duration::from_millis(500)).await;

    let thawed = Timestamp::now();
    harness.engine.thaw(None).await.unwrap().unwrap();
    assert!(caught_up(&harness).await >= thawed);
    harness.shutdown.cancel();
}

#[tokio::test]
async fn a_machine_catches_up_once_its_freeze_runs_out() {
    let repo = GitFlake::init();
    let Some((harness, placed)) = behind(&repo, Duration::from_secs(2)).await else {
        return;
    };

    assert!(caught_up(&harness).await >= placed.until);
    assert_eq!(harness.engine.watch().borrow().frozen, None);
    harness.shutdown.cancel();
}
