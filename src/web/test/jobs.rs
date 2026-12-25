//! logs read from their machine once, for every browser that asks

use std::time::{Duration, Instant};

use axum::{Router, http::StatusCode};
use http_body_util::BodyExt;
use serde_json::Value;

use super::{
    daemon::Daemon,
    host, job,
    log::{Log, broken_build, cannot_build},
    machine,
    sse::{Events, Message, body, get, link, view, viewer},
    succeeded,
};
use crate::{
    client::{Link, Unreach},
    common::model::{AttachFrame, ClosureDiff, Failure, JobState, Outcome, PackageChange, Phase},
    web::{
        jobs::{Jobs, Loss},
        site::{Access, Settings, Site},
        source::Source,
    },
};

fn site(source: Source) -> Site {
    Site::start(
        source.hosts(),
        source,
        Settings {
            web_dir: None,
            served_by: "lab".parse().unwrap(),
            access: Access::Open(viewer()),
            push: None,
            control: false,
        },
    )
}

/// a job that builds sprocket and has printed `lines` lines of it
fn building(lines: usize) -> (Log, u64) {
    let mut log = Log::started();
    log.phase(Phase::Building);
    let id = log.builds("sprocket-1.2");
    for at in 0..lines {
        log.output(id, &format!("line {at}"));
    }
    (log, id)
}

/// what `write` adds to `log`
fn more(log: &mut Log, write: impl FnOnce(&mut Log)) -> Vec<AttachFrame> {
    let before = log.frames.len();
    write(log);
    log.frames[before..].to_vec()
}

async fn json(router: &Router, path: &str) -> Value {
    let response = get(router, path, &[]).await;
    assert_eq!(response.status(), StatusCode::OK, "{path}");
    serde_json::from_str(&body(response).await).unwrap()
}

fn texts(messages: &[Message]) -> Vec<String> {
    messages
        .iter()
        .filter(|message| message.event == "lines")
        .flat_map(|message| message.data["lines"].as_array().unwrap().clone())
        .map(|line| line["text"].as_str().unwrap().to_owned())
        .collect()
}

fn ended(message: &Message) -> bool {
    message.event == "ended"
}

async fn eventually(what: &str, mut holds: impl FnMut() -> bool) {
    for _ in 0..500 {
        if holds() {
            return;
        }
        tokio::time::sleep(Duration::from_millis(10)).await;
    }
    panic!("never: {what}");
}

const JOB: &str = "/api/machines/harbor/jobs/7";
const LOG: &str = "/api/machines/harbor/jobs/7/log";
const LIVE: &str = "/api/machines/harbor/jobs/7/log/live";

#[tokio::test]
async fn a_finished_job_is_read_once_for_everyone() {
    let daemon = Daemon::start().await;
    daemon.write(7, broken_build(true).frames);
    let site = site(daemon.source());

    let pages = futures_util::future::join_all((0..8).map(|_| json(&site.router, LOG))).await;
    let mut stream = Events::open(&site.router, LIVE, &[]).await;
    let followed = stream.until(ended).await;
    let report = json(&site.router, JOB).await;

    assert_eq!(daemon.asked(), [(7, 0)], "one attach for all of them");
    let page = &pages[0];
    assert!(pages.iter().all(|other| other == page));
    assert_eq!(page["live"], false);
    let lines = page["lines"].as_array().unwrap();
    assert_eq!(page["next"], lines.len());
    assert_eq!(report["lines"], lines.len());
    assert_eq!(texts(&followed).len(), lines.len());
    assert_eq!(report["cause"]["title"], "sprocket-1.2 failed to build");
    assert_eq!(report["cause"]["exit_code"], 2);

    // a page starts where it is asked to, past the end too
    let tail = json(&site.router, &format!("{LOG}?from=3")).await;
    assert_eq!(tail["lines"].as_array().unwrap()[..], lines[3..]);
    let past = json(&site.router, &format!("{LOG}?from=9999")).await;
    assert_eq!(past["lines"], serde_json::json!([]));
    assert_eq!(past["next"], 9999);
}

#[tokio::test]
async fn a_log_cut_short_ends_as_its_job_did() {
    let daemon = Daemon::start().await;
    let (log, _) = building(3);
    daemon.write(7, log.frames);
    daemon.cut_short(7, Outcome::Cancelled, true);
    let site = site(daemon.source());

    let page = json(&site.router, LOG).await;
    assert_eq!(page["live"], false);
    let lines = page["lines"].as_array().unwrap();
    assert_eq!(lines.last().unwrap()["text"], "cancelled");
    let report = json(&site.router, JOB).await;
    assert_eq!(report["job"]["state"]["outcome"]["kind"], "cancelled");
    assert_eq!(report["builds"][0]["state"], "stopped");
}

#[tokio::test]
async fn a_machine_silent_about_a_finished_job_is_given_up_on() {
    let daemon = Daemon::start().await;
    daemon.write(7, []);
    daemon.cut_short(7, Outcome::Succeeded, false);
    let jobs = Jobs::new(daemon.source());

    let opening = tokio::spawn({
        let jobs = jobs.clone();
        async move { jobs.open(&host("harbor"), 7).await.map(drop) }
    });
    eventually("asked", || !daemon.asked().is_empty()).await;
    tokio::time::sleep(Duration::from_millis(300)).await;
    assert!(!opening.is_finished());
    tokio::time::pause();
    let lost = Loss::Unfinished {
        host: host("harbor"),
        job: 7,
    };
    assert_eq!(opening.await.unwrap(), Err(lost));
}

#[tokio::test]
async fn a_running_job_is_followed_as_it_goes() {
    let daemon = Daemon::start().await;
    let (mut log, id) = building(3);
    daemon.write(7, log.frames.clone());
    let site = site(daemon.source());

    let before = Instant::now();
    let report = json(&site.router, JOB).await;
    assert!(before.elapsed() < Duration::from_secs(2));
    assert_eq!(report["job"]["state"]["phase"], "building");
    assert_eq!(report["builds"][0]["state"], "running");
    assert_eq!(report["lines"], 6);
    let page = json(&site.router, LOG).await;
    assert_eq!(page["live"], true);
    assert_eq!(page["next"], 6);

    let mut first = Events::open(&site.router, &format!("{LIVE}?from=6"), &[]).await;
    let mut second = Events::open(&site.router, LIVE, &[]).await;
    let caught_up = second.next().await.unwrap();
    assert_eq!(caught_up.event, "lines");
    assert_eq!(caught_up.id, "6");
    assert_eq!(first.next().await.unwrap().event, "report");

    daemon.write(7, more(&mut log, |log| log.output(id, "line 3")));
    let line = first.within(Duration::from_secs(1)).await.unwrap();
    assert_eq!(texts(std::slice::from_ref(&line)), ["line 3"]);
    assert_eq!(line.id, "7");
    assert_eq!(line.data["next"], 7);

    daemon.write(
        7,
        more(&mut log, |log| {
            log.wait(5);
            log.built(id);
            log.finish(Outcome::Succeeded);
        }),
    );
    let rest = first.until(ended).await;
    assert_eq!(texts(&rest), ["built in 5s", "succeeded"]);
    let last = &rest[rest.len() - 2];
    assert_eq!(last.event, "report", "the last word before the end");
    assert_eq!(last.data["report"]["builds"][0]["state"], "built");
    assert_eq!(
        last.data["report"]["job"]["state"]["outcome"]["kind"],
        "succeeded"
    );
    assert_eq!(rest.last().unwrap().id, "9");
    assert!(first.next().await.is_none());
    assert_eq!(
        texts(&second.until(ended).await).last().unwrap(),
        "succeeded"
    );
    assert_eq!(daemon.asked().len(), 1);
}

#[tokio::test]
async fn a_line_has_the_same_number_on_every_host() {
    let daemon = Daemon::start().await;
    let (mut log, id) = building(5);
    daemon.write(7, log.frames.clone());
    let (here, there) = (site(daemon.source()), site(daemon.source()));

    let mut stream = Events::open(&here.router, LIVE, &[]).await;
    let seen = stream.until(|message| message.event == "lines").await;
    let last = seen.last().unwrap().id.clone();
    drop(stream);
    daemon.write(
        7,
        more(&mut log, |log| {
            log.output(id, "after");
            log.built(id);
            log.finish(Outcome::Succeeded);
        }),
    );

    // the id of the last message wins over where the request first began
    let mut resumed = Events::open(
        &there.router,
        &format!("{LIVE}?from=0"),
        &[("last-event-id", &last)],
    )
    .await;
    let rest = resumed.until(ended).await;
    assert_eq!(
        texts(&rest),
        ["after", "built in under a second", "succeeded"]
    );

    let whole = json(&there.router, LOG).await;
    let mut lines = texts(&seen);
    lines.extend(texts(&rest));
    let expected: Vec<&str> = whole["lines"]
        .as_array()
        .unwrap()
        .iter()
        .map(|line| line["text"].as_str().unwrap())
        .collect();
    assert_eq!(lines, expected);
}

#[tokio::test]
async fn a_daemon_that_restarts_is_asked_for_the_rest_only() {
    let daemon = Daemon::start().await;
    let (mut log, id) = building(3);
    let read = log.frames.len() as u64;
    daemon.write(7, log.frames.clone());
    let site = site(daemon.source());
    let mut stream = Events::open(&site.router, LIVE, &[]).await;
    let mut seen = stream.until(|message| message.event == "lines").await;

    daemon.hang_up();
    eventually("the log is asked for again", || daemon.asked().len() == 2).await;
    daemon.write(
        7,
        more(&mut log, |log| {
            log.output(id, "line 3");
            log.built(id);
            log.finish(Outcome::Succeeded);
        }),
    );
    seen.extend(stream.until(ended).await);

    assert_eq!(daemon.asked(), [(7, 0), (7, read)]);
    let lines = texts(&seen);
    let expected = Log::texts(&log.frames);
    assert_eq!(lines, expected, "no line lost or told twice");
}

#[tokio::test]
async fn a_job_or_machine_nobody_knows_is_not_found() {
    let daemon = Daemon::start().await;
    let site = site(daemon.source());

    for path in ["", "/log", "/log/live", "/diff"] {
        let response = get(
            &site.router,
            &format!("/api/machines/harbor/jobs/9{path}"),
            &[],
        )
        .await;
        assert_eq!(response.status(), StatusCode::NOT_FOUND, "{path}");
        assert_eq!(body(response).await, "harbor knows no job 9");

        let response = get(
            &site.router,
            &format!("/api/machines/reef/jobs/7{path}"),
            &[],
        )
        .await;
        assert_eq!(response.status(), StatusCode::NOT_FOUND, "{path}");
    }
}

#[tokio::test]
async fn a_machine_out_of_reach_is_asked_again_next_time() {
    let daemon = Daemon::start().await;
    // nothing listens there
    let closed = {
        let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        listener.local_addr().unwrap().port()
    };
    let unreachable = site(Source::Live(daemon.fleet(closed)));
    let response = get(&unreachable.router, LOG, &[]).await;
    assert_eq!(response.status(), StatusCode::BAD_GATEWAY);
    assert!(!body(response).await.is_empty(), "it says why");

    let jobs = Jobs::new(daemon.source());
    let unknown = jobs.open(&host("harbor"), 7).await.err();
    assert!(matches!(unknown, Some(Loss::Unknown { job: 7, .. })));
    daemon.write(7, broken_build(true).frames);
    let reading = jobs.open(&host("harbor"), 7).await.unwrap();
    assert!(reading.is_ended());
    assert_eq!(daemon.asked().len(), 2);
}

#[tokio::test]
async fn a_diff_is_served_from_the_log_it_was_read_in() {
    let daemon = Daemon::start().await;
    let (mut log, id) = building(1);
    daemon.write(7, log.frames.clone());
    let site = site(daemon.source());
    let path = format!("{JOB}/diff");

    let response = get(&site.router, &path, &[]).await;
    assert_eq!(response.status(), StatusCode::NOT_FOUND);
    assert_eq!(
        body(response).await,
        "job 7 has yet to tell what it changes"
    );

    let diff = ClosureDiff {
        changes: vec![PackageChange {
            name: "sprocket".into(),
            before: vec!["1.1".into()],
            after: vec!["1.2".into()],
            size_delta: 2048,
        }],
    };
    daemon.write(
        7,
        more(&mut log, |log| {
            log.built(id);
            log.event(crate::common::model::JobEvent::Diff(diff));
        }),
    );
    let jobs = site.jobs.clone();
    eventually("the diff is a fact", || {
        jobs.facts(&host("harbor"), 7)
            .is_some_and(|facts| facts.diff.is_some())
    })
    .await;
    let diff = json(&site.router, &path).await;
    assert_eq!(diff["changes"][0]["name"], "sprocket");
    assert_eq!(daemon.asked().len(), 1);
}

#[tokio::test]
async fn the_logs_cards_show_something_of_are_read_unasked() {
    let daemon = Daemon::start().await;
    daemon.write(7, broken_build(true).frames);
    let (log, _) = building(1);
    daemon.write(8, log.frames);
    let mut old = Log::started();
    old.phase(Phase::Building);
    old.finish(Outcome::Succeeded);
    daemon.write(6, old.frames);
    let site = site(daemon.source());

    let failure = Failure::new(Phase::Building, cannot_build("nixos-system-harbor-27.05"));
    let phase = Phase::Building;
    let harbor = machine(
        "harbor",
        vec![
            job(8, 3, 2_000, JobState::Running { phase }),
            job(7, 2, 1_000, JobState::Finished(Outcome::Failed(failure))),
            job(6, 1, 0, succeeded()),
        ],
    );
    view(&site.inputs, 0, harbor).await;

    let jobs = site.jobs.clone();
    eventually("every card has its facts", || {
        [6, 7, 8]
            .iter()
            .all(|id| jobs.facts(&host("harbor"), *id).is_some())
    })
    .await;
    let facts = |id| site.jobs.facts(&host("harbor"), id).unwrap();
    assert_eq!(
        facts(7).cause.as_deref(),
        Some("sprocket-1.2 failed to build")
    );
    assert_eq!(facts(7).phases.len(), 3);
    assert_eq!(facts(8).phases.len(), 1);
    assert_eq!(facts(8).phases[0].ended_at, None);

    let mut fleet = site.fleet.clone();
    let told = fleet.wait_for(|state| {
        let mut rows = state
            .deployments
            .values()
            .filter_map(|deployment| deployment.value.as_ref())
            .flat_map(|deployment| &deployment.rows);
        rows.any(|row| row.job.as_ref().is_some_and(|job| job.phases.len() == 3))
    });
    tokio::time::timeout(Duration::from_secs(5), told)
        .await
        .expect("the deployment shows its job's phases")
        .unwrap();
    let mut asked = daemon.asked();
    asked.sort_unstable();
    assert_eq!(asked, [(6, 0), (7, 0), (8, 0)]);
}

#[tokio::test]
async fn what_a_machine_could_not_answer_is_read_once_it_is_back() {
    let daemon = Daemon::start().await;
    let site = site(daemon.source());
    let failure = Failure::new(Phase::Building, cannot_build("nixos-system-harbor-27.05"));
    let failed = job(7, 2, 1_000, JobState::Finished(Outcome::Failed(failure)));
    link(&site.inputs, 0, "harbor", Link::Connected).await;
    view(&site.inputs, 0, machine("harbor", vec![failed])).await;
    eventually("the log is asked for", || daemon.asked().len() == 1).await;

    daemon.write(7, broken_build(true).frames);
    let away = Link::Unreachable(Unreach::Failed("gone".into()));
    link(&site.inputs, 1, "harbor", away).await;
    tokio::time::sleep(Duration::from_millis(100)).await;
    assert_eq!(daemon.asked().len(), 1);

    link(&site.inputs, 2, "harbor", Link::Connected).await;
    let jobs = site.jobs.clone();
    eventually("the log is read", || {
        jobs.facts(&host("harbor"), 7).is_some()
    })
    .await;
}

#[tokio::test]
async fn text_nobody_reads_makes_room_and_leaves_its_facts() {
    let daemon = Daemon::start().await;
    for id in [7, 8, 9] {
        daemon.write(id, broken_build(true).frames);
    }
    let jobs = Jobs::with_room(daemon.source(), 1);
    let harbor = host("harbor");

    // a reading someone holds stays however little room there is
    let held = jobs.open(&harbor, 7).await.unwrap();
    drop(jobs.open(&harbor, 8).await.unwrap());
    drop(jobs.open(&harbor, 9).await.unwrap());
    // room is made once the last one read is let go
    tokio::time::sleep(Duration::from_millis(50)).await;
    assert!(std::sync::Arc::ptr_eq(
        &held,
        &jobs.open(&harbor, 7).await.unwrap()
    ));
    assert_eq!(daemon.asked().len(), 3);

    drop(jobs.open(&harbor, 8).await.unwrap());
    assert_eq!(daemon.asked().len(), 4, "8 was let go and read again");
    for id in [7, 8, 9] {
        assert!(jobs.facts(&harbor, id).unwrap().cause.is_some());
    }
}

#[tokio::test]
async fn forgetting_ends_the_streams_of_a_past_that_is_gone() {
    let daemon = Daemon::start().await;
    let (log, _) = building(2);
    daemon.write(7, log.frames);
    let site = site(daemon.source());
    let mut stream = Events::open(&site.router, LIVE, &[]).await;
    stream.until(|message| message.event == "report").await;

    site.jobs.forget();
    assert_eq!(site.jobs.facts(&host("harbor"), 7), None);
    let rest = tokio::time::timeout(Duration::from_secs(2), stream.next()).await;
    assert!(rest.unwrap().is_none(), "it ends without an `ended`");
    json(&site.router, LOG).await;
    assert_eq!(daemon.asked().len(), 2);
}

/// a builder that prints without pause wakes a browser twenty times a second
/// at most, and sends it the whole report twice
#[tokio::test]
async fn a_busy_log_leaves_in_few_writes() {
    let daemon = Daemon::start().await;
    let (mut log, _) = building(1);
    daemon.write(7, log.frames.clone());
    let site = site(daemon.source());
    let mut stream = get(&site.router, LIVE, &[]).await.into_body();
    let first = stream.frame().await.unwrap().unwrap().into_data().unwrap();
    assert!(!first.is_empty());

    let began = Instant::now();
    let writer = async {
        for at in 0..100 {
            let frames = more(&mut log, |log| {
                let id = log.builds(&format!("part-{at}"));
                log.built(id);
            });
            daemon.write(7, frames);
            tokio::time::sleep(Duration::from_millis(10)).await;
        }
        daemon.write(7, more(&mut log, |log| log.finish(Outcome::Succeeded)));
    };
    let reader = async {
        let (mut writes, mut text) = (0, String::new());
        while let Some(frame) = stream.frame().await {
            writes += 1;
            text += std::str::from_utf8(&frame.unwrap().into_data().unwrap()).unwrap();
        }
        (writes, text)
    };
    let ((), (writes, text)) = tokio::join!(writer, reader);
    let took = began.elapsed().as_millis();

    assert!(writes <= took / 50 + 2, "{writes} writes in {took} ms");
    let reports = text.matches("event: report").count() as u128;
    assert!(reports <= took / 500 + 2, "{reports} reports in {took} ms");
    assert!(reports >= 2);
    assert_eq!(text.matches("\"text\":\"started\"").count(), 100);
}

#[tokio::test]
async fn a_long_log_leaves_in_messages_a_browser_can_take() {
    const LINES: usize = 10_000;
    let daemon = Daemon::start().await;
    let (mut log, id) = building(LINES);
    log.built(id);
    log.finish(Outcome::Succeeded);
    daemon.write(7, log.frames);
    let site = site(daemon.source());

    let mut stream = Events::open(&site.router, LIVE, &[]).await;
    let messages = stream.until(ended).await;
    let sizes: Vec<usize> = messages
        .iter()
        .filter_map(|message| message.data["lines"].as_array().map(Vec::len))
        .collect();
    assert_eq!(sizes.iter().sum::<usize>(), LINES + 5);
    assert!(sizes.iter().all(|&lines| lines <= 4096), "{sizes:?}");
    let reports = messages.iter().filter(|message| message.event == "report");
    assert_eq!(reports.count(), 1, "once every line is there");
}
