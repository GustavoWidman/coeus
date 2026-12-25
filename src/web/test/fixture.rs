//! the simulated fleet, read through the real site

use std::{
    sync::Arc,
    time::{Duration, Instant},
};

use axum::{
    Router,
    body::Body,
    extract::connect_info::MockConnectInfo,
    http::{Request, StatusCode},
};
use serde_json::Value;
use tower::ServiceExt;

use super::{
    session::Browser,
    signin,
    sse::{Events, Message, body, get},
};
use crate::{
    common::model::Timestamp,
    web::{
        fixture::{Fixture, START, Scenario},
        signin::Caller,
    },
};

pub const ORIGIN: &str = "http://127.0.0.1:7979";

const MINUTE: i64 = 60_000;

pub fn caller() -> Caller {
    Caller("127.0.0.1:50000".parse().unwrap())
}

/// the simulated fleet's site, its clock held at 0, open to anyone
pub fn simulated() -> (Arc<Fixture>, Router) {
    let fixture = Fixture::new(Scenario::Instrument, 0.0);
    let router = fixture.site(None, ORIGIN, true).unwrap();
    (fixture, router.layer(MockConnectInfo(caller())))
}

pub async fn seek(router: &Router, t: f64) -> Value {
    post_seek(router, &format!("t={t}")).await
}

async fn post_seek(router: &Router, query: &str) -> Value {
    let request = Request::post(format!("/fixture/seek?{query}"))
        .body(Body::empty())
        .unwrap();
    let response = router.clone().oneshot(request).await.unwrap();
    assert_eq!(response.status(), StatusCode::OK);
    serde_json::from_str(&body(response).await).unwrap()
}

/// the fleet as a browser first sees it
pub async fn fleet_at(router: &Router) -> Value {
    let mut events = Events::open(router, "/api/stream", &[]).await;
    events.next().await.unwrap().data
}

pub fn machine<'a>(snapshot: &'a Value, host: &str) -> &'a Value {
    snapshot["machines"]
        .as_array()
        .unwrap()
        .iter()
        .find(|machine| machine["host"] == host)
        .unwrap()
}

/// the deployment of the rollout, by its run
fn rollout_of(snapshot: &Value) -> &Value {
    snapshot["deployments"]
        .as_array()
        .unwrap()
        .iter()
        .find(|deployment| deployment["origin"]["run_id"] == 1184)
        .expect("the rollout shows")
}

fn verdicts(deployment: &Value) -> Vec<(String, String)> {
    deployment["rows"]
        .as_array()
        .unwrap()
        .iter()
        .map(|row| {
            (
                row["host"].as_str().unwrap().to_owned(),
                row["verdict"].as_str().unwrap().to_owned(),
            )
        })
        .collect()
}

/// a snapshot as the timeline, not the path to it, decides: what machines
/// say, without when each was last heard
fn moment(mut snapshot: Value) -> Value {
    for machine in snapshot["machines"].as_array_mut().unwrap() {
        if let Some(state) = machine["state"].as_object_mut() {
            state.remove("seen_at");
        }
    }
    snapshot
}

/// checks that both sites come to show the same. what logs told arrives
/// after the moment they belong to, in no order.
async fn agree(one: &Router, other: &Router) {
    for _ in 0..200 {
        if moment(fleet_at(one).await) == moment(fleet_at(other).await) {
            return;
        }
        tokio::time::sleep(Duration::from_millis(25)).await;
    }
    let (one, other) = (moment(fleet_at(one).await), moment(fleet_at(other).await));
    assert_eq!(one["machines"], other["machines"]);
    assert_eq!(one["progress"], other["progress"]);
    assert_eq!(one["deployments"], other["deployments"]);
    assert_eq!(one, other);
}

/// the rollout once the diffs of its finished jobs were read from their logs
async fn summed(router: &Router) -> Value {
    for _ in 0..100 {
        let snapshot = fleet_at(router).await;
        let rollout = rollout_of(&snapshot).clone();
        let read = rollout["rows"]
            .as_array()
            .unwrap()
            .iter()
            .filter(|row| row["verdict"] == "done")
            .all(|row| row["job"]["diff"]["changes"].is_u64());
        if read {
            return rollout;
        }
        tokio::time::sleep(Duration::from_millis(20)).await;
    }
    panic!("the rollout's diffs were never read");
}

#[tokio::test]
async fn the_story_starts_mid_rollout() {
    let (_, router) = simulated();
    let status = seek(&router, 0.0).await;
    assert_eq!(status["now"], START);
    assert_eq!(status["speed"], 0.0);
    let snapshot = fleet_at(&router).await;
    assert_eq!(
        snapshot["now"], START,
        "a browser tells times by this clock"
    );

    let lab = &machine(&snapshot, "lab")["state"];
    assert_eq!(lab["running"]["id"], 61);
    assert_eq!(lab["running"]["state"]["phase"], "building");
    assert_eq!(lab["next"]["id"], 62);
    let progress = &snapshot["progress"][0];
    assert_eq!(progress["host"], "lab");
    assert_eq!(progress["builds"]["done"], 112);
    assert_eq!(progress["active"].as_array().unwrap().len(), 4);

    let laptop = machine(&snapshot, "laptop-mac");
    assert_eq!(laptop["link"]["kind"], "unreachable");
    assert_eq!(laptop["link"]["reason"]["kind"], "offline");
    assert_eq!(laptop["link"]["reason"]["last_seen"], START - 192 * MINUTE);
    assert_eq!(laptop["state"]["seen_at"], START - 192 * MINUTE);
    assert_eq!(laptop["state"]["recent"].as_array().unwrap().len(), 8);

    let desktop = &machine(&snapshot, "desktop-nixos")["state"];
    assert_eq!(desktop["recent"][0]["state"]["outcome"]["kind"], "failed");
    assert_eq!(
        desktop["recent"][0]["state"]["outcome"]["phase"],
        "building"
    );
    assert_eq!(
        machine(&snapshot, "oracle-1")["state"]["reboot_required"],
        true
    );
    assert_eq!(
        machine(&snapshot, "oracle-2")["state"]["pending_boot"],
        true
    );

    let outcomes: std::collections::BTreeSet<&str> = snapshot["machines"]
        .as_array()
        .unwrap()
        .iter()
        .flat_map(|machine| machine["state"]["recent"].as_array().unwrap())
        .map(|job| job["state"]["outcome"]["kind"].as_str().unwrap())
        .collect();
    assert_eq!(
        outcomes.into_iter().collect::<Vec<_>>(),
        [
            "cancelled",
            "failed",
            "interrupted",
            "rolled_back",
            "succeeded",
            "superseded",
            "up_to_date"
        ]
    );

    let rollout = rollout_of(&snapshot);
    let waves: Vec<&Value> = rollout["waves"]
        .as_array()
        .unwrap()
        .iter()
        .map(|wave| &wave["hosts"])
        .collect();
    assert_eq!(
        waves,
        [
            &serde_json::json!(["oracle-1"]),
            &serde_json::json!(["desktop-nixos", "lab", "oracle-2"])
        ]
    );
    assert_eq!(
        verdicts(rollout),
        [
            ("oracle-1".into(), "done".into()),
            ("desktop-nixos".into(), "failed".into()),
            ("lab".into(), "running".into()),
            ("oracle-2".into(), "done".into()),
            ("altar".into(), "pending".into()),
            ("laptop-mac".into(), "pending".into()),
        ]
    );
}

#[tokio::test]
async fn the_rollout_finishes_and_the_laptop_wakes_to_catch_up() {
    let (_, router) = simulated();
    let period = seek(&router, 0.0).await["period"].as_f64().unwrap();

    seek(&router, 45.0).await;
    let snapshot = fleet_at(&router).await;
    assert_eq!(machine(&snapshot, "altar")["state"]["running"]["id"], 43);
    assert_eq!(machine(&snapshot, "lab")["state"]["recent"][0]["id"], 61);
    let rollout = rollout_of(&snapshot).clone();
    assert_eq!(rollout["waves"].as_array().unwrap().len(), 3);
    let lab = rollout["rows"]
        .as_array()
        .unwrap()
        .iter()
        .find(|row| row["host"] == "lab")
        .unwrap()
        .clone();
    assert_eq!(lab["verdict"], "done");

    seek(&router, 80.0).await;
    let snapshot = fleet_at(&router).await;
    let laptop = machine(&snapshot, "laptop-mac");
    assert_eq!(laptop["link"]["kind"], "connected");
    assert_eq!(laptop["state"]["running"]["origin"]["kind"], "follow");
    assert_eq!(machine(&snapshot, "lab")["state"]["follow"]["paused"], true);
    assert!(verdicts(rollout_of(&snapshot)).contains(&("laptop-mac".into(), "catching_up".into())));

    seek(&router, period - 1.0).await;
    let rollout = summed(&router).await;
    assert!(verdicts(&rollout).contains(&("laptop-mac".into(), "caught_up".into())));
    let altar = rollout["rows"]
        .as_array()
        .unwrap()
        .iter()
        .find(|row| row["host"] == "altar")
        .unwrap();
    assert_eq!(altar["job"]["diff"]["changes"], 5);

    seek(&router, period).await;
    let snapshot = fleet_at(&router).await;
    assert_eq!(machine(&snapshot, "lab")["state"]["running"]["id"], 61);
}

#[tokio::test]
async fn a_moment_looks_the_same_however_the_clock_reached_it() {
    let (_, direct) = simulated();
    seek(&direct, 50.0).await;

    let (_, detoured) = simulated();
    for t in [50.0, 10.0, 50.0] {
        seek(&detoured, t).await;
        fleet_at(&detoured).await;
    }
    agree(&direct, &detoured).await;
}

#[tokio::test]
async fn moving_the_clock_back_forgets_the_diffs_of_jobs_not_yet_built() {
    let (_, fresh) = simulated();
    seek(&fresh, 10.0).await;

    let (_, router) = simulated();
    let period = seek(&router, 0.0).await["period"].as_f64().unwrap();
    seek(&router, period - 1.0).await;
    summed(&router).await;
    seek(&router, 10.0).await;
    let again = summed(&router).await;

    let lab = again["rows"]
        .as_array()
        .unwrap()
        .iter()
        .find(|row| row["host"] == "lab")
        .unwrap();
    assert_eq!(lab["verdict"], "running");
    assert!(lab["job"]["diff"].is_null(), "{lab}");
    agree(&fresh, &router).await;
}

#[tokio::test]
async fn a_machine_asleep_hands_out_no_log() {
    const LOG: &str = "/api/machines/laptop-mac/jobs/36/log";
    let (_, fresh) = simulated();
    seek(&fresh, 10.0).await;

    let (_, router) = simulated();
    seek(&router, 10.0).await;
    let refused = get(&router, LOG, &[]).await;
    assert_eq!(refused.status(), StatusCode::BAD_GATEWAY);
    assert!(body(refused).await.contains("offline"));
    agree(&fresh, &router).await;

    seek(&router, 70.0).await;
    read(&router, LOG).await;
}

#[tokio::test]
async fn a_seek_with_no_moment_holds_the_clock_where_it_runs_to() {
    let (_, router) = simulated();
    let began = Instant::now();
    let running = post_seek(&router, "t=30&speed=1").await;
    assert_eq!(running["t"], 30.0);
    tokio::time::sleep(Duration::from_millis(350)).await;

    let held = post_seek(&router, "").await;
    assert_eq!(held["speed"], 0.0);
    let t = held["t"].as_f64().unwrap();
    let latest = 30.1 + began.elapsed().as_secs_f64();
    assert!(
        (30.2..latest).contains(&t),
        "held at {t}, not before {latest}"
    );
    tokio::time::sleep(Duration::from_millis(250)).await;
    assert_eq!(post_seek(&router, "").await, held);
}

fn texts(messages: &[Message]) -> Vec<String> {
    messages
        .iter()
        .filter(|message| message.event == "lines")
        .flat_map(|message| message.data["lines"].as_array().unwrap().clone())
        .map(|line| line["text"].as_str().unwrap().to_owned())
        .collect()
}

#[tokio::test]
async fn a_simulated_job_s_log_grows_with_the_clock_and_resumes_by_line() {
    let (_, router) = simulated();
    seek(&router, 0.0).await;
    let path = "/api/machines/lab/jobs/61/log/live";

    let mut log = Events::open(&router, path, &[]).await;
    let mut first = Vec::new();
    while let Some(message) = log.within(Duration::from_millis(300)).await {
        first.push(message);
    }
    let lines = texts(&first);
    assert!(lines.iter().any(|text| text == "building"), "{lines:?}");
    let next = first.last().unwrap().id.clone();
    assert_eq!(first.last().unwrap().event, "report");

    seek(&router, 20.0).await;
    let tail = texts(&log.until(|message| message.event == "lines").await);
    assert!(!tail.is_empty());
    drop(log);

    seek(&router, 40.0).await;
    let mut resumed = Events::open(&router, path, &[("last-event-id", &next)]).await;
    let rest = resumed.until(|message| message.event == "ended").await;
    let rest_lines = texts(&rest);
    assert_eq!(rest_lines.first(), tail.first(), "resumed at {next}");
    assert!(rest_lines.iter().any(|text| text == "activating"));
    assert_eq!(rest_lines.last().unwrap(), "succeeded");

    let response = Events::open(&router, "/api/machines/oracle-1/jobs/24/log/live", &[]).await;
    let mut history = response;
    let whole = history.until(|message| message.event == "ended").await;
    assert!(
        texts(&whole)
            .iter()
            .any(|text| text.starts_with("5 changed"))
    );
}

#[tokio::test]
async fn a_simulated_failure_stops_the_builds_beside_it() {
    let (_, router) = simulated();
    let path = "/api/machines/desktop-nixos/jobs/88/log/live";
    let mut log = Events::open(&router, path, &[]).await;
    let whole = log.until(|message| message.event == "ended").await;
    let report = whole.iter().rev().find(|message| message.event == "report");
    let builds = report.unwrap().data["report"]["builds"].as_array().unwrap();

    let ended = |state: &str| -> Vec<&str> {
        builds
            .iter()
            .filter(|build| build["state"] == state)
            .map(|build| build["name"].as_str().unwrap())
            .collect()
    };
    assert_eq!(ended("failed"), ["zfs-kernel-2.2.7-6.13"]);
    assert_eq!(ended("stopped").len(), 3);
    assert!(ended("running").is_empty());
}

#[tokio::test]
async fn a_job_the_fleet_never_ran_is_not_found() {
    let (_, router) = simulated();
    let response = router
        .clone()
        .oneshot(
            Request::get("/api/machines/lab/jobs/9999/log")
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(response.status(), StatusCode::NOT_FOUND);
}

#[tokio::test]
async fn signing_in_to_the_simulated_fleet_opens_its_stream() {
    let fixture = Fixture::new(Scenario::Instrument, 0.0);
    let router = fixture
        .site(None, ORIGIN, false)
        .unwrap()
        .layer(MockConnectInfo(caller()));

    let response = get(&router, "/api/stream", &[]).await;
    assert_eq!(response.status(), StatusCode::UNAUTHORIZED);
    let hello: Value =
        serde_json::from_str(&body(get(&router, "/api/hello", &[]).await).await).unwrap();
    assert_eq!(hello["signin"], serde_json::json!([ORIGIN]));

    let browser = Browser::new();
    let request = signin::request(&browser, ORIGIN, Timestamp::now());
    let (status, answer) = signin::post(&router, &request).await;
    assert_eq!(status, StatusCode::OK, "{answer}");
    let answer: Value = serde_json::from_str(&answer).unwrap();
    assert_eq!(answer["viewer"]["login"], Fixture::viewer().login);
    let token = answer["token"].as_str().unwrap();

    let mut events = Events::signed(&router, &browser, token, "/api/stream").await;
    let snapshot = events.next().await.unwrap();
    assert_eq!(snapshot.event, "snapshot");
    assert_eq!(snapshot.data["viewer"], answer["viewer"]);
    assert_eq!(snapshot.data["machines"].as_array().unwrap().len(), 6);
}

pub async fn read(router: &Router, path: &str) -> Value {
    let response = get(router, path, &[]).await;
    assert_eq!(response.status(), StatusCode::OK, "{path}");
    serde_json::from_str(&body(response).await).unwrap()
}

#[tokio::test]
async fn the_first_message_holds_the_last_three_weeks() {
    let (_, router) = simulated();
    seek(&router, 0.0).await;
    let snapshot = fleet_at(&router).await;

    let deployments = snapshot["deployments"].as_array().unwrap();
    assert!(
        (40..=50).contains(&deployments.len()),
        "{}",
        deployments.len()
    );
    let ordered: Vec<i64> = deployments
        .iter()
        .map(|deployment| deployment["ordered_at"].as_i64().unwrap())
        .collect();
    assert!(ordered.is_sorted_by(|newer, older| newer >= older));
    let span = START - ordered.last().unwrap();
    assert!((20 * 24 * 60 * MINUTE..=21 * 24 * 60 * MINUTE).contains(&span));

    // everything a deployment names is there with it
    let commits: std::collections::BTreeMap<&str, &Value> = snapshot["commits"]
        .as_array()
        .unwrap()
        .iter()
        .map(|commit| (commit["rev"].as_str().unwrap(), commit))
        .collect();
    for deployment in deployments {
        let revs = deployment["commits"].as_array().unwrap().iter();
        let own = (deployment["source"]["kind"] == "git").then(|| &deployment["source"]["rev"]);
        for rev in revs.chain(own) {
            let commit = commits[rev.as_str().unwrap()];
            assert!(!commit["subject"].as_str().unwrap().is_empty());
        }
    }
    let rollout = rollout_of(&snapshot);
    assert_eq!(rollout["commits"].as_array().unwrap().len(), 3);
    assert_eq!(snapshot["vitals"].as_array().unwrap().len(), 6);

    // what is older is one request away, and that is all there is
    let before = ordered.last().unwrap();
    let older = read(&router, &format!("/api/deployments?before={before}")).await;
    assert_eq!(older["deployments"].as_array().unwrap().len(), 8);
    assert_eq!(older["more"], false);
}

#[tokio::test]
async fn a_generation_names_what_built_it() {
    let (_, router) = simulated();
    seek(&router, 0.0).await;
    let path = "/api/machines/oracle-1/generations";
    let before = read(&router, path).await;
    let newest = &before["generations"][0];
    assert_eq!(newest["number"], 804);
    assert_eq!(newest["current"], true);
    assert_eq!(newest["booted"], false, "it needs a reboot");
    assert!(
        newest["source"]["rev"]
            .as_str()
            .unwrap()
            .starts_with("2cbe6da")
    );
    let oldest = before["generations"].as_array().unwrap().last().unwrap();
    assert!(oldest["source"].is_null(), "no job it remembers made it");

    // the list a machine had is not the one it has after a job
    let path = "/api/machines/altar/generations";
    assert_eq!(read(&router, path).await["generations"][0]["number"], 412);
    seek(&router, 62.0).await;
    let after = read(&router, path).await;
    assert_eq!(after["generations"][0]["number"], 413);
    let current: Vec<&Value> = after["generations"]
        .as_array()
        .unwrap()
        .iter()
        .filter(|generation| generation["current"] == true)
        .collect();
    assert_eq!(current.len(), 1);
    assert!(
        current[0]["source"]["rev"]
            .as_str()
            .unwrap()
            .starts_with("2cbe6da")
    );
}

#[tokio::test]
async fn a_deployment_s_changes_are_told_once_for_the_machines_that_share_them() {
    let (_, router) = simulated();
    seek(&router, 0.0).await;
    let detail = read(&router, "/api/deployments/2d2eef4459f7ebbf").await;
    let changes = detail["changes"].as_array().unwrap();
    let coeusd: Vec<&Value> = changes
        .iter()
        .filter(|change| change["name"] == "coeusd")
        .collect();
    assert_eq!(coeusd.len(), 1);
    assert_eq!(
        coeusd[0]["hosts"],
        serde_json::json!(["oracle-1", "oracle-2"])
    );
    assert_eq!(coeusd[0]["after"], serde_json::json!(["0.4.1"]));
}

#[tokio::test]
async fn a_machine_asleep_keeps_its_past() {
    let (_, router) = simulated();
    seek(&router, 0.0).await;
    let first = read(&router, "/api/machines/laptop-mac/jobs?limit=20").await;
    assert_eq!(first["jobs"][0]["id"], 36);
    assert_eq!(first["more"], true);
    let last = first["jobs"][19]["id"].as_u64().unwrap();
    let rest = read(
        &router,
        &format!("/api/machines/laptop-mac/jobs?limit=50&before={last}"),
    )
    .await;
    assert_eq!(rest["jobs"][0]["id"], last - 1);
    assert_eq!(rest["more"], false);
}

#[tokio::test]
async fn a_rollout_adds_rows_and_deployments_but_never_moves_one() {
    let (_, router) = simulated();
    seek(&router, 0.0).await;
    let orders = |snapshot: &Value| -> Vec<Value> {
        let deployments = snapshot["deployments"].as_array().unwrap().iter();
        deployments
            .map(|deployment| deployment["order"].clone())
            .collect()
    };
    let first = orders(&fleet_at(&router).await);
    let mut verdicts_of = std::collections::BTreeSet::new();
    for t in (1..108).step_by(3) {
        seek(&router, f64::from(t)).await;
        let snapshot = fleet_at(&router).await;
        assert_eq!(orders(&snapshot), first, "at {t}");
        let hosts: Vec<String> = verdicts(rollout_of(&snapshot))
            .into_iter()
            .map(|(host, _)| host)
            .collect();
        verdicts_of.insert(hosts);
    }
    assert_eq!(
        verdicts_of.into_iter().collect::<Vec<_>>(),
        [[
            "oracle-1",
            "desktop-nixos",
            "lab",
            "oracle-2",
            "altar",
            "laptop-mac"
        ]]
    );
}
