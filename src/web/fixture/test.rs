//! what the simulated fleet promises the tests and screens built on it

use std::collections::{BTreeMap, BTreeSet, HashSet};

use super::{
    START,
    build::Flaw,
    log::Log,
    past::{PAST, Ran},
    story::MACHINES,
    world::{STEP, World},
};
use crate::{
    common::model::{
        Action, AttachFrame, Failure, JobEvent, JobState, Order, OrderId, Origin, Outcome, Phase,
        Placement, Progress, Source,
    },
    nix::{ActivityId, Event, Level, Line, LogFold},
    web::{transcript::Transcript, view::LineKind},
};

/// every line nix and other programs wrote to `log`
fn written(log: &Log) -> Vec<String> {
    let lines = log.frames.iter().filter_map(|frame| match frame {
        AttachFrame::Nix(bytes) => Some(String::from_utf8(bytes.clone()).unwrap()),
        AttachFrame::Event(_) => None,
    });
    lines
        .flat_map(|chunk| chunk.lines().map(str::to_owned).collect::<Vec<_>>())
        .collect()
}

fn events(log: &Log) -> Vec<(i64, JobEvent)> {
    let events = log.frames.iter().filter_map(|frame| match frame {
        AttachFrame::Event(stamped) => Some((stamped.at.0, stamped.event.clone())),
        AttachFrame::Nix(_) => None,
    });
    events.collect()
}

fn past() -> impl Iterator<Item = (&'static str, &'static Ran)> {
    let machines = MACHINES.iter().zip(&PAST.machines);
    machines.flat_map(|(machine, shelf)| shelf.jobs.iter().map(|job| (machine.name, job)))
}

fn job(host: &str, id: u64) -> &'static Ran {
    let found = past().find(|(name, job)| *name == host && job.summary.id.0 == id);
    found.unwrap().1
}

fn failure(job: &Ran) -> &Failure {
    match &job.summary.state {
        JobState::Finished(outcome) => outcome.failure().expect("it failed"),
        _ => panic!("it ended"),
    }
}

/// when each machine starts a phase or finishes a job, in seconds
#[test]
fn the_timeline_is_the_one_seeks_are_written_for() {
    use Phase::*;
    let expected = [
        (0.0, "lab", 61, Some(Building)),
        (29.25, "lab", 61, Some(Activating)),
        (32.70, "lab", 61, Some(Verifying)),
        (35.55, "lab", 61, None),
        (37.15, "lab", 62, Some(Preparing)),
        (37.95, "lab", 62, Some(Fetching)),
        (38.00, "altar", 43, Some(Preparing)),
        (39.00, "altar", 43, Some(Fetching)),
        (40.80, "altar", 43, Some(Evaluating)),
        (41.20, "lab", 62, Some(Evaluating)),
        (46.75, "lab", 62, Some(Building)),
        (47.85, "altar", 43, Some(Building)),
        (50.10, "lab", 62, Some(Activating)),
        (52.75, "lab", 62, Some(Verifying)),
        (54.75, "lab", 62, None),
        (56.40, "altar", 43, Some(Activating)),
        (58.85, "altar", 43, Some(Verifying)),
        (60.65, "altar", 43, None),
        (68.05, "laptop-mac", 37, Some(Preparing)),
        (69.45, "laptop-mac", 37, Some(Fetching)),
        (72.10, "laptop-mac", 37, Some(Evaluating)),
        (80.15, "laptop-mac", 37, Some(Building)),
        (89.35, "laptop-mac", 37, Some(Activating)),
        (92.20, "laptop-mac", 37, Some(Verifying)),
        (94.20, "laptop-mac", 37, None),
    ];

    let mut world = World::seed(START);
    let mut running: BTreeMap<usize, (u64, Phase)> = BTreeMap::new();
    let mut seen = Vec::new();
    loop {
        let at = (world.now - START) as f64 / 1_000.0;
        for (host, machine) in MACHINES.iter().enumerate() {
            let now = world.view(host).running.map(|job| match job.summary.state {
                JobState::Running { phase } => (job.summary.id.0, phase),
                state => panic!("a job that runs is in a phase, not {state:?}"),
            });
            let before = running.get(&host).copied();
            if now == before {
                continue;
            }
            match (now, before) {
                (Some((id, phase)), _) => {
                    running.insert(host, (id, phase));
                    seen.push((at, machine.name, id, Some(phase)));
                }
                (None, Some((id, _))) => {
                    running.remove(&host);
                    seen.push((at, machine.name, id, None));
                }
                (None, None) => {}
            }
        }
        if world.ended.is_some() {
            assert_eq!(at, 108.2);
            break;
        }
        world.step();
    }
    assert_eq!(seen, expected);
}

#[test]
fn lab_starts_with_a_third_of_its_builds_done() {
    let world = World::seed(START);
    let progress = world.view(2).running.unwrap().progress;
    assert_eq!((progress.builds.done, progress.builds.expected), (112, 388));
    let downloads = progress.downloads;
    assert_eq!((downloads.done, downloads.expected), (640, 1530));
    assert_eq!(progress.expected_bytes, 627_048_448);
    assert_eq!(progress.active.len(), 4);
}

#[test]
fn a_machine_boots_a_generation_its_profile_was_at() {
    let booted = |host: usize| {
        let mut generations = PAST.machines[host].generations.iter();
        generations.find(|made| made.booted).map(|made| made.number)
    };
    // the generation gone back to, not the two made after it
    assert_eq!(booted(1), Some(1363));
    assert_eq!(booted(5), Some(797));
    // macOS does not keep the system it booted
    assert_eq!(booted(0), None);
    for (machine, shelf) in MACHINES.iter().zip(&PAST.machines) {
        assert_eq!(shelf.generations[0].number, machine.generation);
        let current = shelf.generations.iter().filter(|made| made.current);
        assert_eq!(current.count(), 1, "{}", machine.name);
    }
}

/// what the daemon would fold out of the lines nix wrote is what the job
/// reports
fn agrees(name: &str, log: &Log) {
    let mut fold = LogFold::new();
    for line in written(log) {
        if line.starts_with('@') {
            assert!(matches!(Line::parse(&line), Line::Nix(_)), "{name}: {line}");
        }
        fold.feed(&line);
    }
    let reported = events(log)
        .into_iter()
        .filter_map(|(_, event)| match event {
            JobEvent::Progress(progress) => Some(progress),
            _ => None,
        })
        .next_back();
    assert_eq!(*fold.progress(), reported.unwrap_or_default(), "{name}");
}

#[test]
fn the_progress_reported_is_what_nix_s_lines_add_up_to() {
    for host in ["altar", "desktop-nixos", "lab"] {
        let newest = past().filter(|(name, _)| *name == host).take(9);
        for (name, job) in newest {
            agrees(&format!("{name} {}", job.summary.id), job.log());
        }
    }

    let mut world = World::seed(START);
    while world.ended.is_none() {
        world.step();
    }
    for (host, id) in [(0, 43), (2, 61), (2, 62), (3, 37)] {
        let found = world.job(host, id).unwrap();
        agrees(&format!("{} #{id}", MACHINES[host].name), found.log);
        let progress = world.view(host).running;
        assert!(progress.is_none());
    }
}

#[test]
fn builders_print_side_by_side() {
    let world = World::seed(START);
    let lab = world.job(2, 61).unwrap();
    let lines = written(lab.log);
    let printed: Vec<ActivityId> = lines
        .iter()
        .filter_map(|line| match Line::parse(line) {
            Line::Nix(Event::Result(report)) => report.log_line().map(|_| report.id),
            _ => None,
        })
        .collect();
    let builders: HashSet<ActivityId> = printed.iter().copied().collect();
    let turns = printed.windows(2).filter(|pair| pair[0] != pair[1]).count();
    assert!(builders.len() >= 4, "{} builders printed", builders.len());
    assert!(
        turns > printed.len() / 4,
        "{turns} turns in {} lines",
        printed.len()
    );
}

#[test]
fn a_machine_runs_one_job_at_a_time_and_numbers_them_in_order() {
    for (machine, shelf) in MACHINES.iter().zip(&PAST.machines) {
        let ids: Vec<u64> = shelf.jobs.iter().map(|job| job.summary.id.0).collect();
        let newest = machine.job;
        let counted: Vec<u64> = (0..ids.len() as u64).map(|at| newest - at).collect();
        assert_eq!(ids, counted, "{}", machine.name);

        let mut free = i64::MIN;
        for job in shelf.jobs.iter().rev() {
            let summary = &job.summary;
            let named = format!("{} {}", machine.name, summary.id);
            let finished = summary.finished_at.expect("it ended").0;
            assert!(summary.ordered_at.0 <= finished && finished < 0, "{named}");
            let Some(started) = summary.started_at else {
                assert!(
                    matches!(
                        summary.state,
                        JobState::Finished(Outcome::Superseded { .. })
                    ),
                    "{named}"
                );
                continue;
            };
            assert!(summary.ordered_at.0 < started.0, "{named}");
            assert!(free < started.0, "{named} starts while another runs");
            assert!(started.0 < finished, "{named}");
            free = finished;
        }
    }
}

#[test]
fn a_log_is_stamped_from_its_job_s_start_to_its_end() {
    for (name, job) in past() {
        let named = format!("{name} {}", job.summary.id);
        let events = events(job.log());
        let finished = job.summary.finished_at.unwrap().0;
        let started = job.summary.started_at.map_or(finished, |at| at.0);
        assert_eq!(events[0].0, started, "{named}");
        assert_eq!(events.last().unwrap().0, finished, "{named}");
        assert!(
            events.windows(2).all(|pair| pair[0].0 <= pair[1].0),
            "{named}: {:?}",
            events
                .iter()
                .filter(|(_, event)| !matches!(event, JobEvent::Progress(_)))
                .collect::<Vec<_>>()
        );
    }
}

#[test]
fn the_kernel_module_that_fails_takes_four_derivations_with_it() {
    let job = job("desktop-nixos", 88);
    let failure = failure(job);
    assert_eq!(failure.phase, Phase::Building);
    assert_eq!(failure.message, "zfs-kernel-2.2.7-6.13 failed to build");
    assert_eq!(failure.tail.len(), Failure::TAIL);

    let lines = written(job.log());
    let errors: Vec<String> = lines
        .iter()
        .filter_map(|line| match Line::parse(line) {
            Line::Nix(Event::Msg(message)) if message.level == Level::Error => {
                Some(crate::nix::strip_ansi(&message.text).into_owned())
            }
            _ => None,
        })
        .collect();
    let failed: Vec<&String> = errors
        .iter()
        .filter(|error| error.starts_with("error: Cannot build"))
        .collect();
    assert_eq!(failed.len(), 5);
    assert!(failed[0].contains("-zfs-kernel-2.2.7-6.13.drv'."));
    assert!(failed[0].contains("Reason: builder failed with exit code 1."));
    assert!(failed[0].contains("Last 25 log lines:"));
    assert!(failed[0].contains("*** Unable to build an empty module."));
    for blocked in &failed[1..] {
        assert!(
            blocked.contains("Reason: 1 dependency failed."),
            "{blocked}"
        );
    }

    let printed = lines
        .iter()
        .position(|line| line.contains("checking whether modules can be built... no"));
    let named = lines.iter().position(|line| line.contains("Cannot build"));
    assert!(printed.unwrap() < named.unwrap());
}

/// `nix build --dry-run` lists what the build after it does, at the level of
/// errors
#[test]
fn an_evaluation_ends_with_the_plan_of_the_build() {
    let world = World::seed(START);
    let running = world.job(2, 61).unwrap();
    for log in [job("desktop-nixos", 88).log(), running.log] {
        let plan = |level| -> Vec<String> {
            written(log)
                .iter()
                .filter_map(|line| match Line::parse(line) {
                    Line::Nix(Event::Msg(msg)) if msg.level == level => Some(msg.text.into_owned()),
                    _ => None,
                })
                .filter(|text| text.starts_with("  /nix/store/") || text.ends_with(':'))
                .collect()
        };
        let dry = plan(Level::Error);
        assert!(dry[0].ends_with(" derivations will be built:"), "{dry:?}");
        assert_eq!(dry, plan(Level::Info));
    }
}

#[test]
fn a_switch_that_fails_goes_back_to_the_generation_before() {
    let greeter = job("desktop-nixos", 83);
    let failure = failure(greeter);
    assert_eq!(failure.phase, Phase::Activating);
    assert!(
        failure
            .message
            .ends_with("/bin/switch-to-configuration failed with exit status: 4")
    );
    let failed = "warning: the following units failed: greetd.service";
    assert!(failure.tail.iter().any(|line| line == failed));

    let notes: Vec<String> = events(greeter.log())
        .into_iter()
        .filter_map(|(_, event)| match event {
            JobEvent::Note(note) => Some(note),
            _ => None,
        })
        .collect();
    assert_eq!(notes.len(), 1);
    assert!(
        notes[0].contains(": going back to generation 1364 (nixos-system-desktop-nixos-"),
        "{notes:?}"
    );
}

#[test]
fn both_failed_previews_fail_on_the_same_package() {
    let failed: Vec<&Ran> = past()
        .map(|(_, job)| job)
        .filter(|job| {
            let origin = &job.summary.origin;
            matches!(origin, Origin::GitHub { workflow, .. } if workflow == "preview")
                && matches!(&job.summary.state, JobState::Finished(Outcome::Failed(_)))
        })
        .collect();
    let orders: BTreeSet<u64> = failed.iter().map(|job| job.summary.order.0).collect();
    assert_eq!((orders.len(), failed.len()), (2, 6));
    for job in failed {
        let lines = written(job.log());
        let first = lines.iter().find(|line| line.contains("Cannot build"));
        let first = first.expect("nix names what failed");
        assert!(first.contains("-python3.12-pgspecial-2.1.3.drv"), "{first}");
    }
}

#[test]
fn one_finished_log_is_twenty_thousand_lines_long() {
    let long = past().filter_map(|(name, job)| {
        let Source::Snapshot { label, .. } = &job.summary.source else {
            return None;
        };
        (label == "e7c41f0").then_some((name, job))
    });
    let (name, job) = long.last().expect("the tree with a kernel of its own");
    assert_eq!(name, "lab");
    let lines = Transcript::default().lines(&job.log().frames);
    assert!((19_000..22_000).contains(&lines.len()), "{}", lines.len());
}

#[test]
fn a_log_reads_as_a_runner_s_does() {
    let lines = Transcript::default().lines(&job("oracle-1", 24).log().frames);
    let phases: Vec<&str> = lines
        .iter()
        .filter(|line| line.kind == LineKind::Phase)
        .map(|line| line.text.as_str())
        .collect();
    assert_eq!(
        phases,
        [
            "fetching",
            "evaluating",
            "building",
            "activating",
            "verifying"
        ]
    );
    assert!(lines[0].text.starts_with("coeus 0.4.0 took the job"));
    assert_eq!(lines.last().unwrap().text, "succeeded");
}

#[test]
fn a_moment_reads_the_same_vitals_however_it_is_reached() {
    let mut world = World::seed(START);
    let first = world.vitals(1).clone();
    let mut moved = 0;
    let mut last = first.clone();
    while world.ended.is_none() {
        world.step();
        let vitals = world.vitals(1);
        if vitals.at != last.at {
            assert!((vitals.cpu - last.cpu).abs() < 0.05, "it drifts");
            assert!(vitals.disk_used.abs_diff(last.disk_used) < 100_000_000);
            moved += 1;
            last = vitals.clone();
        }
    }
    assert_eq!(moved, 21);

    let mut again = World::seed(START);
    assert_eq!(*again.vitals(1), first);
    while again.now < world.now {
        again.step();
    }
    assert_eq!(*again.vitals(1), last);
    let asleep = World::seed(START);
    assert_eq!(asleep.vitals(3).at, asleep.reachable(3).1);
    const { assert!(super::vitals::EVERY % STEP == 0) };
}

#[test]
fn progress_never_goes_back() {
    let mut world = World::seed(START);
    let mut last = Progress::default();
    while world.now < START + 29_000 {
        world.step();
        let progress = world.view(2).running.unwrap().progress;
        assert!(progress.builds.done >= last.builds.done);
        assert!(progress.downloaded_bytes >= last.downloaded_bytes);
        assert!(progress.downloaded_bytes <= progress.expected_bytes);
        last = progress;
    }
}

#[test]
fn a_commit_breaks_where_the_story_saw_it_break() {
    for (host, shelf) in PAST.machines.iter().enumerate() {
        for job in &shelf.jobs {
            let summary = &job.summary;
            let Source::Git { .. } = &summary.source else {
                continue;
            };
            let JobState::Finished(outcome) = &summary.state else {
                panic!("it ended");
            };
            let system = PAST
                .flake
                .system(host, &summary.source, summary.ordered_at.0);
            let flaw = PAST.flake.flaw(&summary.source, &system);
            let named = format!("{} {}: {outcome}", MACHINES[host].name, summary.id);
            match outcome {
                Outcome::Failed(failure) => {
                    assert_eq!(flaw.map(Flaw::shows_in), Some(failure.phase), "{named}");
                }
                Outcome::Superseded { .. } | Outcome::Interrupted | Outcome::RolledBack(_) => {}
                _ => assert_eq!(flaw, None, "{named}"),
            }
        }
    }
}

/// runs `host`'s job of `source` in a world of its own, and returns the world
/// and the seconds the job ran
fn ordered(host: usize, source: Source, action: Action) -> (World, f64) {
    let mut world = World::seed(START);
    let order = Order {
        id: OrderId(7),
        source,
        action,
        options: Default::default(),
        origin: super::past::origin("gustavo@altar"),
        now: false,
    };
    let admission = world.order(host, order).unwrap();
    assert_eq!(admission.placement, Placement::Started);
    loop {
        world.step();
        let job = world.job(host, admission.job.0).unwrap().summary;
        if let (Some(started), Some(finished)) = (job.started_at, job.finished_at) {
            return (world, (finished.0 - started.0) as f64 / 1_000.0);
        }
        assert!(world.now < START + 120_000, "{job:?}");
    }
}

#[test]
fn what_people_order_takes_long_enough_to_watch() {
    let commit = |short| super::past::source(&format!("main@{short}"));
    for (host, machine) in MACHINES.iter().enumerate() {
        // lab is busy, and the laptop asleep
        if ["lab", "laptop-mac"].contains(&machine.name) {
            continue;
        }
        let id = machine.job + 1;
        for (source, action, seconds) in [
            (commit("0c4e8f1"), Action::Switch, 20.0..60.0),
            (commit("0c4e8f1"), Action::Build, 11.0..20.0),
            (
                Source::Generation(machine.generation - 2),
                Action::Switch,
                5.0..10.0,
            ),
        ] {
            let named = format!("{action} of {source} on {}", machine.name);
            let (world, took) = ordered(host, source, action);
            assert!(seconds.contains(&took), "{named} took {took} s");
            let job = world.job(host, id).unwrap();
            assert_eq!(
                job.summary.state,
                JobState::Finished(Outcome::Succeeded),
                "{named}"
            );
            agrees(&named, job.log);
        }
    }
}
