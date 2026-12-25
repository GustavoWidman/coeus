//! what the dashboard remembers of the fleet, from the views and the past
//! machines report

use std::time::Instant;

use super::{
    ORDERED, RELEASE, SHA, catch_up, deployments_with, following, git, host, job, machine, release,
    running, succeeded, view,
};
use crate::{
    client::{FleetEvent, Link, Offline, Unreach},
    common::model::{
        Action, Failure, Hostname, JobId, JobState, JobSummary, MachineView, Outcome, Phase,
        Timestamp,
    },
    web::{
        fleet::{Aggregator, Input},
        jobs::Jobs,
        view::{CommitView, DeploymentView, JobStateView, MachineState, OutcomeView, Verdict},
    },
};

const MINUTE: i64 = 60_000;
const DAY: i64 = 24 * 60 * MINUTE;

/// an aggregator over `hosts` that reads no logs
fn aggregator(hosts: &[&str]) -> Aggregator {
    let hosts: Vec<Hostname> = hosts.iter().map(|name| host(name)).collect();
    Aggregator::new(&hosts, Jobs::new(super::sse::nowhere(&["nowhere"])))
}

fn show(fleet: &mut Aggregator, at: i64, view: MachineView) -> bool {
    fleet.apply(Input::Fleet {
        at: Timestamp(ORDERED.0 + at),
        event: FleetEvent::View {
            host: view.host.hostname.clone(),
            view: Box::new(view),
        },
    })
}

fn tell(fleet: &mut Aggregator, name: &str, jobs: Vec<JobSummary>) -> bool {
    fleet.apply(Input::History {
        host: host(name),
        jobs,
    })
}

/// the machine's finished jobs `ids`, each an order of its own, placed a
/// minute apart
fn past(ids: impl DoubleEndedIterator<Item = u64>) -> Vec<JobSummary> {
    ids.rev()
        .map(|id| job(id, id, id as i64 * MINUTE, succeeded()))
        .collect()
}

/// how many jobs each machine still has to be asked for
fn missing(fleet: &Aggregator) -> Vec<(usize, u32)> {
    fleet.state().past.missing().collect()
}

fn remembered(fleet: &Aggregator, place: usize) -> Vec<u64> {
    let jobs = fleet.state().past.finished(place);
    jobs.map(|job| job.id).collect()
}

fn state<'a>(fleet: &'a Aggregator, name: &str) -> &'a MachineState {
    let place = fleet.state().place(&host(name)).unwrap();
    let card = &fleet.state().machines[place].value;
    card.state.as_ref().unwrap()
}

/// the deployments streamed, newest first, each with the seq it changed at
fn streamed(fleet: &Aggregator) -> Vec<(u64, DeploymentView)> {
    let mut deployments: Vec<(u64, DeploymentView)> = fleet
        .state()
        .deployments
        .values()
        .filter_map(|known| Some((known.rev, known.value.as_deref()?.clone())))
        .collect();
    deployments.sort_by_key(|(_, deployment)| std::cmp::Reverse(deployment.ordered_at));
    deployments
}

fn commit(rev: &str, at: i64) -> CommitView {
    CommitView {
        rev: rev.into(),
        subject: format!("commit {}", &rev[..7]),
        author: "Gustavo".into(),
        committed_at: Timestamp(ORDERED.0 + at),
    }
}

#[test]
fn a_machine_with_more_jobs_than_a_view_holds_is_asked_for_its_past_once() {
    let mut fleet = aggregator(&["lab"]);
    show(&mut fleet, 0, machine("lab", past(53..=60)));
    assert_eq!(missing(&fleet), [(0, 500)]);

    // a view that comes while the machine is asked changes nothing about it
    show(&mut fleet, 1, machine("lab", past(54..=61)));
    assert_eq!(missing(&fleet), [(0, 500)]);

    assert!(tell(&mut fleet, "lab", past(1..=61)));
    assert_eq!(missing(&fleet), []);
    assert_eq!(remembered(&fleet, 0), (1..=61).rev().collect::<Vec<_>>());

    show(&mut fleet, 2, machine("lab", past(55..=62)));
    assert_eq!(missing(&fleet), []);
    assert_eq!(remembered(&fleet, 0).len(), 62);
}

#[test]
fn a_machine_with_fewer_jobs_than_a_view_holds_has_no_other_past() {
    let mut fleet = aggregator(&["lab"]);
    show(&mut fleet, 0, machine("lab", past(1..=7)));

    assert_eq!(missing(&fleet), []);
    assert_eq!(remembered(&fleet, 0), [7, 6, 5, 4, 3, 2, 1]);
}

#[test]
fn a_machine_that_worked_unseen_is_asked_only_for_what_is_missing() {
    let mut fleet = aggregator(&["lab"]);
    show(&mut fleet, 0, machine("lab", past(3..=10)));
    tell(&mut fleet, "lab", past(1..=10));

    show(&mut fleet, 1, machine("lab", past(23..=30)));
    assert_eq!(missing(&fleet), [(0, 20)]);
    tell(&mut fleet, "lab", past(11..=30));
    assert_eq!(missing(&fleet), []);
    assert_eq!(remembered(&fleet, 0), (1..=30).rev().collect::<Vec<_>>());
}

#[test]
fn a_machine_set_up_again_starts_its_past_over() {
    let mut fleet = aggregator(&["lab"]);
    show(&mut fleet, 0, machine("lab", past(1..=7)));

    let again = job(1, 0xbeef, DAY, succeeded());
    show(&mut fleet, DAY, machine("lab", vec![again]));

    assert_eq!(remembered(&fleet, 0), [1]);
    let orders: Vec<String> = streamed(&fleet)
        .into_iter()
        .map(|(_, deployment)| deployment.order)
        .collect();
    assert_eq!(orders, ["000000000000beef"]);
}

#[test]
fn a_machine_out_of_reach_keeps_its_past() {
    let mut fleet = aggregator(&["lab"]);
    show(&mut fleet, 0, machine("lab", past(53..=60)));
    tell(&mut fleet, "lab", past(1..=60));
    let before = streamed(&fleet);

    fleet.apply(Input::Fleet {
        at: Timestamp(ORDERED.0 + DAY),
        event: FleetEvent::Link {
            host: host("lab"),
            link: Link::Unreachable(Unreach::Offline(Offline { last_seen: None })),
        },
    });

    assert_eq!(streamed(&fleet), before);
    assert_eq!(remembered(&fleet, 0).len(), 60);
}

#[test]
fn the_newest_orders_are_streamed_and_all_of_the_last_three_weeks_up_to_fifty() {
    let every = |gap: i64, ids: std::ops::RangeInclusive<u64>| -> Vec<JobSummary> {
        let newest = *ids.end();
        ids.rev()
            .map(|id| job(id, id, (id as i64 - newest as i64) * gap, succeeded()))
            .collect()
    };
    let count = |jobs: Vec<JobSummary>| {
        let mut fleet = aggregator(&["lab"]);
        show(&mut fleet, 0, view("lab"));
        tell(&mut fleet, "lab", jobs);
        streamed(&fleet).len()
    };

    // however old they are
    assert_eq!(count(every(5 * DAY, 1..=30)), 20);
    // today and the 21 days before it
    assert_eq!(count(every(DAY / 2, 1..=100)), 43);
    assert_eq!(count(every(MINUTE, 1..=100)), 50);
    assert_eq!(count(every(MINUTE, 1..=3)), 3);
}

#[test]
fn a_deployment_that_leaves_the_stream_is_removed_from_browsers() {
    let mut fleet = aggregator(&["lab"]);
    show(&mut fleet, 0, view("lab"));
    let old: Vec<JobSummary> = (1..=20)
        .rev()
        .map(|id| job(id, id, id as i64 * MINUTE - 30 * DAY, succeeded()))
        .collect();
    tell(&mut fleet, "lab", old);
    assert_eq!(streamed(&fleet).len(), 20);

    show(
        &mut fleet,
        1,
        machine("lab", vec![job(21, 21, 0, running())]),
    );

    assert_eq!(streamed(&fleet).len(), 20);
    let first = &fleet.state().deployments["0000000000000001"];
    assert_eq!(first.value, None);
}

#[test]
fn a_page_of_orders_goes_on_strictly_before_the_last_one() {
    let mut fleet = aggregator(&["altar", "lab"]);
    // orders 1 to 9, 4 and 5 in the same instant
    let at = |id: u64| if id == 5 { 4 } else { id } as i64 * MINUTE;
    let jobs = |ids: &[u64]| -> Vec<JobSummary> {
        ids.iter()
            .rev()
            .map(|id| job(*id, *id, at(*id), succeeded()))
            .collect()
    };
    tell(&mut fleet, "altar", jobs(&[1, 3, 5, 7, 9]));
    tell(&mut fleet, "lab", jobs(&[2, 4, 6, 8]));
    let page = |before: Option<i64>, limit| {
        let before = before.map(|minutes| Timestamp(ORDERED.0 + minutes * MINUTE));
        fleet.state().past.orders_page(before, limit)
    };

    assert_eq!(page(None, 3), (vec![9, 8, 7], true));
    // five and four would be torn apart, and the next page would miss four
    assert_eq!(page(Some(7), 2), (vec![6, 5, 4], true));
    assert_eq!(page(Some(4), 3), (vec![3, 2, 1], false));
    assert_eq!(page(Some(1), 3), (vec![], false));
}

#[test]
fn a_page_of_a_machine_s_jobs_goes_on_from_a_job_the_browser_has() {
    let mut fleet = aggregator(&["lab"]);
    tell(&mut fleet, "lab", past(1..=9));
    let page = |before, limit| {
        let (jobs, more) = fleet.state().past.page(0, before, limit);
        (jobs.iter().map(|job| job.id).collect::<Vec<_>>(), more)
    };

    assert_eq!(page(None, 3), (vec![9, 8, 7], true));
    assert_eq!(page(Some(7), 3), (vec![6, 5, 4], true));
    assert_eq!(page(Some(4), 3), (vec![3, 2, 1], false));
}

#[test]
fn a_build_is_no_deploy_and_nobody_follows_it() {
    let build = |id, state| JobSummary {
        action: Action::Build,
        ..release(id, id, id as i64 * MINUTE, state)
    };
    let failed = JobState::Finished(Outcome::Failed(Failure::new(Phase::Building, "boom")));
    let mut fleet = aggregator(&["altar", "lab"]);
    let mut recent: Vec<JobSummary> = (2..=9).rev().map(|id| build(id, failed.clone())).collect();
    show(&mut fleet, 0, machine("lab", recent.clone()));
    show(&mut fleet, 0, following(view("altar"), "main", RELEASE));
    recent.push(job(1, 1, MINUTE, succeeded()));
    assert_eq!(state(&fleet, "lab").last_deploy, None);
    tell(&mut fleet, "lab", recent);

    assert_eq!(
        state(&fleet, "lab").last_deploy.as_ref().unwrap().id,
        1,
        "the deploy its view no longer holds"
    );
    let (_, preview) = &streamed(&fleet)[0];
    assert_eq!(preview.rows.len(), 1, "{:?}", preview.rows);
}

#[test]
fn a_machine_that_slept_through_a_deployment_is_not_waited_for_once_a_newer_one_came() {
    let mut fleet = aggregator(&["lab", "laptop"]);
    let old = job(1, 1, 0, succeeded());
    show(
        &mut fleet,
        0,
        following(machine("lab", vec![old.clone()]), "deployed", SHA),
    );
    // the last it saw of the ref, before it went to sleep
    let mut laptop = following(view("laptop"), "deployed", SHA);
    let latest = laptop.system.follow.as_mut().unwrap().latest.as_mut();
    latest.unwrap().committed_at = Timestamp(ORDERED.0 - DAY);
    show(&mut fleet, 0, laptop);
    let verdicts = |fleet: &Aggregator, at: usize| -> Vec<Verdict> {
        let rows = &streamed(fleet)[at].1.rows;
        rows.iter().map(|row| row.verdict).collect()
    };
    assert_eq!(verdicts(&fleet, 0), [Verdict::Done, Verdict::Pending]);

    let new = release(2, 2, MINUTE, running());
    show(
        &mut fleet,
        1,
        following(machine("lab", vec![new, old]), "deployed", RELEASE),
    );

    assert_eq!(verdicts(&fleet, 0), [Verdict::Running, Verdict::Pending]);
    assert_eq!(verdicts(&fleet, 1), [Verdict::Done]);
}

#[test]
fn a_machine_that_caught_up_long_ago_keeps_its_row_after_it_stops_following() {
    let mut laptop = following(
        machine("laptop", vec![catch_up(7, "deployed", succeeded())]),
        "deployed",
        SHA,
    );
    laptop.system.follow.as_mut().unwrap().paused = true;
    let mut fleet = aggregator(&["lab", "laptop"]);
    show(
        &mut fleet,
        0,
        machine("lab", vec![release(1, 1, 0, succeeded())]),
    );
    show(&mut fleet, 0, laptop);

    let row = streamed(&fleet)[0].1.rows[1].clone();
    assert_eq!((row.verdict, row.job.unwrap().id), (Verdict::CaughtUp, 7));
}

#[test]
fn a_commit_ordered_again_is_followed_from_its_last_order() {
    let mut fleet = aggregator(&["lab", "nova", "laptop"]);
    let follows = |jobs: Vec<JobSummary>, name| following(machine(name, jobs), "deployed", RELEASE);
    let interrupted = JobState::Finished(Outcome::Interrupted);
    let tries = vec![
        release(2, 2, MINUTE, succeeded()),
        release(1, 1, 0, interrupted),
    ];
    show(&mut fleet, 0, follows(tries, "lab"));
    let nova = vec![release(1, 2, MINUTE, succeeded())];
    show(&mut fleet, 0, follows(nova, "nova"));
    show(&mut fleet, 0, follows(Vec::new(), "laptop"));
    let hosts = |at: usize| -> Vec<String> {
        let deployment = streamed(&fleet)[at].1.clone();
        let rows = deployment.rows.iter();
        rows.map(|row| row.host.to_string()).collect()
    };
    assert_eq!(hosts(0), ["lab", "nova", "laptop"]);
    assert_eq!(hosts(1), ["lab"]);

    let caught = vec![catch_up(7, "deployed", succeeded())];
    show(&mut fleet, 1, follows(caught.clone(), "laptop"));
    // lab is ordered the same commit once more, after the laptop took it
    let lab = vec![
        release(3, 3, 5 * MINUTE, succeeded()),
        release(2, 2, MINUTE, succeeded()),
    ];
    show(&mut fleet, 2, follows(lab, "lab"));
    let rows = |at: usize| -> Vec<(String, Verdict)> {
        let deployment = streamed(&fleet)[at].1.clone();
        let rows = deployment.rows.into_iter();
        rows.map(|row| (row.host.to_string(), row.verdict))
            .collect()
    };
    assert_eq!(
        rows(1),
        [
            ("lab".into(), Verdict::Done),
            ("nova".into(), Verdict::Done),
            ("laptop".into(), Verdict::CaughtUp),
        ]
    );
    let again = rows(0);
    assert!(
        !again.contains(&("nova".into(), Verdict::CaughtUp)),
        "{again:?}"
    );
}

#[test]
fn a_running_deployment_never_reorders_its_rows() {
    let names = ["altar", "lab", "nova", "oracle"];
    let mut fleet = aggregator(&names);
    for name in names {
        show(&mut fleet, 0, view(name));
    }
    // the machines of the wave answer out of order, each by its own clock
    let ordered = [
        ("oracle", 0, 40),
        ("altar", 900, 10),
        ("nova", 400, 30),
        ("lab", 700, 20),
    ];
    let phases = [Phase::Fetching, Phase::Building, Phase::Activating];
    let steps = phases
        .map(|phase| JobState::Running { phase })
        .into_iter()
        .chain([succeeded()]);
    for (name, at, id) in ordered {
        show(
            &mut fleet,
            1,
            machine(name, vec![release(id, 1, at, JobState::Queued)]),
        );
    }

    for step in steps {
        for (name, at, id) in ordered {
            show(
                &mut fleet,
                2,
                machine(name, vec![release(id, 1, at, step.clone())]),
            );
            let (_, deployment) = &streamed(&fleet)[0];
            let hosts: Vec<&str> = deployment
                .rows
                .iter()
                .map(|row| row.host.as_str())
                .collect();
            assert_eq!(hosts, names, "after {name} went to {step:?}");
            assert_eq!(deployment.waves.len(), 1);
            assert_eq!(deployment.waves[0].hosts, names.map(host));
        }
    }
}

#[test]
fn a_job_that_moves_on_touches_its_own_deployment_alone() {
    let mut fleet = aggregator(&["altar", "lab"]);
    show(&mut fleet, 0, view("altar"));
    show(&mut fleet, 0, view("lab"));
    tell(&mut fleet, "altar", past(1..=30));
    let step = |phase| {
        let state = JobState::Running { phase };
        machine("lab", vec![release(40, 0xa1, DAY, state)])
    };
    show(&mut fleet, 1, step(Phase::Evaluating));
    let before = streamed(&fleet);

    let seq = fleet.state().seq;
    assert!(show(&mut fleet, 2, step(Phase::Building)));
    let after = streamed(&fleet);
    let changed: Vec<&str> = after
        .iter()
        .filter(|(rev, _)| *rev > seq)
        .map(|(_, deployment)| deployment.order.as_str())
        .collect();
    assert_eq!(changed, ["00000000000000a1"]);
    assert_eq!(before[1..], after[1..]);

    let seq = fleet.state().seq;
    assert!(!show(&mut fleet, 3, step(Phase::Building)));
    assert_eq!(fleet.state().seq, seq);
}

/// `n` as a commit hash
fn rev(n: u64) -> String {
    format!("{n:040x}")
}

fn deploy(id: u64, n: u64, git_ref: &str, state: JobState) -> JobSummary {
    JobSummary {
        source: git(&rev(n), git_ref),
        ..job(id, id, id as i64 * MINUTE, state)
    }
}

/// commits 9 to 1, newest first; 6 previews an update on its own branch
fn commits() -> Vec<CommitView> {
    (1..=9)
        .rev()
        .map(|n| commit(&rev(n), n as i64 * MINUTE))
        .collect()
}

#[test]
fn a_deployment_brings_the_commits_since_the_last_one_that_reached_a_machine() {
    let failed = JobState::Finished(Outcome::Failed(Failure::new(Phase::Evaluating, "boom")));
    let preview = JobSummary {
        action: Action::Build,
        ..deploy(3, 6, "flake-update", succeeded())
    };
    let cards = [super::card(&machine(
        "lab",
        vec![
            deploy(5, 8, "main", running()),
            deploy(4, 5, "main", failed),
            preview,
            deploy(2, 4, "main", succeeded()),
            deploy(1, 2, "main", succeeded()),
        ],
    ))];

    let brought = |commits| -> Vec<Vec<String>> {
        deployments_with(&cards, commits)
            .into_iter()
            .map(|deployment| deployment.commits)
            .collect()
    };
    let revs = |ns: &[u64]| ns.iter().map(|n| rev(*n)).collect::<Vec<_>>();
    assert_eq!(
        brought(commits()),
        [
            // the one before it reached nothing, and 6 is on another branch
            revs(&[8, 7, 5]),
            revs(&[5]),
            revs(&[]),
            revs(&[4, 3]),
            // nothing is known of what came before
            revs(&[]),
        ]
    );
    assert!(brought(Vec::new()).iter().all(Vec::is_empty));
}

#[test]
fn a_deployment_lists_thirty_commits_at_most() {
    let commits = (1..=60).rev().map(|n| commit(&rev(n), n as i64)).collect();
    let cards = [super::card(&machine(
        "lab",
        vec![
            deploy(2, 60, "main", succeeded()),
            deploy(1, 1, "main", succeeded()),
        ],
    ))];

    let newest = &deployments_with(&cards, commits)[0];

    assert_eq!(newest.commits.len(), 30);
    assert_eq!(newest.commits[0], rev(60));
}

#[test]
fn a_machine_is_behind_by_the_commits_its_ref_has_and_it_does_not() {
    let mut lab = following(view("lab"), "deployed", &rev(8));
    lab.system.deployed = Some(git(&rev(4), "main"));
    let mut fleet = aggregator(&["lab"]);
    show(&mut fleet, 0, lab.clone());
    let behind = |fleet: &Aggregator| state(fleet, "lab").follow.as_ref().unwrap().behind;
    assert_eq!(behind(&fleet), None);

    assert!(fleet.apply(Input::Commits(commits())));
    assert_eq!(behind(&fleet), Some(4));
    assert!(!fleet.apply(Input::Commits(commits())));

    lab.system.deployed = Some(git(&rev(8), "main"));
    show(&mut fleet, 1, lab.clone());
    assert_eq!(behind(&fleet), Some(0));

    lab.system.deployed = Some(git(&rev(77), "main"));
    show(&mut fleet, 2, lab);
    assert_eq!(behind(&fleet), None);
}

#[test]
fn a_superseded_job_is_told_apart_from_the_order_that_took_its_place() {
    let by = JobState::Finished(Outcome::Superseded { by: JobId(2) });
    let mut fleet = aggregator(&["lab"]);
    show(
        &mut fleet,
        0,
        machine(
            "lab",
            vec![deploy(2, 2, "main", succeeded()), deploy(1, 1, "main", by)],
        ),
    );

    let verdicts: Vec<Verdict> = streamed(&fleet)
        .iter()
        .map(|(_, deployment)| deployment.rows[0].verdict)
        .collect();
    assert_eq!(verdicts, [Verdict::Done, Verdict::Superseded]);
    assert_eq!(
        state(&fleet, "lab").recent[1].state,
        JobStateView::Finished {
            outcome: OutcomeView::Superseded { by: 2 }
        }
    );
}

/// how long the aggregator takes over views of a fleet with a long past; run
/// with `--release -- --ignored --nocapture` to read the numbers
#[test]
#[ignore = "prints how long things take"]
fn what_a_view_costs() {
    let names: Vec<String> = (0..7).map(|n| format!("machine-{n}")).collect();
    let names: Vec<&str> = names.iter().map(String::as_str).collect();
    let mut fleet = aggregator(&names);
    let jobs = |place: u64| -> Vec<JobSummary> {
        (1..=200)
            .rev()
            .map(|id| JobSummary {
                source: git(&rev(id), "main"),
                ..job(id, id, id as i64 * 90 * MINUTE + place as i64, succeeded())
            })
            .collect()
    };
    let step = |phase, done| {
        let state = JobState::Running { phase };
        let mut lab = machine(names[0], vec![deploy(201, 201, "main", state)]);
        lab.recent = jobs(0)[..8].to_vec();
        lab.running.as_mut().unwrap().progress.builds.done = done;
        following(lab, "deployed", &rev(200))
    };
    for (place, name) in names.iter().enumerate() {
        show(&mut fleet, 0, following(view(name), "deployed", &rev(200)));
        tell(&mut fleet, name, jobs(place as u64));
    }
    show(&mut fleet, 200 * 90 * MINUTE, step(Phase::Building, 0));
    println!("{} deployments streamed", streamed(&fleet).len());

    let mut time = |what: &str, inputs: Vec<MachineView>| {
        let count = inputs.len() as u32;
        // a published state is held by every stream, as it is while browsers watch
        let mut held = Vec::new();
        let mut taken = std::time::Duration::ZERO;
        for view in inputs {
            held.push(fleet.state().clone());
            let start = Instant::now();
            show(&mut fleet, 200 * 90 * MINUTE, view);
            taken += start.elapsed();
        }
        println!("{what}: {:?}", taken / count);
    };
    time(
        "numbers alone",
        (1..=200).map(|n| step(Phase::Building, n)).collect(),
    );
    let phases = [Phase::Evaluating, Phase::Building];
    time(
        "a phase",
        (0..200).map(|n| step(phases[n % 2], 0)).collect(),
    );
    let mut idle = step(Phase::Building, 0);
    idle.running = None;
    let ends = [idle, step(Phase::Building, 0)];
    time(
        "a job that comes or goes",
        (0..200).map(|n| ends[n % 2].clone()).collect(),
    );
}
