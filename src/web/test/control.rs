use std::{
    collections::{BTreeSet, HashMap},
    net::SocketAddr,
    sync::{Arc, LazyLock, Mutex, atomic::Ordering},
    time::{Duration, Instant},
};

use axum::{
    Router,
    body::Body,
    extract::connect_info::MockConnectInfo,
    http::{HeaderMap, HeaderValue, Method, Request, StatusCode, header},
};
use p256::ecdsa::Signature;
use serde_json::{Value, json};
use tower::ServiceExt;

use super::{
    session::Browser,
    signin::{ORIGIN, phone, policy, sessions},
    sse::body,
};
use crate::{
    client::{Fleet, Tailnet, Targets},
    common::model::{
        Action, Generation, Hostname, JobId, JobState, JobSummary, Origin, Phase, Source, Timestamp,
    },
    config::{ClientSettings, ControlSettings, Endpoint, FollowSettings, HostEntry, Key},
    testing::{GitFlake, Harness, Served, TOPLEVEL},
    web::{
        control::{self, Control, path},
        orders::Orders,
        session::{PROOF, Proof, Sessions},
        signin::Caller,
        whois::{Peer, Policy, Whois},
    },
};

const PEER: &str = "100.73.0.1:51234";
const REV: &str = "caf4e2b9a1d6c3e8f0b2a4c6d8e0f1a3b5c7d9e1";
const ORDER: &str = "00000000000000ab";

/// machines that share a fleet key, the sessions browsers have with them, and
/// one browser signed in as [phone]
struct Rig {
    key: Key,
    machines: Vec<(Hostname, Endpoint)>,
    sessions: Arc<Sessions>,
    browser: Browser,
    token: String,
}

impl Rig {
    fn new() -> Self {
        let sessions = sessions();
        let browser = Browser::new();
        let token = token(&sessions, &browser, &phone());
        Self {
            key: Key::generate(),
            machines: Vec::new(),
            sessions,
            browser,
            token,
        }
    }

    async fn machine(&mut self, name: &str) -> Served {
        self.join(name, Harness::start(tempfile::tempdir().unwrap()).await)
            .await
    }

    async fn join(&mut self, name: &str, harness: Harness) -> Served {
        let served = Served::keyed(harness, self.key.clone()).await;
        self.reach(name, served.endpoint.clone());
        served
    }

    fn reach(&mut self, name: &str, endpoint: Endpoint) {
        self.machines.push((name.parse().unwrap(), endpoint));
    }

    /// a serving host that finds [phone] on the other end
    fn serving(&self) -> Router {
        self.found(phone())
    }

    /// a serving host that finds `peer` on the other end
    fn found(&self, peer: Peer) -> Router {
        self.site(Whois::Fixed(peer), policy(), &self.key)
    }

    fn site(&self, whois: Whois, policy: Policy, key: &Key) -> Router {
        let mut settings = ClientSettings {
            connect_timeout: Duration::from_millis(500),
            ..ClientSettings::default()
        };
        for (host, endpoint) in &self.machines {
            settings.hosts.insert(
                host.clone(),
                HostEntry {
                    address: Some(endpoint.host.clone()),
                    port: Some(endpoint.port),
                    ..HostEntry::default()
                },
            );
        }
        let names: Vec<String> = settings.hosts.keys().map(ToString::to_string).collect();
        let targets = Targets::select(&names, &settings).unwrap();
        let fleet = Fleet::new(settings, key.clone(), targets).seeing(Tailnet::default());
        Control {
            sessions: self.sessions.clone(),
            whois,
            policy,
            origin: ORIGIN.into(),
            orders: Orders::Live(fleet),
        }
        .router()
        .unwrap()
        .layer(MockConnectInfo(Caller(PEER.parse::<SocketAddr>().unwrap())))
    }

    /// what the browser signs for `body`, now
    fn proven(&self, body: &str) -> HeaderMap {
        self.browser.headers(
            &Method::POST,
            &path(body.as_bytes()),
            &self.token,
            Timestamp::now(),
        )
    }

    /// `order` as the app sends it, answered
    async fn order(&self, router: &Router, order: &Value) -> (StatusCode, Value) {
        let body = order.to_string();
        let headers = self.proven(&body);
        let (status, answer) = send(router, &path(body.as_bytes()), &body, headers).await;
        let answer = serde_json::from_str(&answer).unwrap_or(Value::String(answer));
        (status, answer)
    }

    /// the outcomes of an `order` that is let in, one per machine
    async fn outcomes(&self, router: &Router, order: &Value) -> Vec<Value> {
        let (status, answer) = self.order(router, order).await;
        assert_eq!(status, StatusCode::OK, "{answer}");
        let results = answer["results"].as_array().unwrap();
        results
            .iter()
            .map(|result| result["outcome"].clone())
            .collect()
    }
}

fn token(sessions: &Sessions, browser: &Browser, peer: &Peer) -> String {
    let (login, device) = (peer.login.clone(), peer.device.clone());
    sessions
        .issue(login, device, browser.public(), Timestamp::now())
        .token
}

async fn send(
    router: &Router,
    path: &str,
    order: &str,
    headers: HeaderMap,
) -> (StatusCode, String) {
    let mut request = Request::post(path)
        .body(Body::from(order.to_owned()))
        .unwrap();
    *request.headers_mut() = headers;
    let response = router.clone().oneshot(request).await.unwrap();
    (response.status(), body(response).await)
}

fn deploy(order: &str, hosts: &[&str], source: Value) -> Value {
    json!({ "kind": "deploy", "order": order, "hosts": hosts, "source": source, "action": "switch" })
}

fn commit(rev: &str) -> Value {
    json!({ "kind": "commit", "rev": rev, "git_ref": "main" })
}

fn on_ref(git_ref: &str) -> Value {
    json!({ "kind": "ref", "git_ref": git_ref })
}

fn reboot(host: &str) -> Value {
    json!({ "kind": "reboot", "host": host })
}

fn freeze(host: &str, minutes: u32) -> Value {
    json!({ "kind": "freeze", "host": host, "minutes": minutes, "reason": "benchmarks" })
}

fn started(job: u64) -> Value {
    json!({ "kind": "started", "job": job })
}

async fn jobs(served: &Served) -> Vec<JobSummary> {
    served.client().await.history(50).await.unwrap()
}

async fn rebooted(served: &Served) -> usize {
    // the machine acknowledges first and reboots then
    tokio::time::sleep(Duration::from_millis(100)).await;
    served.harness.reboots.load(Ordering::SeqCst)
}

#[tokio::test]
async fn an_order_needs_the_session_s_own_signature() {
    let mut rig = Rig::new();
    let lab = rig.machine("lab").await;
    let router = rig.serving();
    let order = reboot("lab").to_string();
    let to = path(order.as_bytes());
    let now = Timestamp::now();

    let mut token_alone = rig.proven(&order);
    token_alone.remove(PROOF);
    let thief = Browser::new().headers(&Method::POST, &to, &rig.token, now);
    let for_reading = rig.browser.headers(&Method::GET, &to, &rig.token, now);
    let elsewhere = rig
        .browser
        .headers(&Method::POST, "/auth/session", &rig.token, now);
    let old = Timestamp(now.0 - 121_000);
    let stale = rig.browser.headers(&Method::POST, &to, &rig.token, old);
    let foreign = token(&sessions(), &rig.browser, &phone());
    let unknown_key = rig.browser.headers(&Method::POST, &to, &foreign, now);

    for (case, headers) in [
        ("nothing", HeaderMap::new()),
        ("a stolen token alone", token_alone),
        ("a stolen token signed by a thief", thief),
        ("a proof for a GET", for_reading),
        ("a proof for another path", elsewhere),
        ("an old proof", stale),
        ("a session under another key", unknown_key),
    ] {
        let (status, why) = send(&router, &to, &order, headers).await;
        assert_eq!(status, StatusCode::UNAUTHORIZED, "{case}: {why}");
    }
    assert_eq!(rebooted(&lab).await, 0);

    // the same request, signed by the browser that holds the key
    let (status, why) = send(&router, &to, &order, rig.proven(&order)).await;
    assert_eq!(status, StatusCode::OK, "{why}");
    assert_eq!(rebooted(&lab).await, 1);
    lab.stop();
}

#[tokio::test]
async fn a_proof_is_good_for_the_body_it_names() {
    let mut rig = Rig::new();
    let lab = rig.machine("lab").await;
    let router = rig.serving();
    let harmless = json!({ "kind": "catch_up", "host": "lab" }).to_string();
    let harmful = reboot("lab").to_string();

    // a proof caught on its way, with another body under it
    let named = path(harmless.as_bytes());
    let (status, why) = send(&router, &named, &harmful, rig.proven(&harmless)).await;
    assert_eq!(status, StatusCode::BAD_REQUEST, "{why}");
    let renamed = path(harmful.as_bytes());
    let (status, why) = send(&router, &renamed, &harmful, rig.proven(&harmless)).await;
    assert_eq!(status, StatusCode::UNAUTHORIZED, "{why}");

    // nothing beside the digest slips in either
    let more = format!("{}&host=lab", path(harmful.as_bytes()));
    let headers = rig
        .browser
        .headers(&Method::POST, &more, &rig.token, Timestamp::now());
    let (status, why) = send(&router, &more, &harmful, headers).await;
    assert_eq!(status, StatusCode::BAD_REQUEST, "{why}");
    assert_eq!(rebooted(&lab).await, 0);
    lab.stop();
}

#[tokio::test]
async fn a_request_is_taken_once() {
    let mut rig = Rig::new();
    let lab = rig.machine("lab").await;
    let router = rig.serving();
    let order = reboot("lab").to_string();
    let to = path(order.as_bytes());
    let ts = Timestamp::now();
    let headers = rig.browser.headers(&Method::POST, &to, &rig.token, ts);

    let (status, why) = send(&router, &to, &order, headers.clone()).await;
    assert_eq!(status, StatusCode::OK, "{why}");
    let (status, why) = send(&router, &to, &order, headers.clone()).await;
    assert_eq!(status, StatusCode::CONFLICT, "{why}");

    // anyone can make a second valid signature out of a P-256 signature
    let message = Proof::message(&Method::POST, &to, ts, &rig.token);
    let (r, s) = rig.browser.sign(&message).split_scalars();
    let sig = Signature::from_scalars(r, -*s).unwrap();
    let mut twin = headers.clone();
    let proof = Proof { ts, sig }.to_string();
    assert_ne!(twin[PROOF], proof.as_str());
    twin.insert(PROOF, HeaderValue::from_str(&proof).unwrap());
    let (status, why) = send(&router, &to, &order, twin).await;
    assert_eq!(status, StatusCode::CONFLICT, "{why}");

    // a server that restarted has forgotten what it took, and takes nothing
    // from before
    tokio::time::sleep(Duration::from_millis(5)).await;
    let (status, why) = send(&rig.serving(), &to, &order, headers).await;
    assert_eq!(status, StatusCode::CONFLICT, "{why}");
    assert_eq!(rebooted(&lab).await, 1);

    // asking again is another request
    assert_eq!(
        rig.outcomes(&router, &reboot("lab")).await,
        [json!({ "kind": "rebooting" })]
    );
    assert_eq!(rebooted(&lab).await, 2);
    lab.stop();
}

#[tokio::test]
async fn a_session_orders_only_from_the_device_and_login_it_was_made_on() {
    let mut rig = Rig::new();
    let lab = rig.machine("lab").await;
    let someone_else = Peer {
        login: "another@example.com".into(),
        ..phone()
    };
    let another_device = Peer {
        device: "laptop".into(),
        ..phone()
    };
    for peer in [someone_else, another_device] {
        let (status, why) = rig.order(&rig.found(peer), &reboot("lab")).await;
        assert_eq!(status, StatusCode::FORBIDDEN, "{why}");
    }

    // every tagged node has the same login
    let tagged = |device: &str| Peer {
        login: "tagged-devices".into(),
        device: device.into(),
        tagged: true,
        ..phone()
    };
    rig.token = token(&rig.sessions, &rig.browser, &tagged("kiosk"));
    let (status, why) = rig
        .order(&rig.found(tagged("runner")), &reboot("lab"))
        .await;
    assert_eq!(status, StatusCode::FORBIDDEN, "{why}");
    assert_eq!(rebooted(&lab).await, 0);

    let (status, why) = rig.order(&rig.found(tagged("kiosk")), &reboot("lab")).await;
    assert_eq!(status, StatusCode::OK, "{why}");
    lab.stop();
}

#[tokio::test]
async fn a_session_outlives_its_grant_and_orders_nothing() {
    let mut rig = Rig::new();
    let lab = rig.machine("lab").await;
    let revoked = Peer {
        capabilities: BTreeSet::new(),
        ..phone()
    };
    let tagged = Peer {
        tagged: true,
        ..revoked.clone()
    };
    let listed = Policy {
        logins: vec![phone().login],
        ..policy()
    };
    let nobody = Whois::Tailscale(Mutex::new(HashMap::from([(
        PEER.parse::<SocketAddr>().unwrap().ip(),
        (Instant::now(), None),
    )])));

    for (whois, policy) in [
        (Whois::Fixed(revoked.clone()), policy()),
        (Whois::Fixed(tagged), listed.clone()),
        (nobody, listed.clone()),
    ] {
        let router = rig.site(whois, policy, &rig.key);
        let (status, why) = rig.order(&router, &reboot("lab")).await;
        assert_eq!(status, StatusCode::FORBIDDEN, "{why}");
    }
    assert_eq!(rebooted(&lab).await, 0);

    let router = rig.site(Whois::Fixed(revoked), listed, &rig.key);
    let (status, why) = rig.order(&router, &reboot("lab")).await;
    assert_eq!(status, StatusCode::OK, "{why}");
    lab.stop();
}

#[tokio::test]
async fn only_the_app_s_origin_may_send_orders() {
    let mut rig = Rig::new();
    let lab = rig.machine("lab").await;
    let router = rig.serving();
    let preflight = |origin: &str| {
        Request::builder()
            .method(Method::OPTIONS)
            .uri("/control")
            .header(header::ORIGIN, origin)
            .header(header::ACCESS_CONTROL_REQUEST_METHOD, "POST")
            .header(
                header::ACCESS_CONTROL_REQUEST_HEADERS,
                "authorization,coeus-proof,content-type",
            )
            .header("access-control-request-private-network", "true")
            .body(Body::empty())
            .unwrap()
    };
    // a browser on another origin sees this one named and refuses
    for origin in [ORIGIN, "https://evil.example.com"] {
        let response = router.clone().oneshot(preflight(origin)).await.unwrap();
        let headers = response.headers();
        assert_eq!(headers[header::ACCESS_CONTROL_ALLOW_ORIGIN], ORIGIN);
        assert_eq!(headers[header::ACCESS_CONTROL_ALLOW_METHODS], "POST");
        assert_eq!(headers["access-control-allow-private-network"], "true");
        let allowed = headers[header::ACCESS_CONTROL_ALLOW_HEADERS]
            .to_str()
            .unwrap();
        for name in ["authorization", "coeus-proof", "content-type"] {
            assert!(allowed.contains(name), "{allowed}");
        }
    }

    // a form on another page needs no preflight, and has no session to show
    let mut form = HeaderMap::new();
    form.insert(
        header::ORIGIN,
        HeaderValue::from_static("https://evil.example.com"),
    );
    form.insert(header::CONTENT_TYPE, HeaderValue::from_static("text/plain"));
    let order = reboot("lab").to_string();
    let (status, why) = send(&router, &path(order.as_bytes()), &order, form).await;
    assert_eq!(status, StatusCode::UNAUTHORIZED, "{why}");
    assert_eq!(rebooted(&lab).await, 0);
    lab.stop();
}

#[tokio::test]
async fn an_order_that_makes_no_sense_is_turned_away() {
    let mut rig = Rig::new();
    let lab = rig.machine("lab").await;
    let router = rig.serving();
    let generation = json!({ "kind": "generation", "number": 3 });
    rig.reach("altar", lab.endpoint.clone());
    let both = rig.serving();

    for (router, order) in [
        (&router, reboot("nowhere")),
        (&router, freeze("lab", 0)),
        (&router, deploy(ORDER, &["lab", "nowhere"], commit(REV))),
        (&router, deploy(ORDER, &[], commit(REV))),
        (&router, deploy(ORDER, &["lab", "lab"], commit(REV))),
        (&router, deploy("ab", &["lab"], commit(REV))),
        (&router, deploy(ORDER, &["lab"], commit("caf4e2b"))),
        (&router, deploy(ORDER, &["lab"], on_ref("--upload-pack=x"))),
        (&router, deploy(ORDER, &["lab"], on_ref("main&dir=x"))),
        (&both, deploy(ORDER, &["lab", "altar"], generation)),
        (&router, json!({ "kind": "format", "host": "lab" })),
    ] {
        let (status, why) = rig.order(router, &order).await;
        assert_eq!(status, StatusCode::BAD_REQUEST, "{order}: {why}");
        assert!(!why.as_str().unwrap().is_empty());
    }
    assert!(jobs(&lab).await.is_empty());

    let huge = "x".repeat(100_000);
    let (status, _) = send(&router, &path(huge.as_bytes()), &huge, rig.proven(&huge)).await;
    assert_eq!(status, StatusCode::PAYLOAD_TOO_LARGE);
    lab.stop();
}

#[tokio::test]
async fn an_order_sent_again_is_placed_once() {
    let mut rig = Rig::new();
    let lab = rig.machine("lab").await;
    let altar = rig.machine("altar").await;
    let router = rig.serving();
    let order = deploy(ORDER, &["lab", "altar"], commit(REV));

    let elsewhere = rig.serving();

    // two taps at once, each its own request
    let (first, second) = tokio::join!(
        rig.outcomes(&router, &order),
        rig.outcomes(&elsewhere, &order)
    );
    assert_eq!(first, [started(1), started(1)]);
    assert_eq!(second, first, "through another serving host");
    assert_eq!(rig.outcomes(&router, &order).await, first, "and later");

    for machine in [&lab, &altar] {
        let jobs = jobs(machine).await;
        assert_eq!(jobs.len(), 1);
        assert_eq!(jobs[0].order.to_string(), ORDER);
        assert_eq!(jobs[0].action, Action::Switch);
        assert_eq!(
            jobs[0].origin,
            Origin::User {
                user: phone().login,
                host: phone().device,
            }
        );
    }

    // a waiting job is found waiting
    let next = deploy("00000000000000ac", &["lab"], commit(REV));
    let queued = json!({ "kind": "queued", "job": 2, "behind": 1 });
    for router in [&router, &rig.serving()] {
        assert_eq!(rig.outcomes(router, &next).await[0], queued);
    }

    // the id stands for what it was first used for
    let other = deploy(ORDER, &["lab"], commit(&REV.replace('c', "d")));
    let (status, why) = rig.order(&router, &other).await;
    assert_eq!(status, StatusCode::CONFLICT, "{why}");
    let elsewhere = rig.outcomes(&rig.serving(), &other).await;
    assert_eq!(elsewhere[0]["kind"], "refused", "{elsewhere:?}");
    assert_eq!(jobs(&lab).await.len(), 2);
    lab.stop();
    altar.stop();
}

#[tokio::test]
async fn an_order_is_finished_for_a_browser_that_hung_up() {
    let mut rig = Rig::new();
    let lab = rig.machine("lab").await;
    let router = rig.serving();
    let order = deploy(ORDER, &["lab"], commit(REV));

    let hung_up = tokio::time::timeout(Duration::ZERO, rig.order(&router, &order)).await;
    assert!(hung_up.is_err());
    lab.harness.until(|view| view.running.is_some()).await;
    assert_eq!(rig.outcomes(&router, &order).await, [started(1)]);
    lab.stop();
}

/// a machine at `repo` whose coeusd resolves refs with the nix here
async fn building(rig: &mut Rig, name: &str, repo: &GitFlake) -> Served {
    let follow = FollowSettings {
        git_ref: "deployed".into(),
        interval: Duration::from_secs(15 * 60),
        state_file: None,
    };
    let state = tempfile::tempdir().unwrap();
    let harness = Harness::following(state, repo.url(), follow).await;
    rig.join(name, harness).await
}

#[tokio::test]
async fn a_ref_is_pinned_once_for_every_machine_of_an_order() {
    let repo = GitFlake::init();
    if !repo.resolvable() {
        return;
    }
    let mut rig = Rig::new();
    let lab = building(&mut rig, "lab", &repo).await;
    let altar = building(&mut rig, "altar", &repo).await;
    let router = rig.serving();
    let first = repo.git(&["rev-parse", "HEAD"]);

    let order = |hosts: &[&str]| deploy(ORDER, hosts, on_ref("deployed"));
    assert_eq!(rig.outcomes(&router, &order(&["lab"])).await, [started(1)]);

    // the rest of the order comes after the ref moved, from the host that
    // took the first part and from one that did not
    repo.git(&["commit", "--quiet", "--allow-empty", "-m", "second"]);
    let elsewhere = rig.serving();
    let both = order(&["lab", "altar"]);
    assert_eq!(
        rig.outcomes(&elsewhere, &both).await,
        [started(1), started(1)]
    );
    assert_eq!(rig.outcomes(&router, &both).await, [started(1), started(1)]);

    for machine in [&lab, &altar] {
        let jobs = jobs(machine).await;
        assert_eq!(jobs.len(), 1);
        assert_eq!(
            jobs[0].source,
            Source::Git {
                rev: first.parse().unwrap(),
                git_ref: Some("deployed".into()),
            }
        );
    }

    let gone = deploy("00000000000000ad", &["lab", "altar"], on_ref("gone"));
    for outcome in rig.outcomes(&router, &gone).await {
        assert_eq!(outcome["kind"], "refused", "{outcome}");
        let why = outcome["detail"].as_str().unwrap();
        assert!(why.contains("cannot resolve gone"), "{why}");
    }
    assert_eq!(jobs(&lab).await.len(), 1);
    lab.stop();
    altar.stop();
}

#[tokio::test]
async fn an_order_keeps_its_commit_when_the_first_machine_is_gone() {
    let repo = GitFlake::init();
    if !repo.resolvable() {
        return;
    }
    let mut rig = Rig::new();
    let lab = building(&mut rig, "lab", &repo).await;
    let altar = building(&mut rig, "altar", &repo).await;
    let router = rig.serving();
    let first = repo.git(&["rev-parse", "HEAD"]);
    let order = |hosts: &[&str]| deploy(ORDER, hosts, on_ref("deployed"));
    assert_eq!(rig.outcomes(&router, &order(&["lab"])).await, [started(1)]);

    // only the serving host still knows which commit the order was for
    repo.git(&["commit", "--quiet", "--allow-empty", "-m", "second"]);
    lab.stop();
    assert_eq!(
        rig.outcomes(&router, &order(&["lab", "altar"])).await,
        [started(1), started(1)]
    );
    let Source::Git { rev, .. } = jobs(&altar).await[0].source else {
        panic!("a ref deploys a commit");
    };
    assert_eq!(rev.to_string(), first);
    altar.stop();
}

#[tokio::test]
async fn a_machine_out_of_reach_holds_up_no_other() {
    let mut rig = Rig::new();
    let lab = rig.machine("lab").await;
    // accepts the connection and never says a word
    let silent = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let port = silent.local_addr().unwrap().port();
    rig.reach(
        "altar",
        Endpoint {
            host: "127.0.0.1".into(),
            port,
        },
    );
    let router = rig.serving();
    let order = deploy(ORDER, &["altar", "lab"], commit(REV));

    let asked = Instant::now();
    let outcomes = rig.outcomes(&router, &order).await;
    assert!(asked.elapsed() < Duration::from_secs(5));
    assert_eq!(outcomes[0]["kind"], "unreachable", "{outcomes:?}");
    assert_eq!(outcomes[1], started(1));

    // once it is back, the same order reaches the machine that missed it
    drop(silent);
    rig.machines.pop();
    let altar = rig.machine("altar").await;
    assert_eq!(
        rig.outcomes(&rig.serving(), &order).await,
        [started(1), started(1)]
    );
    assert_eq!(jobs(&lab).await.len(), 1);
    lab.stop();
    altar.stop();
}

#[tokio::test]
async fn a_machine_rolls_back_to_a_generation_it_has() {
    let mut rig = Rig::new();
    let lab = rig.machine("lab").await;
    lab.harness.generations.lock().unwrap().push(Generation {
        number: 3,
        toplevel: TOPLEVEL.parse().unwrap(),
        created_at: Timestamp(0),
        current: false,
        booted: false,
    });
    let router = rig.serving();
    let to = |order, number| {
        deploy(
            order,
            &["lab"],
            json!({ "kind": "generation", "number": number }),
        )
    };

    assert_eq!(rig.outcomes(&router, &to(ORDER, 3)).await, [started(1)]);
    assert_eq!(jobs(&lab).await[0].source, Source::Generation(3));
    assert_eq!(
        rig.outcomes(&router, &to("00000000000000ac", 9)).await,
        [json!({ "kind": "refused", "detail": "generation 9 does not exist" })]
    );
    lab.stop();
}

#[tokio::test]
async fn a_job_is_cancelled_until_it_activates() {
    let mut rig = Rig::new();
    let lab = rig.machine("lab").await;
    let router = rig.serving();
    let cancel = |job: u64| json!({ "kind": "cancel", "host": "lab", "job": job });
    let place = |order| deploy(order, &["lab"], commit(REV));

    rig.outcomes(&router, &place("0000000000000001")).await;
    rig.outcomes(&router, &place("0000000000000002")).await;
    let building = |job| {
        move |view: &crate::common::model::MachineView| {
            view.running.as_ref().is_some_and(|running| {
                running.summary.id == JobId(job)
                    && running.summary.state.phase() == Some(Phase::Building)
            })
        }
    };
    lab.harness.until(building(1)).await;

    let queued = rig.outcomes(&router, &cancel(2)).await;
    assert_eq!(queued, [json!({ "kind": "withdrawn", "job": 2 })]);
    let running = rig.outcomes(&router, &cancel(1)).await;
    assert_eq!(running, [json!({ "kind": "stopping", "job": 1 })]);
    lab.harness.release.notify_one();
    lab.harness.until(|view| view.running.is_none()).await;
    let finished = rig.outcomes(&router, &cancel(1)).await;
    assert_eq!(finished, [json!({ "kind": "nothing" })]);

    *lab.harness.phase.lock().unwrap() = Phase::Activating;
    rig.outcomes(&router, &place("0000000000000003")).await;
    lab.harness
        .until(|view| {
            view.running.as_ref().is_some_and(|running| {
                running.summary.state
                    == JobState::Running {
                        phase: Phase::Activating,
                    }
            })
        })
        .await;
    let activating = rig.outcomes(&router, &cancel(3)).await;
    assert_eq!(activating, [json!({ "kind": "too_late", "job": 3 })]);

    // nor does the machine reboot under it
    let rebooting = rig.outcomes(&router, &reboot("lab")).await;
    assert_eq!(rebooting[0]["kind"], "refused", "{rebooting:?}");
    assert_eq!(rebooted(&lab).await, 0);
    lab.stop();
}

#[tokio::test]
async fn a_frozen_machine_takes_nothing_until_it_is_thawed() {
    let mut rig = Rig::new();
    let harness = Harness::versioned(tempfile::tempdir().unwrap(), "0.24.0").await;
    let lab = rig.join("lab", harness).await;
    let router = rig.serving();
    let place = deploy(ORDER, &["lab"], commit(REV));

    let outcomes = rig.outcomes(&router, &freeze("lab", 240)).await;
    let view = lab.harness.until(|view| view.frozen.is_some()).await;
    let frozen = view.frozen.unwrap();
    assert_eq!(
        outcomes,
        [json!({ "kind": "frozen", "until": frozen.until })]
    );
    let Peer { login, device, .. } = phone();
    let by = Origin::User {
        user: login,
        host: device,
    };
    assert_eq!(frozen.by, by);
    assert_eq!(frozen.reason.as_deref(), Some("benchmarks"));
    let lasts = frozen.since.until(frozen.until);
    assert_eq!(lasts, Duration::from_secs(4 * 60 * 60));

    for order in [&place, &reboot("lab"), &freeze("lab", 5)] {
        let outcomes = rig.outcomes(&router, order).await;
        assert_eq!(outcomes[0]["kind"], "refused", "{order}: {outcomes:?}");
        let detail = outcomes[0]["detail"].as_str().unwrap();
        assert!(detail.starts_with("frozen for another "), "{detail}");
        assert!(detail.ends_with(": benchmarks"), "{detail}");
    }
    assert_eq!(jobs(&lab).await, []);
    assert_eq!(rebooted(&lab).await, 0);

    // thawing a machine that is not frozen leaves it as it should be
    let thaw = json!({ "kind": "thaw", "host": "lab" });
    for _ in 0..2 {
        let outcomes = rig.outcomes(&router, &thaw).await;
        assert_eq!(outcomes, [json!({ "kind": "thawed" })]);
    }
    assert_eq!(rig.outcomes(&router, &place).await, [started(1)]);
    lab.stop();
}

#[tokio::test]
async fn a_machine_too_old_to_freeze_says_which_coeus_it_runs() {
    let mut rig = Rig::new();
    let harness = Harness::versioned(tempfile::tempdir().unwrap(), "0.23.5").await;
    let lab = rig.join("lab", harness).await;
    assert_eq!(
        rig.outcomes(&rig.serving(), &freeze("lab", 60)).await,
        [json!({
            "kind": "refused",
            "detail": "it runs coeus 0.23.5, which cannot be frozen"
        })]
    );
    lab.stop();
}

#[tokio::test]
async fn a_machine_looks_up_the_ref_it_follows() {
    let mut rig = Rig::new();
    let lab = rig.machine("lab").await;
    let catch_up = |host: &str| json!({ "kind": "catch_up", "host": host });
    assert_eq!(
        rig.outcomes(&rig.serving(), &catch_up("lab")).await,
        [json!({ "kind": "refused", "detail": "this machine follows no ref" })]
    );
    lab.stop();

    let repo = GitFlake::init();
    if !repo.resolvable() {
        return;
    }
    let altar = building(&mut rig, "altar", &repo).await;
    let head = repo.git(&["rev-parse", "HEAD"]);
    assert_eq!(
        rig.outcomes(&rig.serving(), &catch_up("altar")).await,
        [json!({ "kind": "looked_up", "rev": head })]
    );
    altar.stop();
}

#[tokio::test]
async fn a_read_only_key_takes_no_orders() {
    let lab = Served::start().await;
    let client = ClientSettings::default();
    let file = tempfile::NamedTempFile::new().unwrap();
    let settings = ControlSettings {
        key_file: file.path().to_owned(),
    };
    let holding = |key: &Key| std::fs::write(file.path(), key.to_hex()).unwrap();
    let refused = |answer: eyre::Result<Key>| {
        let error = answer.unwrap_err().to_string();
        assert!(error.contains("holds a read-only key"), "{error}");
    };

    // the key the site watches with, known without asking anyone
    holding(&lab.read_key);
    let nowhere = Endpoint {
        host: "127.0.0.1".into(),
        port: 1,
    };
    refused(control::key(&settings, &lab.read_key, &client, &nowhere).await);
    // a read-only key the site does not know as one, as the daemon says
    let watching = Key::generate();
    refused(control::key(&settings, &watching, &client, &lab.endpoint).await);

    holding(&lab.key);
    let key = control::key(&settings, &lab.read_key, &client, &lab.endpoint).await;
    assert_eq!(key.unwrap(), lab.key);
    assert!(jobs(&lab).await.is_empty());
    // a coeusd that is down does not keep the site from starting
    let key = control::key(&settings, &lab.read_key, &client, &nowhere).await;
    assert_eq!(key.unwrap(), lab.key);

    // and one that slips through is refused by every machine
    let mut rig = Rig::new();
    rig.reach("lab", lab.endpoint.clone());
    let router = rig.site(Whois::Fixed(phone()), policy(), &lab.read_key);
    let outcomes = rig
        .outcomes(&router, &deploy(ORDER, &["lab"], commit(REV)))
        .await;
    assert_eq!(
        outcomes,
        [json!({ "kind": "refused", "detail": "this key may only read" })]
    );
    assert!(jobs(&lab).await.is_empty());
    lab.stop();
}

/// everything `web::control` logged in this process
static LOGGED: LazyLock<Mutex<Vec<String>>> = LazyLock::new(Mutex::default);

struct Recorder;

impl log::Log for Recorder {
    fn enabled(&self, metadata: &log::Metadata<'_>) -> bool {
        metadata.target().ends_with("web::control")
    }

    fn log(&self, record: &log::Record<'_>) {
        if self.enabled(record.metadata()) {
            LOGGED.lock().unwrap().push(record.args().to_string());
        }
    }

    fn flush(&self) {}
}

#[tokio::test]
async fn every_order_and_every_refusal_is_logged() {
    log::set_logger(&Recorder).unwrap();
    log::set_max_level(log::LevelFilter::Info);
    let mut rig = Rig::new();
    let lab = rig.machine("lab").await;
    // no other test calls from this device
    let tablet = Peer {
        device: "tablet".into(),
        ..phone()
    };
    let (status, _) = rig.order(&rig.found(tablet.clone()), &reboot("lab")).await;
    assert_eq!(status, StatusCode::FORBIDDEN);
    rig.token = token(&rig.sessions, &rig.browser, &tablet);
    let router = rig.found(tablet);
    rig.outcomes(&router, &deploy(ORDER, &["lab"], commit(REV)))
        .await;
    let forged = deploy(ORDER, &["lab"], on_ref("x\nroot on lab ordered"));
    rig.order(&router, &forged).await;

    let logged = LOGGED.lock().unwrap();
    let ours: Vec<&String> = logged
        .iter()
        .filter(|line| line.contains("someone@example.com on tablet"))
        .collect();
    assert_eq!(ours.len(), 3, "{ours:?}");
    assert!(ours[0].starts_with("refused someone@example.com on tablet a reboot of lab: "));
    assert_eq!(
        *ours[1],
        format!(
            "someone@example.com on tablet ordered a switch of main@caf4e2b on lab \
             (order {ORDER}): lab Started {{ job: 1 }}"
        )
    );
    assert!(ours[2].starts_with("refused someone@example.com on tablet something unreadable: "));
    assert!(!ours[2].contains('\n'), "{:?}", ours[2]);
    lab.stop();
}
