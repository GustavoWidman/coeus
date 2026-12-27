//! orders placed on the simulated fleet, through its site: what each machine
//! answers, and what a browser sees come of it

use std::time::Duration;

use axum::{
    Router,
    body::Body,
    extract::connect_info::MockConnectInfo,
    http::{HeaderMap, HeaderValue, Method, Request, StatusCode, header},
};
use serde_json::{Value, json};
use tower::ServiceExt;

use super::{
    fixture::{ORIGIN, caller, fleet_at, machine, read, seek, simulated},
    session::Browser,
    signin,
    sse::{Events, body, get},
};
use crate::{
    common::model::Timestamp,
    web::{
        control::path,
        fixture::{Fixture, START, Scenario},
    },
};

const ORDER: &str = "00000000000000ab";
const ANOTHER: &str = "00000000000000cd";
/// what most of the fleet runs as the story starts, and what it moves to
const RUNS: &str = "91f0e2a";
const RELEASE: &str = "2cbe6da";

async fn send(router: &Router, order: &Value, headers: HeaderMap) -> (StatusCode, Value) {
    let order = order.to_string();
    let mut request = Request::post(path(order.as_bytes()))
        .body(Body::from(order))
        .unwrap();
    *request.headers_mut() = headers;
    let response = router.clone().oneshot(request).await.unwrap();
    let status = response.status();
    let answer = body(response).await;
    let answer = serde_json::from_str(&answer).unwrap_or(Value::String(answer));
    (status, answer)
}

/// what the one machine of `order` answers
async fn outcome(router: &Router, order: Value) -> Value {
    let (status, answer) = send(router, &order, HeaderMap::new()).await;
    assert_eq!(status, StatusCode::OK, "{answer}");
    let results = answer["results"].as_array().unwrap();
    assert_eq!(results.len(), 1);
    results[0]["outcome"].clone()
}

fn place(order: &str, host: &str, source: Value, action: &str) -> Value {
    json!({ "kind": "deploy", "order": order, "hosts": [host], "source": source, "action": action })
}

fn commit(short: &str) -> Value {
    let rev = crate::web::fixture::commit(short).to_string();
    json!({ "kind": "commit", "rev": rev, "git_ref": "main" })
}

fn generation(number: u32) -> Value {
    json!({ "kind": "generation", "number": number })
}

fn on(kind: &str, host: &str) -> Value {
    json!({ "kind": kind, "host": host })
}

fn cancel(host: &str, job: u64) -> Value {
    json!({ "kind": "cancel", "host": host, "job": job })
}

fn started(job: u64) -> Value {
    json!({ "kind": "started", "job": job })
}

async fn state(router: &Router, host: &str) -> Value {
    machine(&fleet_at(router).await, host)["state"].clone()
}

/// the phases the log of `host`'s job tells of
async fn phases(router: &Router, host: &str, job: u64) -> Vec<String> {
    let log = read(router, &format!("/api/machines/{host}/jobs/{job}/log")).await;
    let lines = log["lines"].as_array().unwrap().iter();
    lines
        .filter(|line| line["kind"] == "phase")
        .map(|line| line["text"].as_str().unwrap().to_owned())
        .collect()
}

#[tokio::test]
async fn a_ref_deployed_on_an_idle_machine_shows_at_once_and_becomes_what_it_runs() {
    let (_, router) = simulated();
    seek(&router, 1.0).await;
    let mut events = Events::open(&router, "/api/stream", &[]).await;
    events.next().await.unwrap();

    let main = json!({ "kind": "ref", "git_ref": "main" });
    let order = place(ORDER, "altar", main, "switch");
    assert_eq!(outcome(&router, order).await, started(43));

    // the clock is held, and browsers hear of it all the same
    let news = events.within(Duration::from_secs(5)).await;
    assert!(news.is_some(), "the stream tells of the order");
    let altar = state(&router, "altar").await;
    let job = &altar["next"];
    assert_eq!((&job["id"], &job["order"]), (&json!(43), &json!(ORDER)));
    assert_eq!(job["ordered_at"], START + 1_000);
    assert_eq!(job["origin"]["user"], Fixture::viewer().login);
    let rev = job["source"]["rev"].as_str().unwrap();
    assert!(rev.starts_with(RELEASE), "{rev}");
    let page = read(&router, &format!("/api/deployments/{ORDER}")).await;
    assert_eq!(page["deployment"]["rows"][0]["host"], "altar");

    seek(&router, 12.0).await;
    let running = &state(&router, "altar").await["running"];
    assert_eq!(running["state"]["kind"], "running");

    seek(&router, 36.0).await;
    let altar = state(&router, "altar").await;
    assert_eq!(altar["recent"][0]["id"], 43);
    assert_eq!(altar["recent"][0]["state"]["outcome"]["kind"], "succeeded");
    assert_eq!(altar["generation"], 413);
    assert_eq!(altar["deployed"]["rev"], rev);
    assert_eq!(altar["follow"]["paused"], false);
    assert_eq!(
        phases(&router, "altar", 43).await,
        [
            "fetching",
            "evaluating",
            "building",
            "activating",
            "verifying"
        ]
    );

    // the story's own deployment finds the machine there already
    seek(&router, 60.0).await;
    let recent = &state(&router, "altar").await["recent"][0];
    assert_eq!(recent["id"], 44);
    assert_eq!(recent["state"]["outcome"]["kind"], "up_to_date");
}

#[tokio::test]
async fn the_commit_that_breaks_zfs_breaks_it_again() {
    let (_, router) = simulated();
    seek(&router, 0.0).await;
    let order = place(ORDER, "desktop-nixos", commit(RELEASE), "switch");
    assert_eq!(outcome(&router, order).await, started(89));
    seek(&router, 40.0).await;
    let desktop = state(&router, "desktop-nixos").await;
    let failed = &desktop["recent"][0]["state"]["outcome"];
    assert_eq!(failed["kind"], "failed");
    assert_eq!(failed["phase"], "building");
    assert_eq!(failed["message"], "zfs-kernel-2.2.7-6.13 failed to build");
    assert_eq!(desktop["generation"], 1366, "nothing changed");
}

#[tokio::test]
async fn a_frozen_machine_sits_the_rollout_out_and_catches_up_after() {
    let (_, router) = simulated();
    seek(&router, 1.0).await;
    let freeze = json!({ "kind": "freeze", "host": "altar", "minutes": 1, "reason": "benchmarks" });
    let until = START + 61_000;
    assert_eq!(
        outcome(&router, freeze.clone()).await,
        json!({ "kind": "frozen", "until": until })
    );
    let frozen = &state(&router, "altar").await["frozen"];
    assert_eq!(frozen["until"], until);
    assert_eq!(frozen["reason"], "benchmarks");
    assert_eq!(frozen["by"]["user"], Fixture::viewer().login);

    let order = place(ORDER, "altar", commit(RELEASE), "switch");
    for refused in [order, on("reboot", "altar"), freeze] {
        let answer = outcome(&router, refused).await;
        assert_eq!(answer["kind"], "refused");
        let detail = answer["detail"].as_str().unwrap();
        assert!(detail.starts_with("frozen for another 1m"), "{detail}");
    }

    // the wave it belongs to starts at 37.5
    seek(&router, 60.0).await;
    let altar = state(&router, "altar").await;
    assert_eq!(altar["recent"][0]["id"], 42);
    assert_eq!(
        (&altar["running"], &altar["next"]),
        (&Value::Null, &Value::Null)
    );

    seek(&router, 64.0).await;
    let altar = state(&router, "altar").await;
    assert_eq!(altar["frozen"], Value::Null);
    assert_eq!(altar["running"]["id"], 43);
    assert_eq!(altar["running"]["origin"]["kind"], "follow");
}

#[tokio::test]
async fn a_thawed_machine_catches_up_at_once() {
    let (_, router) = simulated();
    seek(&router, 1.0).await;
    let freeze = json!({ "kind": "freeze", "host": "altar", "minutes": 960, "reason": null });
    assert_eq!(outcome(&router, freeze).await["kind"], "frozen");
    let thawed = json!({ "kind": "thawed" });
    assert_eq!(outcome(&router, on("thaw", "altar")).await, thawed);
    let altar = state(&router, "altar").await;
    assert_eq!(altar["frozen"], Value::Null);
    assert_eq!(altar["next"]["origin"]["kind"], "follow");
    assert_eq!(outcome(&router, on("thaw", "altar")).await, thawed);
}

#[tokio::test]
async fn a_rollback_goes_back_and_holds_the_machine_there() {
    let (_, router) = simulated();
    seek(&router, 0.0).await;
    let order = place(ORDER, "oracle-1", generation(803), "switch");
    assert_eq!(outcome(&router, order).await, started(25));
    seek(&router, 11.0).await;
    let oracle = state(&router, "oracle-1").await;
    assert_eq!(oracle["recent"][0]["state"]["outcome"]["kind"], "succeeded");
    assert_eq!(oracle["generation"], 803);
    assert_eq!(oracle["deployed"], generation(803));
    assert_eq!(oracle["follow"]["paused"], true);
    assert_eq!(oracle["reboot_required"], false, "it booted that kernel");
    assert_eq!(
        phases(&router, "oracle-1", 25).await,
        ["activating", "verifying"]
    );
    let made = read(&router, "/api/machines/oracle-1/generations").await;
    let made = made["generations"].as_array().unwrap().clone();
    let current: Vec<&Value> = made.iter().filter(|made| made["current"] == true).collect();
    assert_eq!(current.len(), 1);
    assert_eq!(current[0]["number"], 803);
    assert_eq!(made[0]["number"], 804, "the newer one stays");
}

#[tokio::test]
async fn a_preview_a_boot_and_a_test_each_change_what_they_say() {
    let (_, router) = simulated();
    seek(&router, 0.0).await;
    let before = state(&router, "oracle-1").await;
    let mut at = 0.0;
    let mut run = async |order: &str, action: &str, job: u64| {
        let order = place(order, "oracle-1", commit(RUNS), action);
        assert_eq!(outcome(&router, order).await, started(job));
        at += 45.0;
        seek(&router, at).await;
        let after = state(&router, "oracle-1").await;
        let ended = &after["recent"][0];
        assert_eq!(ended["id"], job);
        assert_eq!(ended["state"]["outcome"]["kind"], "succeeded", "{action}");
        (after, phases(&router, "oracle-1", job).await)
    };

    let (built, phases) = run(ORDER, "build", 25).await;
    assert_eq!(phases, ["fetching", "evaluating", "building"]);
    for same in ["generation", "current", "deployed", "pending_boot"] {
        assert_eq!(built[same], before[same], "{same}");
    }
    let changes = read(&router, "/api/machines/oracle-1/jobs/25/diff").await;
    assert!(!changes["changes"].as_array().unwrap().is_empty());

    let (tested, phases) = run(ANOTHER, "test", 26).await;
    assert_eq!(phases.last().unwrap(), "verifying");
    assert_ne!(tested["current"], before["current"]);
    assert_eq!(tested["generation"], before["generation"]);
    assert_eq!(tested["pending_boot"], true, "the next boot goes back");
}

#[tokio::test]
async fn a_boot_waits_for_the_reboot_that_runs_it() {
    let (_, router) = simulated();
    seek(&router, 0.0).await;
    let before = state(&router, "oracle-1").await;
    let order = place(ORDER, "oracle-1", commit(RUNS), "boot");
    assert_eq!(outcome(&router, order).await, started(25));
    seek(&router, 45.0).await;
    let waits = state(&router, "oracle-1").await;
    assert_eq!(
        phases(&router, "oracle-1", 25).await,
        ["fetching", "evaluating", "building", "activating"]
    );
    assert_eq!(waits["generation"], 805);
    assert_eq!(waits["current"], before["current"]);
    assert_eq!(waits["pending_boot"], true);

    let rebooting = outcome(&router, on("reboot", "oracle-1")).await;
    assert_eq!(rebooting["kind"], "rebooting");
    let snapshot = fleet_at(&router).await;
    let link = &machine(&snapshot, "oracle-1")["link"];
    assert_eq!(link["kind"], "unreachable");
    seek(&router, 64.0).await;
    let gone = outcome(&router, on("reboot", "oracle-1")).await;
    assert_eq!(gone["kind"], "unreachable");

    seek(&router, 66.0).await;
    let snapshot = fleet_at(&router).await;
    let oracle = machine(&snapshot, "oracle-1");
    assert_eq!(oracle["link"]["kind"], "connected");
    assert_ne!(oracle["state"]["current"], before["current"]);
    assert_eq!(oracle["state"]["pending_boot"], false);
    assert_eq!(oracle["state"]["reboot_required"], false);
    let deployed = oracle["state"]["deployed"]["rev"].as_str().unwrap();
    assert!(deployed.starts_with(RUNS), "{deployed}");
    let vitals = snapshot["vitals"].as_array().unwrap().iter();
    let mut vitals = vitals.filter(|vitals| vitals["host"] == "oracle-1");
    assert_eq!(vitals.next().unwrap()["booted_at"], START + 65_000);
}

#[tokio::test]
async fn a_machine_reboots_only_while_no_job_changes_it_and_takes_its_job_up_again() {
    let (_, router) = simulated();
    seek(&router, 30.0).await;
    let refused = outcome(&router, on("reboot", "lab")).await;
    assert_eq!(refused["kind"], "refused");
    assert_eq!(
        refused["detail"],
        "a job is activating, reboot after it finishes"
    );

    seek(&router, 5.0).await;
    let rebooting = outcome(&router, on("reboot", "lab")).await;
    assert_eq!(rebooting["kind"], "rebooting");
    seek(&router, 28.0).await;
    let running = &state(&router, "lab").await["running"];
    assert_eq!(
        (&running["id"], &running["attempt"]),
        (&json!(61), &json!(2))
    );
}

#[tokio::test]
async fn a_cancel_does_what_the_job_s_state_allows() {
    let (_, router) = simulated();
    seek(&router, 1.0).await;
    let withdrawn = outcome(&router, cancel("lab", 62)).await;
    assert_eq!(withdrawn, json!({ "kind": "withdrawn", "job": 62 }));
    let lab = state(&router, "lab").await;
    assert!(lab["next"].is_null());
    assert_eq!(lab["recent"][0]["state"]["outcome"]["kind"], "cancelled");

    let stopping = outcome(&router, cancel("lab", 61)).await;
    assert_eq!(stopping, json!({ "kind": "stopping", "job": 61 }));
    seek(&router, 3.0).await;
    let lab = state(&router, "lab").await;
    assert!(lab["running"].is_null());
    assert_eq!(lab["recent"][0]["id"], 61);
    assert_eq!(lab["recent"][0]["state"]["outcome"]["kind"], "cancelled");
    let nothing = json!({ "kind": "nothing" });
    assert_eq!(outcome(&router, cancel("lab", 61)).await, nothing);

    seek(&router, 0.0).await;
    seek(&router, 30.0).await;
    let late = outcome(&router, cancel("lab", 61)).await;
    assert_eq!(late, json!({ "kind": "too_late", "job": 61 }));
}

#[tokio::test]
async fn a_busy_machine_queues_what_it_is_ordered_in_place_of_what_waited() {
    let (_, router) = simulated();
    seek(&router, 0.0).await;
    let order = place(ORDER, "lab", commit(RUNS), "switch");
    let queued = outcome(&router, order).await;
    assert_eq!(queued, json!({ "kind": "queued", "job": 63, "behind": 61 }));
    let lab = state(&router, "lab").await;
    assert_eq!(lab["running"]["id"], 61);
    assert_eq!(lab["next"]["id"], 63);
    let replaced = &lab["recent"][0];
    assert_eq!(replaced["id"], 62);
    let by = json!({ "kind": "superseded", "by": 63 });
    assert_eq!(replaced["state"]["outcome"], by);

    // a build takes the place of no deployment
    let order = place(ANOTHER, "lab", commit(RUNS), "build");
    let queued = outcome(&router, order).await;
    assert_eq!(queued, json!({ "kind": "queued", "job": 64, "behind": 61 }));
    assert_eq!(state(&router, "lab").await["next"]["id"], 63);
    seek(&router, 100.0).await;
    let lab = state(&router, "lab").await;
    let ended: Vec<&Value> = lab["recent"].as_array().unwrap()[..3]
        .iter()
        .map(|job| &job["id"])
        .collect();
    assert_eq!(ended, [64, 63, 61]);
}

#[tokio::test]
async fn a_machine_that_is_behind_catches_up_once_it_looked() {
    let (_, router) = simulated();
    seek(&router, 0.0).await;
    let found = outcome(&router, on("catch_up", "altar")).await;
    assert_eq!(found["kind"], "looked_up");
    assert!(found["rev"].as_str().unwrap().starts_with(RELEASE));
    let job = &state(&router, "altar").await["next"];
    assert_eq!(job["origin"]["kind"], "follow");
    assert_eq!(job["source"]["git_ref"], "deployed");

    // the engine does not try a commit again that failed to build, nor one
    // the machine runs
    for host in ["desktop-nixos", "oracle-1"] {
        let found = outcome(&router, on("catch_up", host)).await;
        assert_eq!(found["kind"], "looked_up");
        assert!(state(&router, host).await["next"].is_null(), "{host}");
    }
}

#[tokio::test]
async fn a_machine_out_of_reach_takes_nothing() {
    let (_, router) = simulated();
    seek(&router, 0.0).await;
    for order in [
        place(ORDER, "laptop-mac", commit(RELEASE), "switch"),
        place(
            ANOTHER,
            "laptop-mac",
            json!({ "kind": "ref", "git_ref": "main" }),
            "switch",
        ),
        cancel("laptop-mac", 36),
        on("catch_up", "laptop-mac"),
        on("reboot", "laptop-mac"),
    ] {
        let answer = outcome(&router, order).await;
        assert_eq!(answer["kind"], "unreachable");
        let detail = answer["detail"].as_str().unwrap();
        assert_eq!(detail, "offline, tailscale last saw it 3h ago");
    }
}

#[tokio::test]
async fn what_cannot_be_done_is_refused_in_the_daemon_s_words() {
    let (_, router) = simulated();
    seek(&router, 0.0).await;
    let gone = json!({ "kind": "ref", "git_ref": "gone" });
    for (order, words) in [
        (
            place("0000000000000001", "altar", commit(RELEASE), "boot"),
            "boot is not available on darwin",
        ),
        (
            place("0000000000000002", "altar", generation(9), "switch"),
            "generation 9 does not exist",
        ),
        (
            place("0000000000000003", "altar", gone, "switch"),
            "cannot resolve gone: fatal: couldn't find remote ref refs/heads/gone",
        ),
    ] {
        let answer = outcome(&router, order).await;
        assert_eq!(answer, json!({ "kind": "refused", "detail": words }));
    }

    // a commit is looked for only once the job runs
    let lost = json!({ "kind": "commit", "rev": "0".repeat(40), "git_ref": null });
    let order = place(ORDER, "altar", lost, "switch");
    assert_eq!(outcome(&router, order).await, started(43));
    seek(&router, 10.0).await;
    let failed = &state(&router, "altar").await["recent"][0]["state"]["outcome"];
    assert_eq!(failed["phase"], "fetching");
    let why = failed["message"].as_str().unwrap();
    assert!(why.starts_with("Cannot find Git revision"), "{why}");
}

#[tokio::test]
async fn an_order_sent_twice_is_one_job() {
    let (fixture, router) = simulated();
    seek(&router, 0.0).await;
    // another serving host, which did not see the first
    let elsewhere = fixture.site(None, ORIGIN, true).unwrap();
    let elsewhere = elsewhere.layer(MockConnectInfo(caller()));
    let order = place(ORDER, "altar", commit(RELEASE), "switch");
    for site in [&router, &router, &elsewhere] {
        assert_eq!(outcome(site, order.clone()).await, started(43));
    }
    let altar = state(&router, "altar").await;
    assert_eq!(altar["next"]["id"], 43);
    assert_eq!(altar["recent"][0]["id"], 42);

    let third = fixture.site(None, ORIGIN, true).unwrap();
    let third = third.layer(MockConnectInfo(caller()));
    let other = place(ORDER, "altar", commit(RUNS), "switch");
    let answer = outcome(&third, other).await;
    assert_eq!(answer["kind"], "refused");
    let detail = answer["detail"].as_str().unwrap();
    assert!(
        detail.ends_with("was a switch of main@2cbe6da, job #43"),
        "{detail}"
    );
}

#[tokio::test]
async fn moving_the_clock_back_or_around_forgets_what_was_ordered() {
    let (_, router) = simulated();
    let period = seek(&router, 5.0).await["period"].as_f64().unwrap();
    let order = place(ORDER, "altar", commit(RELEASE), "switch");
    for (from, to) in [(5.0, 4.0), (6.0, period + 1.0)] {
        seek(&router, from).await;
        assert_eq!(outcome(&router, order.clone()).await, started(43));
        seek(&router, to).await;
        let altar = state(&router, "altar").await;
        assert!(altar["next"].is_null(), "at {to}");
        assert!(altar["running"].is_null(), "at {to}");
        assert_eq!(altar["recent"][0]["id"], 42);
        let page = get(&router, &format!("/api/deployments/{ORDER}"), &[]).await;
        assert_eq!(page.status(), StatusCode::NOT_FOUND);
    }
}

#[tokio::test]
async fn a_page_from_elsewhere_orders_nothing_on_an_open_fleet() {
    let (_, router) = simulated();
    let order = on("reboot", "oracle-1");
    let from = |origin: &'static str| {
        HeaderMap::from_iter([
            (header::HOST, HeaderValue::from_static("127.0.0.1:7979")),
            (header::ORIGIN, HeaderValue::from_static(origin)),
        ])
    };
    let (status, why) = send(&router, &order, from("https://example.com")).await;
    assert_eq!(status, StatusCode::FORBIDDEN, "{why}");
    let (status, answer) = send(&router, &order, from(ORIGIN)).await;
    assert_eq!(status, StatusCode::OK, "{answer}");
}

#[tokio::test]
async fn a_fleet_that_asks_to_sign_in_takes_only_signed_orders() {
    let fixture = Fixture::new(Scenario::Instrument, 0.0);
    let router = fixture.site(None, ORIGIN, false).unwrap();
    let router = router.layer(MockConnectInfo(caller()));
    let hello = read(&router, "/api/hello").await;
    assert_eq!(hello["control"], true);

    let browser = Browser::new();
    let request = signin::request(&browser, ORIGIN, Timestamp::now());
    let (_, answer) = signin::post(&router, &request).await;
    let answer: Value = serde_json::from_str(&answer).unwrap();
    let token = answer["token"].as_str().unwrap();

    let order = place(ORDER, "altar", commit(RELEASE), "switch");
    let (status, _) = send(&router, &order, HeaderMap::new()).await;
    assert_eq!(status, StatusCode::UNAUTHORIZED);
    let to = path(order.to_string().as_bytes());
    let headers = browser.headers(&Method::POST, &to, token, Timestamp::now());
    let (status, answer) = send(&router, &order, headers.clone()).await;
    assert_eq!(status, StatusCode::OK, "{answer}");
    assert_eq!(answer["results"][0]["outcome"], started(43));
    let (status, _) = send(&router, &order, headers).await;
    assert_eq!(status, StatusCode::CONFLICT, "a request is taken once");

    let mut events = Events::signed(&router, &browser, token, "/api/stream").await;
    let snapshot = events.next().await.unwrap().data;
    assert_eq!(machine(&snapshot, "altar")["state"]["next"]["id"], 43);
}
