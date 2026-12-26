//! the site cloudflared reaches: the built web app, and the fleet under
//! `/api` for a browser that proves its session on every request. signing
//! in is not a route of this site ([super::signin])

use std::{
    collections::BTreeMap,
    path::{Path, PathBuf},
    sync::{Arc, Mutex},
    time::{Duration, Instant},
};

use axum::{
    Json, Router,
    extract::{FromRequestParts, OriginalUri, Path as Segments, Query, Request, State},
    http::{HeaderMap, HeaderValue, StatusCode, header, request::Parts},
    middleware::{self, Next},
    response::{IntoResponse, Response},
    routing::get,
};
use eyre::{Result, eyre};
use futures_util::future::join_all;
use log::{debug, warn};
use serde::Deserialize;
use sha2::{Digest, Sha256};
use tokio::sync::{mpsc, watch};
use tower_http::{
    compression::{
        CompressionLayer,
        predicate::{NotForContentType, Predicate, SizeAbove},
    },
    services::{ServeDir, ServeFile},
};

use super::{
    derive, encoding,
    fleet::{Aggregator, FleetState, Input},
    jobs::{Jobs, Loss, Reading},
    logs,
    observe::Audience,
    push::Push,
    session::Sessions,
    source::Source,
    stream::{self, Cursor, Masthead},
    view::{
        DeploymentDetail, DeploymentPage, DeploymentView, DiffView, FleetEvent, GenerationView,
        GenerationsView, Hello, JobPage, LinkView, LogEvent, SCHEMA, Viewer,
    },
};
use crate::common::model::{Generation, Hostname, OrderId, Timestamp};

/// who may read the fleet
#[derive(Clone)]
pub enum Access {
    /// a browser signed in on the tailnet, at one of `signin`, the sign-in
    /// addresses `/api/hello` offers
    Sessions {
        sessions: Arc<Sessions>,
        signin: Vec<String>,
    },
    /// everyone, as this viewer: a simulated fleet has nothing to hide
    Open(Viewer),
}

/// how the site runs
pub struct Settings {
    /// the built web app; without one only `/api` answers
    pub web_dir: Option<PathBuf>,
    pub served_by: Hostname,
    pub access: Access,
    /// what `/api/push` answers; without it, 404, and the app offers no
    /// notifications
    pub push: Option<Push>,
    /// whether the sign-in addresses take orders ([super::control])
    pub control: bool,
}

/// the site, and where the aggregator takes what the machines say
pub struct Site {
    pub router: Router,
    pub inputs: mpsc::Sender<Input>,
    pub fleet: watch::Receiver<Arc<FleetState>>,
    pub jobs: Arc<Jobs>,
}

struct App {
    fleet: watch::Receiver<Arc<FleetState>>,
    hosts: Vec<Hostname>,
    source: Source,
    jobs: Arc<Jobs>,
    build: String,
    served_by: Hostname,
    access: Access,
    push: Option<Push>,
    control: bool,
    audience: Audience,
    generations: Mutex<BTreeMap<Hostname, Known>>,
}

/// a machine's generations as last asked, and what it reported of its system
/// then
struct Known {
    profile: Profile,
    at: Instant,
    generations: Vec<Generation>,
}

impl Known {
    /// collecting garbage takes old generations without a word of it
    const KEEPS: Duration = Duration::from_secs(60);
}

/// what a machine's list of generations changes with: its generation, what
/// it runs, and whether that is what it booted or will boot
type Profile = (Option<u32>, Option<String>, bool, bool);

type Shared = Arc<App>;

impl Site {
    /// starts the aggregator over `hosts` and builds the site around it.
    /// views and links reach it through [Site::inputs]
    pub fn start(hosts: Vec<Hostname>, source: Source, settings: Settings) -> Self {
        let jobs = Jobs::new(source.clone());
        let aggregator = Aggregator::new(&hosts, jobs.clone());
        let (published, fleet) = watch::channel(Arc::new(aggregator.state().clone()));
        let (inputs, received) = mpsc::channel(256);
        tokio::spawn(aggregator.run(source.clone(), received, published));
        tokio::spawn(jobs.clone().follow(fleet.clone(), inputs.clone()));
        let audience = Audience::default();
        source.observe(&fleet, &audience, &inputs);

        let app = Arc::new(App {
            fleet: fleet.clone(),
            hosts,
            source,
            jobs: jobs.clone(),
            build: settings.web_dir.as_deref().map_or_else(String::new, build),
            served_by: settings.served_by,
            access: settings.access,
            push: settings.push,
            control: settings.control,
            audience,
            generations: Mutex::default(),
        });

        let api = Router::new()
            .route("/hello", get(hello))
            .route("/stream", get(fleet_stream))
            .route("/push", get(push))
            .route("/machines/{host}/jobs/{id}", get(report))
            .route("/deployments", get(deployments))
            .route("/deployments/{order}", get(deployment))
            .route("/machines/{host}/jobs", get(machine_jobs))
            .route("/machines/{host}/generations", get(generations))
            .route("/machines/{host}/jobs/{id}/log", get(log))
            .route("/machines/{host}/jobs/{id}/log/live", get(live_log))
            .route("/machines/{host}/jobs/{id}/diff", get(diff))
            .fallback(|_: Signed| async { StatusCode::NOT_FOUND })
            .layer(compression());
        let mut router = Router::new().nest("/api", api);
        if let Some(web_dir) = &settings.web_dir {
            router = router.merge(web(web_dir));
        }
        let router = router.layer(middleware::from_fn(guard)).with_state(app);

        Self {
            router,
            inputs,
            fleet,
            jobs,
        }
    }
}

/// the web app build, named by its `index.html`, which names every other
/// file by its content
fn build(web_dir: &Path) -> String {
    std::fs::read(web_dir.join("index.html")).map_or_else(
        |_| String::new(),
        |index| {
            Sha256::digest(index)[..6]
                .iter()
                .map(|byte| format!("{byte:02x}"))
                .collect()
        },
    )
}

/// where the app signs in, and what it is talking to; the one thing under
/// `/api` that answers before signing in, and it carries no fleet data
async fn hello(State(app): State<Shared>) -> Json<Hello> {
    let signin = match &app.access {
        Access::Sessions { signin, .. } => signin.clone(),
        Access::Open(_) => Vec::new(),
    };
    Json(Hello {
        signin,
        build: app.build.clone(),
        schema: SCHEMA,
        control: app.control,
    })
}

/// a request [Access] lets in: holding one means its session checked and
/// its proof is over this very request
struct Signed {
    viewer: Viewer,
    /// when its session ends, if it does
    expires: Option<Timestamp>,
}

impl FromRequestParts<Shared> for Signed {
    type Rejection = StatusCode;

    async fn from_request_parts(parts: &mut Parts, app: &Shared) -> Result<Self, Self::Rejection> {
        let sessions = match &app.access {
            Access::Open(viewer) => {
                return Ok(Self {
                    viewer: viewer.clone(),
                    expires: None,
                });
            }
            Access::Sessions { sessions, .. } => sessions,
        };
        // the browser signed the path it asked for, `/api` included
        let uri = parts
            .extensions
            .get::<OriginalUri>()
            .map_or(&parts.uri, |original| &original.0);
        let path = uri.path_and_query().map_or("/", |path| path.as_str());
        let claims = sessions
            .authenticate(&parts.method, path, &parts.headers, Timestamp::now())
            .map_err(|_| StatusCode::UNAUTHORIZED)?;
        Ok(Self {
            viewer: Viewer {
                login: claims.sub,
                device: claims.device,
                expires_at: claims.exp,
            },
            expires: Some(claims.exp),
        })
    }
}

async fn fleet_stream(signed: Signed, State(app): State<Shared>, headers: HeaderMap) -> Response {
    let resume = last_event_id(&headers).and_then(|id| id.parse::<Cursor>().ok());
    let masthead = Masthead {
        build: app.build.clone(),
        served_by: app.served_by.clone(),
        viewer: signed.viewer,
        source: app.source.clone(),
    };
    let body = stream::fleet(app.fleet.clone(), resume, masthead, app.audience.join());
    let body = stream::expiring(body, signed.expires, &FleetEvent::Expired);
    events(body, &headers)
}

async fn push(_: Signed, State(app): State<Shared>) -> Response {
    let Some(push) = &app.push else {
        return StatusCode::NOT_FOUND.into_response();
    };
    match push.view().await {
        Ok(view) => Json(view).into_response(),
        Err(error) => {
            warn!("cannot tell the app which devices get notifications: {error:#}");
            (
                StatusCode::SERVICE_UNAVAILABLE,
                "the subscription list could not be read",
            )
                .into_response()
        }
    }
}

/// where in a log to start
#[derive(Deserialize)]
struct From {
    #[serde(default)]
    from: u64,
}

async fn report(
    _: Signed,
    State(app): State<Shared>,
    Segments((host, job)): Segments<(String, u64)>,
) -> Response {
    match app.reading(&host, job).await {
        Ok(reading) => Json(reading.report()).into_response(),
        Err(refusal) => refusal.into_response(),
    }
}

/// which page of a list a browser asks for, `before` being the last of the
/// page it has
#[derive(Deserialize)]
struct Page<T> {
    before: Option<T>,
    limit: Option<usize>,
}

impl<T> Page<T> {
    const MOST: usize = 50;

    fn limit(&self) -> usize {
        self.limit.unwrap_or(20).clamp(1, Self::MOST)
    }
}

async fn deployments(
    _: Signed,
    State(app): State<Shared>,
    Query(page): Query<Page<Timestamp>>,
) -> Json<DeploymentPage> {
    let state = app.fleet.borrow().clone();
    let (orders, more) = state.past.orders_page(page.before, page.limit());
    let fleet = state.fleet();
    let mut deployments: Vec<DeploymentView> = orders
        .into_iter()
        .filter_map(|order| fleet.deployment(order))
        .collect();
    for deployment in &mut deployments {
        app.tell(deployment);
    }
    Json(DeploymentPage {
        commits: fleet.named(&deployments),
        deployments,
        more,
    })
}

async fn deployment(
    _: Signed,
    State(app): State<Shared>,
    Segments(order): Segments<String>,
) -> Response {
    let state = app.fleet.borrow().clone();
    let order = order.parse::<OrderId>().ok();
    let Some(mut deployment) = order.and_then(|order| state.fleet().deployment(order.0)) else {
        return StatusCode::NOT_FOUND.into_response();
    };

    let changed = deployment.rows.iter().filter_map(|row| {
        let job = row.job.as_ref().filter(|job| derive::may_have_diff(job))?;
        Some(app.changes(row.host.clone(), job.id))
    });
    let changes: Vec<(Hostname, DiffView)> =
        join_all(changed).await.into_iter().flatten().collect();
    app.tell(&mut deployment);
    Json(DeploymentDetail {
        commits: state.fleet().named(std::slice::from_ref(&deployment)),
        changes: derive::fleet_changes(changes),
        deployment,
    })
    .into_response()
}

async fn machine_jobs(
    _: Signed,
    State(app): State<Shared>,
    Segments(host): Segments<String>,
    Query(page): Query<Page<u64>>,
) -> Response {
    let state = app.fleet.borrow().clone();
    let host = app.machine(&host);
    let Some((place, host)) = host.and_then(|host| Some((state.place(&host)?, host))) else {
        return StatusCode::NOT_FOUND.into_response();
    };
    let (jobs, more) = state.past.page(place, page.before, page.limit());
    let jobs = jobs.iter().map(|job| {
        let mut job = (**job).clone();
        if let Some(facts) = app.jobs.facts(&host, job.id) {
            derive::tell(&mut job, &facts);
        }
        job
    });
    let jobs = jobs.collect();
    Json(JobPage { jobs, more }).into_response()
}

async fn generations(
    _: Signed,
    State(app): State<Shared>,
    Segments(host): Segments<String>,
) -> Response {
    let Some(host) = app.machine(&host) else {
        return StatusCode::NOT_FOUND.into_response();
    };
    let generations = match app.generations(&host).await {
        Ok(generations) => generations,
        Err(error) => {
            return (StatusCode::BAD_GATEWAY, format!("{error:#}")).into_response();
        }
    };

    let state = app.fleet.borrow().clone();
    let source = |toplevel: &str| state.past.built(state.place(&host)?, toplevel).cloned();
    let generations = generations
        .into_iter()
        .map(|generation| GenerationView {
            number: generation.number,
            source: source(generation.toplevel.as_str()),
            toplevel: generation.toplevel.into(),
            created_at: generation.created_at,
            current: generation.current,
            booted: generation.booted,
        })
        .collect();
    Json(GenerationsView { generations }).into_response()
}

async fn log(
    _: Signed,
    State(app): State<Shared>,
    Segments((host, job)): Segments<(String, u64)>,
    Query(From { from }): Query<From>,
) -> Response {
    match app.reading(&host, job).await {
        Ok(reading) => Json(reading.page(from)).into_response(),
        Err(refusal) => refusal.into_response(),
    }
}

async fn live_log(
    signed: Signed,
    State(app): State<Shared>,
    Segments((host, job)): Segments<(String, u64)>,
    Query(From { from }): Query<From>,
    headers: HeaderMap,
) -> Response {
    let from = last_event_id(&headers)
        .and_then(|id| id.parse().ok())
        .unwrap_or(from);
    match app.reading(&host, job).await {
        Ok(reading) => {
            let body = logs::follow(reading, from);
            let body = stream::expiring(body, signed.expires, &LogEvent::Expired);
            events(body, &headers)
        }
        Err(refusal) => refusal.into_response(),
    }
}

async fn diff(
    _: Signed,
    State(app): State<Shared>,
    Segments((host, job)): Segments<(String, u64)>,
) -> Response {
    let reading = match app.reading(&host, job).await {
        Ok(reading) => reading,
        Err(refusal) => return refusal.into_response(),
    };
    let why = match (reading.diff(), reading.is_ended()) {
        (Some(diff), _) => return Json(DiffView::from(diff)).into_response(),
        (None, true) => format!("job {job} changed no packages"),
        (None, false) => format!("job {job} has yet to tell what it changes"),
    };
    (StatusCode::NOT_FOUND, why).into_response()
}

impl App {
    /// how long a deployment's page waits for what a machine changed
    const PATIENCE: Duration = Duration::from_secs(4);

    /// adds what the logs of a deployment's jobs told, for those older than
    /// the ones the aggregator looks after
    fn tell(&self, deployment: &mut DeploymentView) {
        for row in &mut deployment.rows {
            if let Some(job) = &mut row.job
                && let Some(facts) = self.jobs.facts(&row.host, job.id)
            {
                derive::tell(job, &facts);
            }
        }
    }

    /// the packages a job changed on `host`, unless its log cannot be read
    /// soon
    async fn changes(&self, host: Hostname, job: u64) -> Option<(Hostname, DiffView)> {
        let read = tokio::time::timeout(Self::PATIENCE, self.jobs.open(&host, job)).await;
        let read = read.map_err(|_| eyre!("no answer within {:?}", Self::PATIENCE));
        match read.and_then(|read| Ok(read?)) {
            Ok(reading) => Some((host, DiffView::from(reading.diff()?))),
            Err(error) => {
                debug!("cannot tell what job {job} changed on {host}: {error:#}");
                None
            }
        }
    }

    /// `host`'s generations, asked for again once its system changed or a
    /// minute went by, and known while it is out of reach
    async fn generations(&self, host: &Hostname) -> Result<Vec<Generation>> {
        let state = self.fleet.borrow().clone();
        let card = state.place(host).map(|place| &state.machines[place].value);
        let away = card.is_some_and(|card| matches!(card.link, LinkView::Unreachable { .. }));
        let profile: Option<Profile> = card.and_then(|card| card.state.as_ref()).map(|machine| {
            (
                machine.generation,
                machine.current.clone(),
                machine.pending_boot,
                machine.reboot_required,
            )
        });
        if let Some(known) = self.generations.lock().unwrap().get(host)
            && Some(&known.profile) == profile.as_ref()
            && (away || known.at.elapsed() < Known::KEEPS)
        {
            return Ok(known.generations.clone());
        }

        let generations = self.source.generations(host).await?;
        if let Some(profile) = profile {
            let known = Known {
                profile,
                at: Instant::now(),
                generations: generations.clone(),
            };
            self.generations.lock().unwrap().insert(host.clone(), known);
        }
        Ok(generations)
    }

    fn machine(&self, name: &str) -> Option<Hostname> {
        self.hosts
            .iter()
            .find(|host| host.as_str() == name)
            .cloned()
    }

    /// job `job`'s log on the machine called `host`, or the answer for one
    /// that cannot be read
    async fn reading(&self, host: &str, job: u64) -> Result<Arc<Reading>, (StatusCode, String)> {
        let host = self.machine(host).ok_or_else(|| {
            (
                StatusCode::NOT_FOUND,
                format!("no machine is called {host}"),
            )
        })?;
        self.jobs.open(&host, job).await.map_err(|loss| {
            let status = match loss {
                Loss::Unknown { .. } => StatusCode::NOT_FOUND,
                Loss::Unreachable(_) | Loss::Unfinished { .. } | Loss::Rewound => {
                    StatusCode::BAD_GATEWAY
                }
            };
            (status, loss.to_string())
        })
    }
}

fn last_event_id(headers: &HeaderMap) -> Option<&str> {
    headers.get("last-event-id")?.to_str().ok()
}

/// an event stream, gzipped for a browser that takes it
fn events(body: axum::body::Body, asked: &HeaderMap) -> Response {
    let gzip = encoding::accepts_gzip(asked);
    let body = match gzip {
        true => encoding::gzip(body),
        false => body,
    };
    let mut response = body.into_response();
    let headers = response.headers_mut();
    headers.insert(
        header::CONTENT_TYPE,
        HeaderValue::from_static("text/event-stream"),
    );
    headers.insert(
        header::CACHE_CONTROL,
        HeaderValue::from_static("no-cache, no-transform"),
    );
    headers.insert(header::VARY, HeaderValue::from_static("accept-encoding"));
    if gzip {
        headers.insert(header::CONTENT_ENCODING, HeaderValue::from_static("gzip"));
    }
    response
}

/// answers that are worth it leave compressed. event streams compress
/// themselves: here they would wait in the encoder
fn compression() -> CompressionLayer<impl Predicate> {
    CompressionLayer::new().compress_when(SizeAbove::new(1024).and(NotForContentType::SSE))
}

/// what every response carries
async fn guard(request: Request, next: Next) -> Response {
    let mut response = next.run(request).await;
    let headers = response.headers_mut();
    // the page's own policy is a meta in index.html, where frame-ancestors
    // has no effect
    headers.insert(
        header::CONTENT_SECURITY_POLICY,
        HeaderValue::from_static("frame-ancestors 'none'"),
    );
    headers.insert(
        header::REFERRER_POLICY,
        HeaderValue::from_static("no-referrer"),
    );
    headers.insert(
        header::X_CONTENT_TYPE_OPTIONS,
        HeaderValue::from_static("nosniff"),
    );
    response
}

/// the built app. unknown paths get `index.html` so the app's own routes
/// deep-link, except under `/_app`, where a missing file is a 404. the build
/// wrote a `.br` and `.gz` beside each text file, sent as they are.
fn web(web_dir: &Path) -> Router<Shared> {
    let index = ServeFile::new(web_dir.join("index.html"))
        .precompressed_br()
        .precompressed_gzip();
    let spa = ServeDir::new(web_dir)
        .precompressed_br()
        .precompressed_gzip()
        .fallback(index);
    let assets = ServeDir::new(web_dir.join("_app"))
        .precompressed_br()
        .precompressed_gzip();
    let web_dir: Arc<Path> = web_dir.into();

    Router::new()
        .nest_service("/_app", assets)
        .fallback_service(spa)
        .layer(middleware::from_fn(move |request, next| {
            caching(web_dir.clone(), request, next)
        }))
}

/// hashed build files never change, so browsers keep them a year. one that is
/// missing may be a host's that a deploy has yet to reach, so nobody keeps
/// that: cloudflare would hand its 404 to everyone for minutes. the rest,
/// `index.html` and the service worker first, are checked on every load
/// against the ETag the build wrote beside each: in the nix store every file
/// has the same mtime, so a validator built from it would call a new
/// `index.html` of the same size unchanged
async fn caching(web_dir: Arc<Path>, mut request: Request, next: Next) -> Response {
    let path = request.uri().path().to_owned();
    if path.starts_with("/_app/immutable/") {
        let mut response = next.run(request).await;
        let kept = if response.status().is_success() {
            "public, max-age=31536000, immutable"
        } else {
            "no-store"
        };
        response
            .headers_mut()
            .insert(header::CACHE_CONTROL, HeaderValue::from_static(kept));
        return response;
    }

    let validator = request.headers_mut().remove(header::IF_NONE_MATCH);
    request.headers_mut().remove(header::IF_MODIFIED_SINCE);
    let mut response = next.run(request).await;
    let headers = response.headers_mut();
    headers.remove(header::LAST_MODIFIED);
    headers.remove(header::ETAG);
    headers.insert(header::CACHE_CONTROL, HeaderValue::from_static("no-cache"));
    if !response.status().is_success() {
        return response;
    }

    let encoding = response
        .headers()
        .get(header::CONTENT_ENCODING)
        .and_then(|value| value.to_str().ok())
        .map(str::to_owned);
    let Some(etag) = etag(&web_dir, &path, encoding.as_deref()) else {
        return response;
    };
    if validator.is_some_and(|validator| validator.as_bytes() == etag.as_bytes()) {
        let mut unchanged = StatusCode::NOT_MODIFIED.into_response();
        let headers = unchanged.headers_mut();
        headers.insert(header::ETAG, etag);
        headers.insert(header::CACHE_CONTROL, HeaderValue::from_static("no-cache"));
        return unchanged;
    }
    response.headers_mut().insert(header::ETAG, etag);
    response
}

/// the ETag the build wrote for the file `path` serves in `encoding`
fn etag(web_dir: &Path, path: &str, encoding: Option<&str>) -> Option<HeaderValue> {
    let relative = path.trim_start_matches('/');
    if relative.split('/').any(|part| part == ".." || part == ".") {
        return None;
    }
    let mut file = web_dir.join(relative);
    if file.is_dir() {
        file = file.join("index.html");
    }
    if !file.is_file() {
        file = web_dir.join("index.html");
    }
    let suffix = match encoding {
        Some("br") => ".br.etag",
        Some("gzip") => ".gz.etag",
        _ => ".etag",
    };
    let mut sidecar = file.into_os_string();
    sidecar.push(suffix);
    let etag = std::fs::read_to_string(sidecar).ok()?;
    HeaderValue::from_str(etag.trim()).ok()
}
