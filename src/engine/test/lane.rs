use crate::{
    common::model::{Action, JobId, Phase, Placement},
    engine::lane::Lane,
};

#[test]
fn an_idle_machine_starts_the_job() {
    let mut lane = Lane::Idle;
    let admitted = lane.admit(JobId(1), Action::Switch, false, None);

    assert_eq!(admitted.placement, Placement::Started);
    assert_eq!(admitted.start, Some(JobId(1)));
    assert_eq!(lane.running(), Some(JobId(1)));
}

#[test]
fn the_newest_order_replaces_the_waiting_one() {
    let mut lane = Lane::Idle;
    lane.admit(JobId(1), Action::Switch, false, None);
    lane.admit(JobId(2), Action::Switch, false, Some(Phase::Building));
    let admitted = lane.admit(JobId(3), Action::Switch, false, Some(Phase::Building));

    assert_eq!(
        admitted.placement,
        Placement::Queued {
            behind: JobId(1),
            replaced: Some(JobId(2))
        }
    );
    assert_eq!(admitted.replaced, Some(JobId(2)));
    assert_eq!(admitted.preempt, None);
    assert_eq!(lane.waiting().first(), Some(JobId(3)));
}

#[test]
fn now_preempts_only_before_activation() {
    let mut lane = Lane::Idle;
    lane.admit(JobId(1), Action::Switch, false, None);
    let admitted = lane.admit(JobId(2), Action::Switch, true, Some(Phase::Building));
    assert_eq!(admitted.preempt, Some(JobId(1)));
    assert_eq!(
        admitted.placement,
        Placement::Preempted { replaced: JobId(1) }
    );

    let mut lane = Lane::Idle;
    lane.admit(JobId(1), Action::Switch, false, None);
    let admitted = lane.admit(JobId(2), Action::Switch, true, Some(Phase::Activating));
    assert_eq!(admitted.preempt, None);
    assert!(matches!(admitted.placement, Placement::Queued { .. }));
}

#[test]
fn finishing_runs_the_waiting_job_and_withdrawing_drops_it() {
    let mut lane = Lane::Idle;
    lane.admit(JobId(1), Action::Switch, false, None);
    lane.admit(JobId(2), Action::Switch, false, Some(Phase::Building));

    assert_eq!(
        lane.finish(JobId(9)),
        None,
        "only the running job can finish"
    );
    assert_eq!(lane.finish(JobId(1)), Some(JobId(2)));
    assert_eq!(lane.running(), Some(JobId(2)));

    lane.admit(JobId(3), Action::Switch, false, Some(Phase::Building));
    assert!(lane.withdraw(JobId(3)));
    assert_eq!(lane.finish(JobId(2)), None);
    assert_eq!(lane, Lane::Idle);
}

#[test]
fn a_build_and_a_deployment_wait_side_by_side() {
    let mut lane = Lane::Idle;
    let mut admit = |job, action| lane.admit(JobId(job), action, false, Some(Phase::Building));
    assert_eq!(admit(1, Action::Build).placement, Placement::Started);
    assert_eq!(admit(2, Action::Build).replaced, None);
    assert_eq!(admit(3, Action::Switch).replaced, None);
    assert_eq!(admit(4, Action::Build).replaced, Some(JobId(2)));
    assert_eq!(admit(5, Action::Boot).replaced, Some(JobId(3)));

    // the deployment goes first, though it is not the oldest one
    assert_eq!(lane.finish(JobId(1)), Some(JobId(5)));
    assert_eq!(lane.finish(JobId(5)), Some(JobId(4)));
    assert_eq!(lane.finish(JobId(4)), None);
    assert_eq!(lane, Lane::Idle);
}
