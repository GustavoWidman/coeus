//! orders from the app: deployments, cancels, catch-ups, rollbacks, reboots
//! and freezes, at `POST /control` of the sign-in site and nowhere else, so
//! nothing that comes through cloudflared can place one, whatever it carries.
//!
//! one door, [Desk::admit], decides who gets in, and nothing behind it asks
//! again. it takes a caller the tailnet policy still grants access, who sent
//! exactly this body, signed by a session that same login made on that same
//! device, for the first time. what each check stops:
//!
//! - a stolen token: the session's key signs every request, and never leaves
//!   the browser that made it.
//! - a request caught on its way: what is signed names the body, and is taken
//!   once. this host forgets what it took when it restarts, so it takes
//!   nothing signed before it started. a clock that runs ahead signs for
//!   later, so what such a device sent just before a restart is taken again,
//!   from that device alone.
//! - a page on another origin: it holds no session key, and CORS lets it
//!   neither send the headers nor read the answer.
//! - another tailnet user, a tagged node, a session signed with a leaked
//!   session key: WireGuard and the tailnet policy say who calls, whatever
//!   the session claims. tagged nodes share one login, so the device counts.
//!
//! a simulated fleet that anyone may read takes orders from anyone too, at a
//! door of its own ([open]) that no real machine can be behind.
//!
//! an order that comes twice, from a second tap or through another serving
//! host, is placed once: machines know the ids of the orders they took, and
//! an order for a ref keeps the commit it was first pinned to ([Ledger]).

use std::{
    collections::{HashMap, VecDeque},
    fmt,
    sync::{Arc, Mutex},
    time::Duration,
};

use axum::{
    Json, Router,
    body::Bytes,
    extract::{ConnectInfo, DefaultBodyLimit, State},
    http::{HeaderMap, HeaderName, Method, StatusCode, Uri, header},
    response::{IntoResponse, Response},
    routing::post,
};
use base64::{Engine, prelude::BASE64_URL_SAFE_NO_PAD as B64};
use eyre::{Result, bail, eyre};
use futures_util::future::join_all;
use log::{error, info, warn};
use sha2::{Digest, Sha256};
use tokio::time::timeout;

use super::{
    fixture::Fixture,
    orders::Orders,
    session::{PROOF, Proven, Refused, Sessions, WINDOW},
    signin::{Caller, cors, recognize},
    view::{
        ControlAction, ControlOutcome, ControlReply, ControlRequest, ControlResult, ControlSource,
    },
    whois::{Peer, Policy, Whois},
};
use crate::{
    client::{CoeusClient, Declined},
    common::model::{
        Action, CommitSha, Hostname, JobId, JobSelector, NixOptions, Order, OrderId, Origin,
        Source, Timestamp, valid_ref,
    },
    config::{ClientSettings, ControlSettings, Endpoint, Key},
    ui::format,
};

/// larger than any order, and small enough to read before knowing who sends it
const BODY: usize = 64 * 1024;

pub struct Control {
    pub sessions: Arc<Sessions>,
    pub whois: Whois,
    pub policy: Policy,
    /// the origin the web app is served from, the only one let in
    pub origin: String,
    pub orders: Orders,
}

impl Control {
    /// the one route orders come in by, for the sign-in site
    pub fn router(self) -> Result<Router> {
        let cors = cors(&self.origin)?
            .allow_methods([Method::POST])
            .allow_headers([
                header::CONTENT_TYPE,
                header::AUTHORIZATION,
                HeaderName::from_static(PROOF),
            ]);
        let door = Door::Signed(Signed {
            sessions: self.sessions,
            whois: self.whois,
            policy: self.policy,
            taken: Taken::default(),
            since: Timestamp::now(),
        });
        Ok(route(door, self.orders).layer(cors))
    }
}

/// the same route over a simulated fleet, which takes orders from anyone, as
/// `visitor`, without a session. it asks for the fixture itself, so that what
/// an open door leads to is never a real machine
pub fn open(fixture: Arc<Fixture>, visitor: Peer) -> Router {
    route(Door::Open(visitor), Orders::Fixture(fixture))
}

fn route(door: Door, orders: Orders) -> Router {
    let desk = Desk {
        door,
        orders,
        ledger: Ledger::default(),
    };
    Router::new()
        .route("/control", post(order))
        .layer(DefaultBodyLimit::max(BODY))
        .with_state(Arc::new(desk))
}

/// the fleet key orders go out with. a key that may only watch is refused,
/// whether it is `watching`, the one the site reads the fleet with, or this
/// machine's own `daemon` says so. a daemon that cannot be asked proves
/// nothing, and the machines refuse such a key's orders themselves
pub async fn key(
    settings: &ControlSettings,
    watching: &Key,
    client: &ClientSettings,
    daemon: &Endpoint,
) -> Result<Key> {
    let path = settings.key_file.display();
    let key = Key::read(&settings.key_file)?;
    let read_only = || eyre!("{path} holds a read-only key, which cannot place orders");
    if key == *watching {
        return Err(read_only());
    }

    let asked = async {
        let mut coeusd = CoeusClient::connect(client, daemon, &key).await?;
        // no machine ever numbers a job this high, so there is nothing to
        // cancel, and only a key that may order gets to hear it
        let nothing = coeusd.cancel(JobSelector::Id(JobId(u64::MAX)));
        timeout(Duration::from_secs(5), nothing)
            .await
            .map_err(|_| eyre!("no answer within 5s"))?
    };
    match asked.await {
        Ok(_) => info!("taking orders with the key in {path}"),
        Err(error) if error.is::<Declined>() => return Err(read_only()),
        Err(error) => warn!("cannot tell yet whether the key in {path} may place orders: {error}"),
    }
    Ok(key)
}

/// the path a browser signs to send `body`
pub fn path(body: &[u8]) -> String {
    format!("/control?body={}", B64.encode(Sha256::digest(body)))
}

struct Desk {
    door: Door,
    orders: Orders,
    ledger: Ledger,
}

/// who gets in
enum Door {
    /// a browser signed in on the tailnet
    Signed(Signed),
    /// everyone, as this one, from the page the door is on: only [open]
    /// makes one
    Open(Peer),
}

struct Signed {
    sessions: Arc<Sessions>,
    whois: Whois,
    policy: Policy,
    taken: Taken,
    /// when this process began to remember what it took
    since: Timestamp,
}

/// why a request is turned away, and who sent it if tailscale could tell
struct Refusal {
    status: StatusCode,
    why: &'static str,
    who: Option<Peer>,
}

async fn order(
    State(desk): State<Arc<Desk>>,
    ConnectInfo(caller): ConnectInfo<Caller>,
    uri: Uri,
    headers: HeaderMap,
    body: Bytes,
) -> Response {
    // read before anyone is let in, only so that a refusal can say what was
    // asked
    let asked = Asked::read(&body, &desk.orders.hosts());
    let what = asked
        .as_ref()
        .map_or_else(|_| "something unreadable".to_owned(), Asked::to_string);

    let peer = match desk.admit(caller, &uri, &headers, &body).await {
        Ok(peer) => peer,
        Err(Refusal { status, why, who }) => {
            let who = who.map_or_else(
                || caller.0.ip().to_canonical().to_string(),
                |peer| format!("{} on {}", peer.login, peer.device),
            );
            warn!("refused {who} {what}: {why}");
            return (status, why).into_response();
        }
    };
    let asked = match asked {
        Ok(asked) => asked,
        Err(why) => {
            warn!("refused {} on {} {what}: {why:?}", peer.login, peer.device);
            return (StatusCode::BAD_REQUEST, why).into_response();
        }
    };

    // on its own task, since a browser that hangs up halfway must not leave
    // half of the machines ordered
    let work = tokio::spawn(async move {
        let answer = desk.carry_out(&asked, &peer).await;
        let (login, device) = (&peer.login, &peer.device);
        match &answer {
            Ok(results) => {
                let results: Vec<String> = results
                    .iter()
                    .map(|result| format!("{} {:?}", result.host, result.outcome))
                    .collect();
                info!("{login} on {device} ordered {what}: {}", results.join(", "));
            }
            Err(why) => warn!("refused {login} on {device} {what}: {why}"),
        }
        answer
    });
    match work.await {
        Ok(Ok(results)) => Json(ControlReply { results }).into_response(),
        Ok(Err(why)) => (StatusCode::CONFLICT, why).into_response(),
        Err(panic) => {
            error!("an order was cut short: {panic}");
            StatusCode::INTERNAL_SERVER_ERROR.into_response()
        }
    }
}

impl Desk {
    /// the door: who sent this request, if it may be carried out
    async fn admit(
        &self,
        caller: Caller,
        uri: &Uri,
        headers: &HeaderMap,
        body: &[u8],
    ) -> Result<Peer, Refusal> {
        match &self.door {
            Door::Signed(signed) => signed.admit(caller, uri, headers, body).await,
            Door::Open(visitor) if at_home(headers) => Ok(visitor.clone()),
            Door::Open(_) => Err(Refusal {
                status: StatusCode::FORBIDDEN,
                why: "a page from elsewhere may not order anything here",
                who: None,
            }),
        }
    }

    async fn carry_out(&self, asked: &Asked, peer: &Peer) -> Result<Vec<ControlResult>, String> {
        let orders = &self.orders;
        let origin = Origin::User {
            user: peer.login.clone(),
            host: peer.device.clone(),
        };
        let (host, outcome) = match asked {
            Asked::Deploy(deploy) => return self.deploy(deploy, origin).await,
            Asked::Cancel { host, job } => (host, orders.cancel(host, *job).await),
            Asked::CatchUp { host } => (host, orders.catch_up(host).await),
            Asked::Reboot { host } => (host, orders.reboot(host).await),
            Asked::Freeze {
                host,
                lasts,
                reason,
            } => {
                let frozen = orders.freeze(host, origin, reason.clone(), *lasts);
                (host, frozen.await)
            }
            Asked::Thaw { host } => (host, orders.thaw(host).await),
        };
        Ok(vec![ControlResult {
            host: host.clone(),
            outcome,
        }])
    }

    /// orders every machine at once, all of them the same source
    async fn deploy(&self, deploy: &Deploy, origin: Origin) -> Result<Vec<ControlResult>, String> {
        let entry = self
            .ledger
            .entry(deploy, self.orders.era())
            .ok_or_else(|| format!("order {} was for something else", deploy.id))?;
        // a second try waits here for the first, and finds what it did
        let mut progress = entry.progress.lock().await;

        let source = match progress.source.clone() {
            Some(source) => source,
            None => match self.source(deploy).await {
                Ok(source) => progress.source.insert(source).clone(),
                Err(results) => return Ok(results),
            },
        };
        let order = Order {
            id: deploy.id,
            source,
            action: deploy.action,
            options: NixOptions::default(),
            origin,
            now: false,
        };

        let jobs = &progress.jobs;
        let results = join_all(deploy.hosts.iter().map(|host| async {
            let outcome = match jobs.get(host) {
                Some(outcome) => outcome.clone(),
                None => self.orders.place(host, order.clone()).await,
            };
            ControlResult {
                host: host.clone(),
                outcome,
            }
        }))
        .await;

        progress.jobs.extend(
            results
                .iter()
                .filter(|result| {
                    matches!(
                        result.outcome,
                        ControlOutcome::Started { .. } | ControlOutcome::Queued { .. }
                    )
                })
                .map(|result| (result.host.clone(), result.outcome.clone())),
        );
        Ok(results)
    }

    /// the source every machine of `deploy` gets, or each one's reason that
    /// nobody could resolve the ref
    async fn source(&self, deploy: &Deploy) -> Result<Source, Vec<ControlResult>> {
        let orders = &self.orders;
        let git_ref = match &deploy.wanted {
            Wanted::Pinned(source) => return Ok(source.clone()),
            Wanted::Ref(git_ref) => git_ref,
        };
        // the ref may have moved since another serving host placed this order
        // on some of the machines
        let placed = orders.source_of(deploy.id).await;
        if let Some(source) = placed.filter(|source| source.git_ref() == Some(git_ref)) {
            return Ok(source);
        }
        orders
            .pin(&deploy.hosts, git_ref)
            .await
            .map_err(|failures| {
                failures
                    .into_iter()
                    .map(|(host, outcome)| ControlResult { host, outcome })
                    .collect()
            })
    }
}

impl Signed {
    async fn admit(
        &self,
        caller: Caller,
        uri: &Uri,
        headers: &HeaderMap,
        body: &[u8],
    ) -> Result<Peer, Refusal> {
        let peer = recognize(&self.whois, &self.policy, caller)
            .await
            .map_err(|stranger| Refusal {
                status: stranger.status,
                why: stranger.why,
                who: stranger.who,
            })?;
        let refuse = |status, why| Refusal {
            status,
            why,
            who: Some(peer.clone()),
        };

        let path = path(body);
        if uri
            .path_and_query()
            .is_none_or(|sent| sent != path.as_str())
        {
            return Err(refuse(
                StatusCode::BAD_REQUEST,
                "the path does not carry this body's digest",
            ));
        }
        let now = Timestamp::now();
        let proven = self
            .sessions
            .prove(&Method::POST, &path, headers, now)
            .map_err(|refused| {
                let why = match refused {
                    Refused::Stale => "signed too far from now: is this device's clock right?",
                    _ => "no valid session",
                };
                refuse(StatusCode::UNAUTHORIZED, why)
            })?;
        if (&proven.claims.sub, &proven.claims.device) != (&peer.login, &peer.device) {
            return Err(refuse(
                StatusCode::FORBIDDEN,
                "this session was signed in as someone else, or on another device: sign in again",
            ));
        }
        if proven.ts < self.since {
            return Err(refuse(
                StatusCode::CONFLICT,
                "signed before this server started: send it again",
            ));
        }
        if !self.taken.first(&proven, now) {
            return Err(refuse(
                StatusCode::CONFLICT,
                "this very request was taken before",
            ));
        }
        Ok(peer)
    }
}

/// whether a request comes from a page this very address served, or from no
/// page at all: browsers name the page's origin on every POST
fn at_home(headers: &HeaderMap) -> bool {
    let Some(origin) = headers.get(header::ORIGIN) else {
        return true;
    };
    let origin = origin
        .to_str()
        .ok()
        .and_then(|origin| origin.split_once("://"));
    let host = headers
        .get(header::HOST)
        .and_then(|host| host.to_str().ok());
    origin.is_some_and(|(_, address)| Some(address) == host)
}

/// what this host took lately: the digest of what was signed, until it is too
/// old to be taken again
#[derive(Default)]
struct Taken(Mutex<HashMap<[u8; 32], Timestamp>>);

impl Taken {
    /// whether `proven` comes for the first time
    fn first(&self, proven: &Proven, now: Timestamp) -> bool {
        let mut taken = self.0.lock().unwrap();
        taken.retain(|_, ts| ts.after(WINDOW) >= now);
        let digest = Sha256::digest(&proven.message).into();
        taken.insert(digest, proven.ts).is_none()
    }
}

/// the orders this host placed lately, each with what it was pinned to and the
/// jobs it became, so another try picks up where the last one left off
#[derive(Default)]
struct Ledger(Mutex<VecDeque<Arc<Entry>>>);

struct Entry {
    id: OrderId,
    /// the [Orders::era] it was placed in: later ones know nothing of it
    era: u64,
    wanted: Wanted,
    action: Action,
    progress: tokio::sync::Mutex<Progress>,
}

#[derive(Default)]
struct Progress {
    source: Option<Source>,
    /// the machines that took it
    jobs: HashMap<Hostname, ControlOutcome>,
}

impl Ledger {
    const NEWEST: usize = 256;

    /// the entry of `deploy`'s order, `None` when its id already stands for
    /// something else
    fn entry(&self, deploy: &Deploy, era: u64) -> Option<Arc<Entry>> {
        let mut entries = self.0.lock().unwrap();
        if let Some(entry) = entries
            .iter()
            .find(|entry| entry.id == deploy.id && entry.era == era)
        {
            let same = entry.wanted == deploy.wanted && entry.action == deploy.action;
            return same.then(|| entry.clone());
        }
        let entry = Arc::new(Entry {
            id: deploy.id,
            era,
            wanted: deploy.wanted.clone(),
            action: deploy.action,
            progress: Default::default(),
        });
        entries.push_front(entry.clone());
        entries.truncate(Self::NEWEST);
        Some(entry)
    }
}

/// a [ControlRequest] whose every part was checked
#[derive(Debug)]
enum Asked {
    Deploy(Deploy),
    Cancel {
        host: Hostname,
        job: JobId,
    },
    CatchUp {
        host: Hostname,
    },
    Reboot {
        host: Hostname,
    },
    Freeze {
        host: Hostname,
        lasts: Duration,
        reason: Option<String>,
    },
    Thaw {
        host: Hostname,
    },
}

#[derive(Debug)]
struct Deploy {
    id: OrderId,
    hosts: Vec<Hostname>,
    wanted: Wanted,
    action: Action,
}

#[derive(Clone, Debug, PartialEq, Eq)]
enum Wanted {
    /// wherever it points when the order is first placed
    Ref(String),
    Pinned(Source),
}

impl Asked {
    /// the order in `body`, for machines among `inventory`, or what is wrong
    /// with it
    fn read(body: &[u8], inventory: &[Hostname]) -> Result<Self, String> {
        let request: ControlRequest =
            serde_json::from_slice(body).map_err(|error| format!("not an order: {error}"))?;
        let asked = Self::check(request).map_err(|error| error.to_string())?;
        match asked.hosts().iter().find(|host| !inventory.contains(host)) {
            Some(stranger) => Err(format!("{stranger} is not in the inventory")),
            None => Ok(asked),
        }
    }

    fn check(request: ControlRequest) -> Result<Self> {
        let (order, hosts, source, action) = match request {
            ControlRequest::Deploy {
                order,
                hosts,
                source,
                action,
            } => (order, hosts, source, action),
            ControlRequest::Cancel { host, job } => {
                return Ok(Self::Cancel {
                    host,
                    job: JobId(job),
                });
            }
            ControlRequest::CatchUp { host } => return Ok(Self::CatchUp { host }),
            ControlRequest::Reboot { host } => return Ok(Self::Reboot { host }),
            ControlRequest::Freeze { minutes: 0, .. } => {
                bail!("a freeze has to last a while");
            }
            ControlRequest::Freeze {
                host,
                minutes,
                reason,
            } => {
                return Ok(Self::Freeze {
                    host,
                    lasts: Duration::from_secs(60 * u64::from(minutes)),
                    reason,
                });
            }
            ControlRequest::Thaw { host } => return Ok(Self::Thaw { host }),
        };

        if hosts.is_empty() {
            bail!("no machine to order");
        }
        if let Some(twice) = (1..hosts.len()).find(|&at| hosts[..at].contains(&hosts[at])) {
            bail!("{} is named twice", hosts[twice]);
        }
        let branch = |git_ref: String| match valid_ref(&git_ref) {
            true => Ok(git_ref),
            false => Err(eyre!("{git_ref:?} is not a branch or tag name")),
        };
        let wanted = match source {
            ControlSource::Ref { git_ref } => Wanted::Ref(branch(git_ref)?),
            ControlSource::Commit { rev, git_ref } => Wanted::Pinned(Source::Git {
                rev: rev.parse::<CommitSha>()?,
                git_ref: git_ref.map(branch).transpose()?,
            }),
            ControlSource::Generation { number } if hosts.len() == 1 => {
                Wanted::Pinned(Source::Generation(number))
            }
            ControlSource::Generation { .. } => {
                return Err(eyre!("a generation belongs to one machine"));
            }
        };
        Ok(Self::Deploy(Deploy {
            id: order.parse()?,
            hosts,
            wanted,
            action: action.into(),
        }))
    }

    fn hosts(&self) -> &[Hostname] {
        match self {
            Self::Deploy(deploy) => &deploy.hosts,
            Self::Cancel { host, .. }
            | Self::CatchUp { host }
            | Self::Reboot { host }
            | Self::Freeze { host, .. }
            | Self::Thaw { host } => std::slice::from_ref(host),
        }
    }
}

/// as the log names it: `a switch of main on lab, altar (order 00000000000000ab)`
impl fmt::Display for Asked {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Deploy(deploy) => {
                let hosts: Vec<&str> = deploy.hosts.iter().map(Hostname::as_str).collect();
                write!(f, "a {} of ", deploy.action)?;
                match &deploy.wanted {
                    Wanted::Ref(git_ref) => f.write_str(git_ref)?,
                    Wanted::Pinned(source) => write!(f, "{source}")?,
                }
                write!(f, " on {} (order {})", hosts.join(", "), deploy.id)
            }
            Self::Cancel { host, job } => write!(f, "a cancel of job {job} on {host}"),
            Self::CatchUp { host } => write!(f, "a catch-up of {host}"),
            Self::Reboot { host } => write!(f, "a reboot of {host}"),
            Self::Freeze { host, lasts, .. } => {
                write!(f, "a freeze of {host} for {}", format::duration(*lasts))
            }
            Self::Thaw { host } => write!(f, "a thaw of {host}"),
        }
    }
}

impl From<ControlAction> for Action {
    fn from(action: ControlAction) -> Self {
        match action {
            ControlAction::Switch => Self::Switch,
            ControlAction::Boot => Self::Boot,
            ControlAction::Test => Self::Test,
            ControlAction::Build => Self::Build,
        }
    }
}
