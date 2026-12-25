//! the pages of the fleet's past, asked of the site

use axum::http::StatusCode;
use serde_json::Value;

use super::{
    NOW, ORDERED, RELEASE, SHA, git, host, job, machine, release,
    sse::{body, get, site, view, viewer},
    succeeded,
};
use crate::{
    common::model::JobSummary,
    web::{
        fleet::Input,
        site::{Access, Site},
        view::CommitView,
    },
};

const MINUTE: i64 = 60_000;

/// what a path of the site answers
async fn read(site: &Site, path: &str) -> Value {
    let response = get(&site.router, path, &[]).await;
    assert_eq!(response.status(), StatusCode::OK, "{path}");
    serde_json::from_str(&body(response).await).unwrap()
}

/// each of a list's items, named by `field`
fn named<'a>(list: &'a Value, field: &str) -> Vec<&'a Value> {
    let items = list.as_array().unwrap();
    items.iter().map(|item| &item[field]).collect()
}

/// lab, which finished sixty jobs, an order each and a minute apart, and
/// altar, which joined it in the last. jobs 1 to 59 deployed the commit
/// before the release
async fn remembered() -> Site {
    let site = site(&["lab", "altar"], Access::Open(viewer()));
    let commit = |rev: &str, at: i64| CommitView {
        rev: rev.into(),
        subject: format!("commit {}", &rev[..7]),
        author: "Gustavo".into(),
        committed_at: crate::common::model::Timestamp(ORDERED.0 + at),
    };
    let ran = |id: u64| JobSummary {
        source: git(SHA, "main"),
        ..job(id, id, id as i64 * MINUTE, succeeded())
    };
    let last = |id: u64| release(id, 60, 60 * MINUTE, succeeded());
    let history: Vec<JobSummary> = std::iter::once(last(60))
        .chain((1..60).rev().map(ran))
        .collect();

    view(&site.inputs, NOW.0, machine("lab", history[..8].to_vec())).await;
    view(&site.inputs, NOW.0, machine("altar", vec![last(3)])).await;
    let (settled, told) = tokio::sync::oneshot::channel();
    for input in [
        Input::History {
            host: host("lab"),
            jobs: history,
        },
        Input::Commits(vec![commit(RELEASE, 59), commit(SHA, 0)]),
        Input::Settled(settled),
    ] {
        site.inputs.send(input).await.unwrap();
    }
    told.await.unwrap();
    site
}

#[tokio::test]
async fn the_deployments_before_a_moment_are_one_page() {
    let site = remembered().await;

    let first = read(&site, "/api/deployments?limit=2").await;
    assert_eq!(first["more"], true);
    assert_eq!(
        named(&first["deployments"], "order"),
        ["000000000000003c", "000000000000003b"]
    );
    let rows = &first["deployments"][0]["rows"];
    assert_eq!(named(rows, "host"), ["lab", "altar"]);
    assert_eq!(named(&first["commits"], "rev"), [RELEASE, SHA]);

    let before = &first["deployments"][1]["ordered_at"];
    let next = format!("/api/deployments?limit=50&before={before}");
    let next = read(&site, &next).await;
    let orders = named(&next["deployments"], "order");
    assert_eq!(orders.len(), 50);
    assert_eq!(orders[0], "000000000000003a");
    assert_eq!(next["more"], true);
    assert_eq!(named(&next["commits"], "rev"), [SHA]);

    let before = &next["deployments"][49]["ordered_at"];
    let last = format!("/api/deployments?limit=50&before={before}");
    let last = read(&site, &last).await;
    assert_eq!(last["deployments"].as_array().unwrap().len(), 8);
    assert_eq!(last["more"], false);
}

#[tokio::test]
async fn a_page_holds_twenty_unless_asked_for_up_to_fifty() {
    let site = remembered().await;
    for (query, held) in [("", 20), ("?limit=500", 50), ("?limit=0", 1)] {
        let deployments = read(&site, &format!("/api/deployments{query}")).await;
        assert_eq!(deployments["deployments"].as_array().unwrap().len(), held);
        let jobs = read(&site, &format!("/api/machines/lab/jobs{query}")).await;
        assert_eq!(jobs["jobs"].as_array().unwrap().len(), held, "{query}");
    }
}

#[tokio::test]
async fn a_deployment_is_found_by_its_order_however_old() {
    let site = remembered().await;

    let detail = read(&site, "/api/deployments/0000000000000001").await;
    assert_eq!(detail["deployment"]["order"], "0000000000000001");
    assert_eq!(detail["deployment"]["rows"][0]["job"]["id"], 1);
    assert_eq!(named(&detail["commits"], "rev"), [SHA]);
    // no machine answers, so what they changed stays unknown
    assert_eq!(detail["changes"], serde_json::json!([]));

    let newest = read(&site, "/api/deployments/000000000000003c").await;
    assert_eq!(
        newest["deployment"]["commits"],
        serde_json::json!([RELEASE])
    );

    for path in ["/api/deployments/00000000000000ff", "/api/deployments/lab"] {
        let response = get(&site.router, path, &[]).await;
        assert_eq!(response.status(), StatusCode::NOT_FOUND, "{path}");
    }
}

#[tokio::test]
async fn a_machine_s_older_jobs_are_one_page() {
    let site = remembered().await;

    let first = read(&site, "/api/machines/lab/jobs?limit=3").await;
    assert_eq!(named(&first["jobs"], "id"), [60, 59, 58]);
    assert_eq!(first["more"], true);
    let rest = read(&site, "/api/machines/lab/jobs?before=4&limit=3").await;
    assert_eq!(named(&rest["jobs"], "id"), [3, 2, 1]);
    assert_eq!(rest["more"], false);

    let response = get(&site.router, "/api/machines/nowhere/jobs", &[]).await;
    assert_eq!(response.status(), StatusCode::NOT_FOUND);
}

#[tokio::test]
async fn a_machine_out_of_reach_cannot_tell_its_generations() {
    let site = remembered().await;
    let response = get(&site.router, "/api/machines/lab/generations", &[]).await;
    assert_eq!(response.status(), StatusCode::BAD_GATEWAY);
    assert!(!body(response).await.is_empty());

    let response = get(&site.router, "/api/machines/nowhere/generations", &[]).await;
    assert_eq!(response.status(), StatusCode::NOT_FOUND);
}
