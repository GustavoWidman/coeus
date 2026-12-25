use std::{sync::Arc, time::Duration};

use tokio::{
    sync::{mpsc, watch},
    time::timeout,
};

use super::{following, host, machine};
use crate::{
    client::{Fleet, FleetEvent, Link, Tailnet, Targets},
    common::model::Timestamp,
    config::{ClientSettings, HostEntry},
    testing::{GitFlake, Harness, Served, VITALS},
    web::{
        fleet::{Aggregator, FleetState, Input},
        jobs::Jobs,
        observe::{self, Audience},
        source::Source,
        view::{CommitView, VitalsView},
    },
};

/// the fleet of machine `lab` alone, as a site that watches it reaches it
fn fleet(lab: &Served) -> Fleet {
    let mut settings = ClientSettings::default();
    settings.hosts.insert(
        host("lab"),
        HostEntry {
            address: Some(lab.endpoint.host.clone()),
            port: Some(lab.endpoint.port),
            tags: Vec::new(),
        },
    );
    let targets = Targets::select(&["@all".to_owned()], &settings).unwrap();
    Fleet::new(settings, lab.read_key.clone(), targets).seeing(Tailnet::default())
}

/// the state of a fleet whose lab is connected and follows `rev`
fn state(fleet: &Fleet, rev: &str) -> watch::Receiver<Arc<FleetState>> {
    let jobs = Jobs::new(Source::Live(fleet.clone()));
    let mut aggregator = Aggregator::new(&[host("lab")], jobs);
    let events = [
        FleetEvent::Link {
            host: host("lab"),
            link: Link::Connected,
        },
        FleetEvent::View {
            host: host("lab"),
            view: Box::new(following(machine("lab", Vec::new()), "deployed", rev)),
        },
    ];
    for event in events {
        let at = Timestamp(0);
        aggregator.apply(Input::Fleet { at, event });
    }
    watch::channel(Arc::new(aggregator.state().clone())).1
}

const HEAD: &str = "caf4e2b9a1d6c3e8f0b2a4c6d8e0f1a3b5c7d9e1";
const SOON: Duration = Duration::from_secs(5);

async fn versioned(version: &str) -> Served {
    Served::serve(Harness::versioned(tempfile::tempdir().unwrap(), version).await).await
}

#[tokio::test]
async fn a_machine_tells_its_vitals_while_a_browser_watches() {
    let lab = versioned("0.23.0").await;
    let fleet = fleet(&lab);
    let audience = Audience::default();
    let (inputs, mut told) = mpsc::channel(8);
    let state = state(&fleet, HEAD);
    tokio::spawn(observe::vitals(fleet, state, audience.clone(), inputs));

    let unwatched = timeout(Duration::from_millis(300), told.recv()).await;
    assert!(unwatched.is_err(), "nobody watches");

    let _seat = audience.join();
    let Some(Input::Together(inputs)) = timeout(SOON, told.recv()).await.unwrap() else {
        panic!("vitals come together");
    };
    let [Input::Vitals(vitals)] = &inputs[..] else {
        panic!("one machine tells them once");
    };
    assert_eq!(*vitals, VitalsView::new(host("lab"), &VITALS));
    lab.stop();
}

#[tokio::test]
async fn the_commits_behind_a_revision_are_looked_up_once() {
    let repo = GitFlake::init();
    repo.git(&["commit", "--quiet", "--allow-empty", "-m", "second"]);
    let harness = Harness::versioned(tempfile::tempdir().unwrap(), "0.23.0").await;
    std::fs::create_dir(harness.clones()).unwrap();
    let clone = harness.clones().join("repo");
    repo.git(&["clone", "--quiet", "--bare", ".", clone.to_str().unwrap()]);
    let lab = Served::serve(harness).await;

    let fleet = fleet(&lab);
    let (inputs, mut told) = mpsc::channel(8);
    let state = state(&fleet, &repo.git(&["rev-parse", "HEAD"]));
    tokio::spawn(observe::commits(fleet, state, inputs));

    let Some(Input::Commits(commits)) = timeout(SOON, told.recv()).await.unwrap() else {
        panic!("the commits come first");
    };
    let subjects: Vec<&str> = commits.iter().map(|commit| &*commit.subject).collect();
    assert_eq!(subjects, ["second", "first"]);
    // the state is gone, so whoever looks for more stops
    assert!(timeout(SOON, told.recv()).await.unwrap().is_none());
    lab.stop();
}

#[tokio::test]
async fn an_older_daemon_tells_neither() {
    let lab = versioned("0.22.2").await;
    let fleet = fleet(&lab);
    let audience = Audience::default();
    let _seat = audience.join();
    let (inputs, mut told) = mpsc::channel(8);
    let state = state(&fleet, HEAD);
    tokio::spawn(observe::vitals(
        fleet.clone(),
        state.clone(),
        audience.clone(),
        inputs.clone(),
    ));
    tokio::spawn(observe::commits(fleet, state, inputs));

    let told = timeout(Duration::from_millis(500), told.recv()).await;
    assert!(told.is_err(), "it was not asked");
    assert!(lab.reader().await.view().await.is_ok());
    lab.stop();
}

fn commits(listed: &[(&str, i64)]) -> Vec<CommitView> {
    listed
        .iter()
        .map(|(rev, at)| CommitView {
            rev: (*rev).to_owned(),
            subject: String::new(),
            author: String::new(),
            committed_at: Timestamp(*at),
        })
        .collect()
}

fn merged(known: &[(&str, i64)], found: &[(&str, i64)]) -> String {
    let merged = observe::merge(commits(known), commits(found));
    merged.iter().map(|commit| &*commit.rev).collect()
}

#[test]
fn commits_found_later_take_their_place_among_the_known() {
    assert_eq!(merged(&[], &[("b", 2), ("a", 1)]), "ba");
    let known = [("d", 4), ("b", 2), ("a", 1)];
    assert_eq!(merged(&known, &[("e", 5), ("d", 4), ("b", 2)]), "edba");
    assert_eq!(merged(&known, &[("c", 3), ("b", 2)]), "dcba");
}

#[test]
fn commits_made_at_one_moment_keep_the_order_git_gave_them() {
    let known = [("c", 5), ("b", 5), ("a", 1)];
    assert_eq!(merged(&known, &[("f", 9), ("e", 9), ("c", 5)]), "fecba");
    assert_eq!(merged(&[("f", 9), ("e", 9)], &known), "fecba");
}
