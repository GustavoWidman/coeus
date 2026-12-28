//! what a person reads of a job, from logs as runners write them

use std::time::{Duration, Instant};

use super::{
    ORDERED, job,
    log::{Log, broken_build, cannot_build, drv, path},
    succeeded,
};
use crate::{
    common::model::{
        AttachFrame, ClosureDiff, Failure, JobEvent, JobId, JobState, JobView, Outcome,
        PackageChange, Phase, Stamped, Timestamp,
    },
    web::{
        transcript::Transcript,
        view::{
            BuildStateView, CauseView, JobReport, JobStateView, LineKind, LogLine, OutcomeView,
            PhaseView,
        },
    },
};

const BUILD: &str = include_str!("../../nix/fixtures/build.jsonl");
const DOWNLOAD: &str = include_str!("../../nix/fixtures/download.jsonl");
const FAILING: &str = include_str!("../../nix/fixtures/failing.jsonl");

fn nix(log: &str) -> AttachFrame {
    AttachFrame::Nix(log.as_bytes().to_vec())
}

fn read(frames: &[AttachFrame]) -> (Vec<LogLine>, JobReport) {
    let mut transcript = Transcript::default();
    let lines = transcript.lines(frames);
    let mut view = JobView::queued(job(7, 1, 0, JobState::Queued));
    for frame in frames {
        if let AttachFrame::Event(stamped) = frame {
            view.apply(stamped);
        }
    }
    let report = transcript.report().view(&view, lines.len() as u64);
    (lines, report)
}

/// a line as `kind from> text`, `-` before one that is detail
fn drawn(line: &LogLine) -> String {
    let kind = serde_json::to_value(line.kind).unwrap();
    let detail = if line.detail { "-" } else { "" };
    let from = line
        .from
        .as_ref()
        .map_or_else(String::new, |from| format!(" {from}>"));
    format!("{detail}{}{from} {}", kind.as_str().unwrap(), line.text)
}

/// the lines shown without asking for detail
fn shown(lines: &[LogLine]) -> Vec<String> {
    lines
        .iter()
        .filter(|line| !line.detail)
        .map(drawn)
        .collect()
}

fn cause(report: &JobReport) -> &CauseView {
    report.cause.as_ref().expect("a cause")
}

fn builds(report: &JobReport) -> Vec<(&str, BuildStateView, i64, Option<i64>)> {
    let seconds = |at: Timestamp| (at.0 - ORDERED.0) / 1_000;
    report
        .builds
        .iter()
        .map(|build| {
            (
                build.name.as_str(),
                build.state,
                seconds(build.started_at),
                build.ended_at.map(seconds),
            )
        })
        .collect()
}

#[test]
fn a_failed_build_reads_as_what_failed_and_why() {
    for newer in [true, false] {
        let (lines, report) = read(&broken_build(newer).frames);

        assert_eq!(
            shown(&lines),
            [
                "note coeus 0.23.0 took the job",
                "phase fetching",
                "phase evaluating",
                "note 4 to build, 2 to download (402.5 MiB)",
                "note evaluated nixos-system-harbor-27.05",
                "phase building",
                "build sprocket-1.2> started",
                "build wrench-3.0> started",
                "output sprocket-1.2> Running phase: buildPhase",
                "output wrench-3.0> forging",
                "output sprocket-1.2> cc -c main.c",
                "error sprocket-1.2> src/main.c:3:1: error: expected ';' before 'return'",
                "output wrench-3.0> polishing",
                "output sprocket-1.2> make: *** [Makefile:12: main.o] Error 1",
                "build sprocket-1.2> failed after 38s, exit code 2",
                "note downloaded 2 paths, 402 MiB",
                "error 2 builds needed sprocket-1.2 and were stopped",
                "failed failed while building: sprocket-1.2 failed to build",
            ],
            "newer: {newer}"
        );

        let cause = cause(&report);
        let why_at = lines
            .iter()
            .position(|line| line.text.contains("expected ';'"))
            .unwrap();
        assert_eq!(cause.phase, PhaseView::Building);
        assert_eq!(cause.title, "sprocket-1.2 failed to build");
        assert_eq!(
            cause.why.as_deref(),
            Some("error: expected ';' before 'return'")
        );
        assert_eq!(cause.package.as_deref(), Some("sprocket-1.2"));
        assert_eq!(cause.exit_code, Some(2));
        assert_eq!(cause.line, Some(why_at as u64));
        assert_eq!(
            cause.blocked,
            ["gearbox-0.4", "nixos-system-harbor-27.05"],
            "nearest first"
        );
        assert_eq!(
            cause.excerpt,
            [
                "Running phase: buildPhase",
                "cc -c main.c",
                "src/main.c:3:1: error: expected ';' before 'return'",
                "make: *** [Makefile:12: main.o] Error 1",
            ]
        );
        let JobStateView::Finished {
            outcome: OutcomeView::Failed { message, .. },
        } = &report.job.state
        else {
            panic!("{:?}", report.job.state);
        };
        assert_eq!(message, "sprocket-1.2 failed to build");
    }
}

#[test]
fn a_failed_build_keeps_what_nix_repeats_as_detail() {
    let (lines, _) = read(&broken_build(true).frames);
    let detail: Vec<String> = lines.iter().filter(|line| line.detail).map(drawn).collect();

    for expected in [
        "-fetch remote: Counting objects: 100% (2/2), done.".to_owned(),
        "-note these 4 derivations will be built:".to_owned(),
        format!("-note   {}", drv("sprocket-1.2")),
        "-note 4 to build, 2 to download (402.5 MiB)".to_owned(),
        format!(
            "-fetch copying path '{}' from 'https://cache.example.org'",
            path("washer-1.0")
        ),
        "-output sprocket-1.2> cc -c main.c".to_owned(),
        format!("-error error: Cannot build '{}'.", drv("sprocket-1.2")),
        "-error Reason: 1 dependency failed.".to_owned(),
        "-warning warning: killing stray builder process 991 (bash -e builder.sh)...".to_owned(),
        "-build wrench-3.0> stopped after 38s".to_owned(),
        "-note ❌".to_owned(),
    ] {
        assert!(detail.contains(&expected), "{expected} not in {detail:#?}");
    }
}

#[test]
fn a_report_tells_builds_phases_and_downloads_by_the_time_they_took() {
    let (lines, report) = read(&broken_build(true).frames);

    assert_eq!(
        builds(&report),
        [
            ("sprocket-1.2", BuildStateView::Failed, 40, Some(78)),
            ("wrench-3.0", BuildStateView::Stopped, 40, Some(78)),
        ]
    );
    for build in &report.builds {
        let first = &lines[build.line as usize];
        assert_eq!(first.from.as_ref(), Some(&build.name));
        assert_eq!(first.text, "started");
    }
    assert_eq!(
        (report.downloads.paths, report.downloads.bytes),
        (2, 402 << 20)
    );
    let phases: Vec<(PhaseView, i64)> = report
        .job
        .phases
        .iter()
        .map(|span| {
            let took = span.ended_at.unwrap().0 - span.started_at.0;
            (span.phase, took / 1_000)
        })
        .collect();
    assert_eq!(
        phases,
        [
            (PhaseView::Fetching, 2),
            (PhaseView::Evaluating, 38),
            (PhaseView::Building, 39),
        ]
    );
    for (span, line) in report.job.phases.iter().zip(&report.phase_lines) {
        let line = &lines[*line as usize];
        assert_eq!(line.kind, LineKind::Phase);
        assert_eq!(line.at, span.started_at);
    }
    assert_eq!(report.lines, lines.len() as u64);
}

#[test]
fn a_failure_is_known_before_the_job_ends() {
    let mut log = broken_build(true);
    let finished = log.frames.pop();
    assert!(matches!(finished, Some(AttachFrame::Event(_))));

    let (_, report) = read(&log.frames);
    assert_eq!(cause(&report).title, "sprocket-1.2 failed to build");
    assert_eq!(cause(&report).blocked.len(), 2);
    assert_eq!(report.builds[0].state, BuildStateView::Failed);
}

/// each way a derivation fails without its builder saying why
#[test]
fn a_build_stopped_from_outside_says_what_stopped_it() {
    let sprocket = drv("sprocket-1.2");
    let cases = [
        (
            format!(
                "error: builder for '{sprocket}' failed due to signal 9 (Killed);\n       last 1 log lines:\n       > linking"
            ),
            "build sprocket-1.2> failed after 5s, signal 9 (Killed)",
            "builder failed due to signal 9 (Killed)",
        ),
        (
            format!(
                "error: Cannot build '{sprocket}'.\n       Reason: timed out after 3600 seconds."
            ),
            "build sprocket-1.2> failed after 5s, timed out after 3600 seconds",
            "timed out after 3600 seconds",
        ),
        (
            format!(
                "error: hash mismatch in fixed-output derivation '{sprocket}':\n         specified: sha256-AAAA\n            got:    sha256-BBBB"
            ),
            "build sprocket-1.2> failed after 5s, its hash is not the one specified",
            "its hash is not the one specified",
        ),
    ];

    for (message, line, why) in cases {
        let mut log = Log::started();
        log.phase(Phase::Building);
        let id = log.builds("sprocket-1.2");
        log.output(id, "linking");
        log.wait(5);
        log.broke(id);
        log.message(0, &message);
        log.fail(Phase::Building, &cannot_build("sprocket-1.2"));
        let (lines, report) = read(&log.frames);

        assert!(
            shown(&lines).contains(&line.to_owned()),
            "{:#?}",
            shown(&lines)
        );
        assert_eq!(cause(&report).why.as_deref(), Some(why));
        assert_eq!(cause(&report).exit_code, None);
    }
}

#[test]
fn a_hash_mismatch_shows_both_hashes() {
    let mut log = Log::started();
    log.phase(Phase::Building);
    log.message(
        0,
        &format!(
            "error: hash mismatch in fixed-output derivation '{}':\n         specified: sha256-AAAA\n            got:    sha256-BBBB",
            drv("source")
        ),
    );
    log.fail(Phase::Building, &cannot_build("source"));
    let (lines, report) = read(&log.frames);

    assert_eq!(
        shown(&lines)[2..],
        [
            "error source failed to build, its hash is not the one specified",
            "error source>   specified: sha256-AAAA",
            "error source>      got:    sha256-BBBB",
            "failed failed while building: source failed to build",
        ]
    );
    assert_eq!(
        cause(&report).excerpt,
        ["specified: sha256-AAAA", "got:    sha256-BBBB"]
    );
}

#[test]
fn a_builder_nobody_followed_is_read_from_what_nix_repeats() {
    let mut log = Log::started();
    log.phase(Phase::Building);
    let id = log.builds("sprocket-1.2");
    log.wait(3);
    log.broke(id);
    log.tells(
        true,
        "sprocket-1.2",
        1,
        &["No configuration was found", "see the manual"],
    );
    log.fail(Phase::Building, &cannot_build("sprocket-1.2"));
    let (lines, report) = read(&log.frames);

    assert_eq!(
        shown(&lines)[2..],
        [
            "build sprocket-1.2> started",
            "output sprocket-1.2> No configuration was found",
            "output sprocket-1.2> see the manual",
            "build sprocket-1.2> failed after 3s, exit code 1",
            "failed failed while building: sprocket-1.2 failed to build",
        ]
    );
    let cause = cause(&report);
    assert_eq!(cause.why.as_deref(), Some("No configuration was found"));
    assert_eq!(
        lines[cause.line.unwrap() as usize].text,
        "No configuration was found"
    );
}

#[test]
fn two_broken_builds_name_the_first_as_the_cause() {
    let mut log = Log::started();
    log.phase(Phase::Building);
    let first = log.builds("sprocket-1.2");
    let second = log.builds("wrench-3.0");
    log.wait(2);
    // the second is still followed when nix tells the first
    log.broke(first);
    log.tells(true, "sprocket-1.2", 1, &[]);
    log.wait(2);
    log.broke(second);
    log.tells(true, "wrench-3.0", 4, &[]);
    log.tells_blocked(true, "gearbox-0.4");
    log.fail(Phase::Building, &cannot_build("gearbox-0.4"));
    let (lines, report) = read(&log.frames);

    assert_eq!(cause(&report).title, "sprocket-1.2 failed to build");
    let shown = shown(&lines);
    assert!(shown.contains(&"build wrench-3.0> failed after 4s, exit code 4".to_owned()));
    assert!(
        shown.contains(
            &"error 1 build needed sprocket-1.2 or wrench-3.0 and was stopped".to_owned()
        )
    );
}

#[test]
fn an_error_told_before_its_build_stops_ends_it_once() {
    let mut log = Log::started();
    log.phase(Phase::Building);
    let id = log.builds("sprocket-1.2");
    log.output(id, "fatal: no steel");
    log.wait(9);
    log.tells(true, "sprocket-1.2", 1, &["fatal: no steel"]);
    log.broke(id);
    log.fail(Phase::Building, &cannot_build("sprocket-1.2"));
    let (lines, report) = read(&log.frames);

    let ends = lines
        .iter()
        .filter(|line| line.kind == LineKind::Build && line.text != "started")
        .count();
    assert_eq!(ends, 1);
    assert_eq!(cause(&report).why.as_deref(), Some("fatal: no steel"));
}

#[test]
fn a_complaint_that_ends_in_a_colon_goes_on_in_the_next_line() {
    let mut log = Log::started();
    log.phase(Phase::Building);
    let id = log.builds("sprocket-1.2");
    log.output(id, "checking whether modules can be built... no");
    log.output(id, "configure: error: ");
    log.output(id, "\t*** Unable to build an empty module.");
    log.output(id, "\t");
    log.tells(true, "sprocket-1.2", 1, &[]);
    log.broke(id);
    log.fail(Phase::Building, &cannot_build("sprocket-1.2"));
    let (_, report) = read(&log.frames);

    assert_eq!(
        cause(&report).why.as_deref(),
        Some("configure: error: Unable to build an empty module.")
    );
}

const MISSING: &str = "error:\n       … while calling the 'head' builtin\n         at /nix/store/00000000000000000000000000000004-source/lib/attrsets.nix:1696:13:\n         1695|           if pred here values then\n         1696|             head values\n             |             ^\n\n       (stack trace truncated; use '--show-trace' to show the full, detailed trace)\n\n       error: attribute 'sproket' missing\n       at /nix/store/00000000000000000000000000000005-source/hosts/harbor.nix:12:5:\n           11|   environment.systemPackages = [\n           12|     pkgs.sproket\n             |     ^\n       Did you mean sprocket?";

#[test]
fn an_evaluation_error_shows_its_message_and_place_and_hides_its_trace() {
    let mut log = Log::started();
    log.phase(Phase::Evaluating);
    log.message(0, MISSING);
    log.clock = 6;
    log.fail(Phase::Evaluating, "attribute 'sproket' missing");
    let (lines, report) = read(&log.frames);

    let place = "/nix/store/00000000000000000000000000000005-source/hosts/harbor.nix:12:5";
    assert_eq!(
        shown(&lines),
        [
            "note coeus 0.23.0 took the job",
            "phase evaluating",
            "error error: attribute 'sproket' missing",
            &format!("error at {place}:"),
            "error     11|   environment.systemPackages = [",
            "error     12|     pkgs.sproket",
            "error       |     ^",
            "error Did you mean sprocket?",
            "failed failed while evaluating: attribute 'sproket' missing",
        ]
    );
    assert!(
        lines
            .iter()
            .any(|line| line.detail && line.text.contains("while calling the 'head' builtin"))
    );
    let cause = cause(&report);
    assert_eq!(cause.phase, PhaseView::Evaluating);
    assert_eq!(cause.title, "attribute 'sproket' missing");
    assert_eq!(cause.why.as_deref(), Some(format!("at {place}").as_str()));
    assert_eq!(cause.package, None);
    assert_eq!(cause.excerpt.last().unwrap(), "Did you mean sprocket?");
}

#[test]
fn an_error_told_in_nix_s_own_words_opens_at_its_line() {
    for message in [
        "error: undefined variable 'sprocket'",
        "undefined variable 'sprocket'",
    ] {
        let mut log = Log::started();
        log.phase(Phase::Evaluating);
        log.message(0, "error: undefined variable 'sprocket'");
        log.fail(Phase::Evaluating, message);
        let (lines, report) = read(&log.frames);
        assert_eq!(cause(&report).title, "undefined variable 'sprocket'");
        assert_eq!(cause(&report).line, Some(2));
        assert_eq!(
            lines.last().unwrap().text,
            "failed while evaluating: undefined variable 'sprocket'"
        );
    }

    // nothing of it was logged
    let mut log = Log::started();
    log.phase(Phase::Evaluating);
    log.fail(Phase::Evaluating, "error: undefined variable 'sprocket'");
    let (_, report) = read(&log.frames);
    assert_eq!(cause(&report).title, "undefined variable 'sprocket'");
    assert_eq!(cause(&report).line, None);
}

#[test]
fn an_error_the_job_got_past_is_not_its_cause() {
    let mut log = Log::started();
    log.phase(Phase::Fetching);
    log.message(0, "error: attribute 'nixConfig' missing");
    log.phase(Phase::Evaluating);
    log.message(0, "error: undefined variable 'sprocket'");
    log.fail(Phase::Evaluating, "undefined variable 'sprocket'");
    let (_, report) = read(&log.frames);
    assert_eq!(cause(&report).title, "undefined variable 'sprocket'");

    let mut log = Log::started();
    log.phase(Phase::Building);
    log.message(
        0,
        "cannot build on 'ssh-ng://build@harbor': error: failed to start SSH master connection",
    );
    log.finish(Outcome::Succeeded);
    let (lines, report) = read(&log.frames);
    assert_eq!(report.cause, None);
    assert_eq!(lines[2].kind, LineKind::Warning);
}

/// nix prints more than errors at the level of errors
#[test]
fn a_job_that_went_well_shows_no_errors() {
    let collected = [
        format!("deleting '{}'", path("sprocket-1.1")),
        "removing stale link from \"/nix/var/nix/gcroots/auto/1\" to \"/tmp/result\"".to_owned(),
        "note: hard linking is currently saving 66.4 MiB".to_owned(),
    ];
    let stray = "warning: killing stray builder process 991 (bash -e builder.sh)...";
    let busy = "\u{1b}[35;1mwarning:\u{1b}[0m SQLite database '/nix/var/nix/db/db.sqlite' is busy";

    let mut log = Log::started();
    log.phase(Phase::Evaluating);
    log.message(0, "trace: sprocket is deprecated");
    log.message(0, busy);
    log.plans(0, &["sprocket-1.2"], &["washer-1.0", "bolt-2.1"], "3.5 KiB");
    log.phase(Phase::Building);
    log.plans(3, &["sprocket-1.2"], &["washer-1.0", "bolt-2.1"], "3.5 KiB");
    for line in &collected {
        log.message(0, line);
    }
    let sprocket = log.builds("sprocket-1.2");
    log.wait(2);
    log.message(0, stray);
    log.built(sprocket);
    log.finish(Outcome::Succeeded);
    let (lines, report) = read(&log.frames);

    assert_eq!(report.cause, None);
    assert_eq!(
        shown(&lines),
        [
            "note coeus 0.23.0 took the job",
            "phase evaluating",
            "note trace: sprocket is deprecated",
            "warning warning: SQLite database '/nix/var/nix/db/db.sqlite' is busy",
            "note 1 to build, 2 to download (3.5 KiB)",
            "phase building",
            "build sprocket-1.2> started",
            "build sprocket-1.2> built in 2s",
            "done succeeded",
        ]
    );
    let detail: Vec<String> = lines.iter().filter(|line| line.detail).map(drawn).collect();
    for line in &collected {
        assert!(detail.contains(&format!("-note {line}")), "{detail:#?}");
    }
    assert!(detail.contains(&format!("-warning {stray}")), "{detail:#?}");
}

/// what is deleted while a build runs is not what broke it
#[test]
fn a_garbage_collection_does_not_explain_a_failure() {
    let mut log = Log::started();
    log.phase(Phase::Building);
    log.prints("sprocket: no steel left");
    for name in ["washer-0.9", "bolt-2.0"] {
        log.message(0, &format!("deleting '{}'", path(name)));
    }
    log.fail(Phase::Building, "nix failed");
    let (_, report) = read(&log.frames);
    assert_eq!(cause(&report).title, "nix failed");
    assert_eq!(cause(&report).excerpt, ["sprocket: no steel left"]);
}

#[test]
fn a_flake_that_cannot_be_fetched_says_what_git_said() {
    let mut log = Log::started();
    log.phase(Phase::Fetching);
    log.prints("ERROR: Repository not found.");
    log.prints("fatal: Could not read from remote repository.");
    log.message(
        0,
        "error:\n       … while fetching the input 'git+ssh://git@forge.example.org/harbor'\n\n       error: Failed to fetch git repository 'ssh://git@forge.example.org/harbor'",
    );
    let message = "Failed to fetch git repository 'ssh://git@forge.example.org/harbor'";
    log.fail(Phase::Fetching, message);
    let (_, report) = read(&log.frames);

    assert_eq!(cause(&report).title, message);
    assert_eq!(
        cause(&report).why.as_deref(),
        Some("fatal: Could not read from remote repository.")
    );
}

/// a switch that fails and is undone, and one with nothing to go back to
#[test]
fn a_failed_activation_says_what_the_program_said() {
    let message = "switch-to-configuration failed with exit status: 4";
    for undone in [true, false] {
        let mut log = Log::started();
        log.phase(Phase::Activating);
        log.prints("activating the configuration...");
        log.prints("decrypting '/nix/store/00000000000000000000000000000006-a.age' to '/run/a'...");
        log.prints("warning: the following units failed: harbor.service");
        log.prints("harbor[12]: error: port 80 is taken");
        log.clock = 12;
        let failure = Failure::new(Phase::Activating, message);
        if undone {
            log.event(JobEvent::Note(format!(
                "{message}: going back to generation 41"
            )));
            log.prints("activating the configuration...");
            log.prints("error: harbor.service was already failed");
            log.finish(Outcome::RolledBack(failure));
        } else {
            log.finish(Outcome::Failed(failure));
        }
        let (lines, report) = read(&log.frames);

        let cause = cause(&report);
        assert_eq!(cause.phase, PhaseView::Activating);
        assert_eq!(cause.title, message);
        assert_eq!(
            cause.why.as_deref(),
            Some("harbor[12]: error: port 80 is taken")
        );
        assert_eq!(
            lines[cause.line.unwrap() as usize].text,
            *cause.why.as_ref().unwrap()
        );
        assert_eq!(cause.excerpt.len(), 4);
        assert_eq!(
            shown(&lines)[..5],
            [
                "note coeus 0.23.0 took the job",
                "phase activating",
                "output activating the configuration...",
                "warning warning: the following units failed: harbor.service",
                "error harbor[12]: error: port 80 is taken",
            ]
        );
        let verb = if undone {
            "rolled back after"
        } else {
            "failed while"
        };
        assert_eq!(
            shown(&lines).last().unwrap(),
            &format!("failed {verb} activating: {message}")
        );
    }
}

#[test]
fn a_failure_the_log_does_not_explain_keeps_the_daemon_s_words() {
    let cases = [
        (
            Phase::Verifying,
            "sshd.service did not come back",
            "sshd.service did not come back",
        ),
        (
            Phase::Building,
            "nix printed nothing for 2h00m",
            "nix printed nothing for 2h00m",
        ),
        (
            Phase::Building,
            &cannot_build("nixos-system-harbor-27.05"),
            "nixos-system-harbor-27.05 failed to build",
        ),
    ];
    for (phase, message, title) in cases {
        let mut log = Log::started();
        log.phase(phase);
        log.fail(phase, message);
        let (_, report) = read(&log.frames);
        assert_eq!(cause(&report).title, title);
        assert_eq!(cause(&report).why, None);
        assert_eq!(cause(&report).line, None);
    }
}

#[test]
fn builders_that_print_at_once_keep_their_own_lines_and_times() {
    let mut log = Log::started();
    log.phase(Phase::Building);
    let ids: Vec<u64> = ["a-1", "b-2", "c-3"].map(|name| log.builds(name)).into();
    for round in 0..3 {
        for (at, id) in ids.iter().enumerate() {
            log.output(*id, &format!("{at} says {round}"));
        }
        log.wait(1);
    }
    log.built(ids[1]);
    log.wait(61);
    log.built(ids[0]);
    log.output(ids[2], "2 is last");
    log.wait(3600);
    log.built(ids[2]);
    log.finish(Outcome::Succeeded);
    let (lines, report) = read(&log.frames);

    for line in lines.iter().filter(|line| line.kind == LineKind::Output) {
        let builder = ["a-1", "b-2", "c-3"][line.text[..1].parse::<usize>().unwrap()];
        assert_eq!(line.from.as_deref(), Some(builder));
    }
    let ends: Vec<String> = shown(&lines)
        .into_iter()
        .filter(|line| line.contains("built in"))
        .collect();
    assert_eq!(
        ends,
        [
            "build b-2> built in 3s",
            "build a-1> built in 1m 4s",
            "build c-3> built in 1h 1m",
        ]
    );
    assert_eq!(
        builds(&report),
        [
            ("a-1", BuildStateView::Built, 0, Some(64)),
            ("b-2", BuildStateView::Built, 0, Some(3)),
            ("c-3", BuildStateView::Built, 0, Some(3664)),
        ]
    );
}

/// a runner that dies mid-build leaves its builds open; the next one starts
/// over in the same log
#[test]
fn a_resumed_job_ends_what_the_first_attempt_left_open() {
    let mut log = Log::started();
    log.phase(Phase::Building);
    let id = log.builds("sprocket-1.2");
    log.output(id, "error: half way there");
    log.downloads(30, 5, 5 << 20);
    log.clock = 300;
    log.attempt(2);
    log.phase(Phase::Building);
    let id = log.builds("sprocket-1.2");
    log.downloads(10, 3, 3 << 20);
    log.built(id);
    log.finish(Outcome::Succeeded);
    let (lines, report) = read(&log.frames);

    assert_eq!(
        shown(&lines),
        [
            "note coeus 0.23.0 took the job",
            "phase building",
            "build sprocket-1.2> started",
            "error sprocket-1.2> error: half way there",
            "note downloaded 5 paths, 5 MiB",
            "note coeus 0.23.0 took the job, attempt 2",
            "phase building",
            "build sprocket-1.2> started",
            "build sprocket-1.2> built in 10s",
            "note downloaded 3 paths, 3 MiB",
            "done succeeded",
        ]
    );
    assert_eq!(
        builds(&report),
        [
            ("sprocket-1.2", BuildStateView::Stopped, 0, Some(30)),
            ("sprocket-1.2", BuildStateView::Built, 300, Some(310)),
        ]
    );
    assert_eq!(report.downloads.paths, 8);
    assert_eq!(report.cause, None);
    let ended = report.job.phases[0].ended_at.unwrap();
    assert_eq!(ended.0 - ORDERED.0, 30_000, "when it was last heard");
    assert_eq!(report.job.attempt, 2);
}

/// a job stopped mid-build, by a person or by a newer order
#[test]
fn a_job_stopped_mid_build_stops_its_builds() {
    let endings = [
        (Outcome::Cancelled, "failed cancelled"),
        (Outcome::Interrupted, "failed interrupted"),
        (
            Outcome::Superseded { by: JobId(9) },
            "done superseded by #9",
        ),
    ];
    for (outcome, last) in endings {
        let mut log = Log::started();
        log.phase(Phase::Building);
        log.builds("sprocket-1.2");
        log.wait(4);
        log.finish(outcome);
        let (lines, report) = read(&log.frames);

        assert_eq!(report.builds[0].state, BuildStateView::Stopped);
        assert_eq!(report.cause, None);
        assert_eq!(shown(&lines).last().unwrap(), last);
    }
}

#[test]
fn a_running_build_is_still_open() {
    let mut log = Log::started();
    log.phase(Phase::Building);
    let id = log.builds("sprocket-1.2");
    log.wait(4);
    log.output(id, "cc");
    let (_, report) = read(&log.frames);
    assert_eq!(
        builds(&report),
        [("sprocket-1.2", BuildStateView::Running, 0, None)]
    );
    assert_eq!(report.job.phases[0].ended_at, None);
}

#[test]
fn lines_are_numbered_alike_however_the_log_arrives() {
    for log in [broken_build(true), broken_build(false)] {
        let whole = Transcript::default().lines(&log.frames);
        for size in [1, 2, 7] {
            let mut transcript = Transcript::default();
            let batched: Vec<LogLine> = log
                .frames
                .chunks(size)
                .flat_map(|batch| transcript.lines(batch))
                .collect();
            assert_eq!(batched, whole, "in batches of {size}");
        }
    }
}

#[test]
fn nix_s_own_logs_read_without_its_noise() {
    let (lines, _) = read(&[nix(DOWNLOAD)]);
    assert_eq!(shown(&lines), ["note 2 to download (1.3 MiB)"]);
    assert_eq!(lines.len(), 6);

    let (lines, report) = read(&[nix(BUILD)]);
    assert_eq!(
        shown(&lines),
        [
            "note 1 to build",
            "note ssh: connect to host builder port 22: Operation timed out",
            "note SSH master stdout first line:",
            "warning cannot build on 'ssh-ng://build@builder': error: failed to start SSH master connection to 'builder'",
            "build coeus-fixture-1794443502> started",
            "output coeus-fixture-1794443502> step 1",
            "output coeus-fixture-1794443502> step 2",
            "output coeus-fixture-1794443502> step 3",
            "build coeus-fixture-1794443502> built in under a second",
        ]
    );
    assert_eq!(report.builds[0].state, BuildStateView::Built);

    let (lines, report) = read(&[nix(FAILING)]);
    let states: Vec<BuildStateView> = report.builds.iter().map(|build| build.state).collect();
    assert_eq!(
        states,
        [
            BuildStateView::Built,
            BuildStateView::Built,
            BuildStateView::Failed
        ]
    );
    assert_eq!(
        cause(&report).why.as_deref(),
        Some("fatal: something went wrong")
    );
    assert_eq!(
        shown(&lines).last().unwrap(),
        "build coeus-broken-1794500001> failed after under a second, exit code 1"
    );
    for line in &lines {
        assert!(!line.text.contains('\u{1b}'), "{line:?}");
        assert!(!line.text.contains("@nix"), "{line:?}");
    }
}

#[test]
fn a_builder_s_line_is_an_error_only_when_it_says_so() {
    let cases = [
        ("error: no steel", LineKind::Error),
        ("main.c:1:2: error: expected ';'", LineKind::Error),
        ("error[E0432]: unresolved import", LineKind::Error),
        ("fatal: not a repository", LineKind::Error),
        ("test forge ... FAILED", LineKind::Error),
        ("warning: unused variable", LineKind::Warning),
        ("lib.rs: Warning: deprecated", LineKind::Warning),
        ("CFLAGS: -Werror: on", LineKind::Output),
        ("compiling error.c", LineKind::Output),
        ("no errors: good", LineKind::Output),
        ("nonfatal: skipped", LineKind::Output),
    ];
    for (text, kind) in cases {
        let mut log = Log::started();
        log.phase(Phase::Building);
        let id = log.builds("sprocket-1.2");
        log.output(id, text);
        let (lines, _) = read(&log.frames);
        assert_eq!(lines.last().unwrap().kind, kind, "{text}");
    }
}

#[test]
fn a_line_redrawn_in_place_reads_as_it_was_left() {
    let cases = [
        ("10%\r50%\r100%", Some("100%")),
        ("10%\r100%\r", Some("100%")),
        ("\u{1b}[1mdone\u{1b}[0m  ", Some("done")),
        ("  indented", Some("  indented")),
        (" \u{1b}[0m \r ", None),
    ];
    for (text, reads) in cases {
        let mut log = Log::started();
        log.phase(Phase::Activating);
        log.prints(text);
        let (lines, _) = read(&log.frames);
        assert_eq!(
            lines.get(2).map(|line| line.text.as_str()),
            reads,
            "{text:?}"
        );
    }
}

#[test]
fn coeus_events_read_as_its_own_lines() {
    let diff = ClosureDiff {
        changes: vec![PackageChange {
            name: "sprocket".into(),
            before: vec![],
            after: vec!["1.2".into()],
            size_delta: 0,
        }],
    };
    let cases = [
        (
            JobEvent::Started {
                attempt: 2,
                pid: 4242,
                version: "0.23.0".into(),
            },
            Some("note coeus 0.23.0 took the job, attempt 2"),
        ),
        (JobEvent::Phase(Phase::Evaluating), Some("phase evaluating")),
        (JobEvent::Progress(Default::default()), None),
        (
            JobEvent::Diff(ClosureDiff::default()),
            Some("note no package changes"),
        ),
        (JobEvent::Diff(diff), Some("note 1 added · 0 B")),
        (
            JobEvent::Note("the machine already runs this system".into()),
            Some("note the machine already runs this system"),
        ),
        (
            JobEvent::Finished(Outcome::Succeeded),
            Some("done succeeded"),
        ),
        (
            JobEvent::Finished(Outcome::UpToDate),
            Some("done up to date"),
        ),
    ];

    for (event, expected) in cases {
        let frame = AttachFrame::Event(Stamped {
            at: ORDERED,
            event: event.clone(),
        });
        let lines = Transcript::default().lines(&[frame]);
        assert_eq!(
            shown(&lines).first().map(String::as_str),
            expected,
            "{event:?}"
        );
        assert!(lines.iter().all(|line| line.at == ORDERED));
    }
}

/// a kernel's worth of output: read in well under the time it takes to send,
/// in memory near its size
#[test]
fn a_log_of_50_000_lines_is_read_quickly_and_kept_small() {
    const LINES: usize = 50_000;
    let mut log = Log::started();
    log.phase(Phase::Building);
    let ids: Vec<u64> = (0..16)
        .map(|at| log.builds(&format!("module-{at}")))
        .collect();
    let mut text = 0;
    for at in 0..LINES {
        let line = format!("  CC [M]  drivers/net/ethernet/sprocket/sprocket_{at}.o");
        text += line.len();
        log.output(ids[at % ids.len()], &line);
        if at % 500 == 0 {
            log.wait(1);
        }
    }
    for id in &ids[1..] {
        log.built(*id);
    }
    log.output(ids[0], "ld: error: undefined symbol: sprocket_probe");
    log.broke(ids[0]);
    log.tells(
        true,
        "module-0",
        2,
        &["ld: error: undefined symbol: sprocket_probe"],
    );
    log.fail(Phase::Building, &cannot_build("module-0"));

    let before = Instant::now();
    let mut transcript = Transcript::default();
    let mut lines = Vec::new();
    for batch in log.frames.chunks(100) {
        lines.extend(transcript.lines(batch));
    }
    let took = before.elapsed();

    assert!(lines.len() > LINES);
    assert_eq!(
        transcript.report().cause().unwrap().title,
        "module-0 failed to build"
    );
    // an unoptimized build, on a machine that does other things
    assert!(took < Duration::from_secs(10), "{took:?}");
    let held: usize = lines
        .iter()
        .map(|line| {
            size_of::<LogLine>()
                + line.text.capacity()
                + line.from.as_ref().map_or(0, String::capacity)
        })
        .sum();
    assert!(held < text * 4, "{held} bytes for {text} of text");
    println!("{} lines in {took:?}, {held} bytes held", lines.len());
}

#[test]
fn a_finished_job_without_a_log_reports_nothing() {
    let transcript = Transcript::default();
    let view = JobView::queued(job(7, 1, 0, succeeded()));
    let report = transcript.report().view(&view, 0);
    assert!(report.builds.is_empty());
    assert!(report.job.phases.is_empty());
    assert_eq!(report.cause, None);
}
