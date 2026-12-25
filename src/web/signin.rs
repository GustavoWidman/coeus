//! signing in, a site of its own served only on this machine's tailnet
//! addresses, never through cloudflared, so nothing from the internet
//! reaches it whatever it carries. the web app, loaded from the public
//! origin, calls it cross-origin: `/auth/ping` tells it it is on the tailnet,
//! and `/auth/session` turns the caller's tailnet identity and the public key
//! of a key pair it cannot export into a session.

use std::{net::SocketAddr, sync::Arc};

use axum::{
    Json, Router,
    extract::{ConnectInfo, State, connect_info::Connected},
    http::{HeaderValue, Method, StatusCode, header},
    response::{IntoResponse, Response},
    routing::{get, post},
    serve::IncomingStream,
};
use eyre::{Result, WrapErr};
use log::{info, warn};
use serde::Deserialize;
use tokio::net::TcpListener;
use tower_http::cors::CorsLayer;

use super::{
    session::{DeviceKey, Jwk, Proof, Sessions, fresh, signature},
    tls::TlsListener,
    view::{SignedIn, Viewer},
    whois::{Peer, Policy, Verdict, Whois},
};
use crate::common::model::Timestamp;

/// what a browser sends to sign in: its public key, and its signature over
/// `coeus-signin-v1\n<public origin>\n<ts>` by the matching private key
#[derive(Clone, Debug, Deserialize)]
#[cfg_attr(test, derive(ts_rs::TS, serde::Serialize))]
pub struct SignIn {
    pub key: Jwk,
    pub ts: Timestamp,
    /// `r || s`, base64url, as WebCrypto signs
    pub sig: String,
}

/// the address a sign-in came from, which WireGuard vouches for
#[derive(Clone, Copy, Debug)]
pub struct Caller(pub SocketAddr);

impl Connected<IncomingStream<'_, TlsListener>> for Caller {
    fn connect_info(stream: IncomingStream<'_, TlsListener>) -> Self {
        Self(*stream.remote_addr())
    }
}

/// a simulated fleet signs in over plain TCP
impl Connected<IncomingStream<'_, TcpListener>> for Caller {
    fn connect_info(stream: IncomingStream<'_, TcpListener>) -> Self {
        Self(*stream.remote_addr())
    }
}

pub struct Signin {
    pub sessions: Arc<Sessions>,
    pub whois: Whois,
    pub policy: Policy,
    /// the origin the web app is served from, the only one let in
    pub origin: String,
}

impl Signin {
    /// the sign-in routes, open to the public origin alone
    pub fn router(self) -> Result<Router> {
        let cors = cors(&self.origin)?
            .allow_methods([Method::GET, Method::POST])
            .allow_headers([header::CONTENT_TYPE]);

        Ok(Router::new()
            .route("/auth/ping", get(|| async { StatusCode::NO_CONTENT }))
            .route("/auth/session", post(session))
            .layer(cors)
            .with_state(Arc::new(self)))
    }
}

/// lets a page loaded from `origin` call a site on the tailnet, and no other
pub fn cors(origin: &str) -> Result<CorsLayer> {
    let origin =
        HeaderValue::from_str(origin).wrap_err_with(|| format!("{origin} is not an origin"))?;
    Ok(CorsLayer::new()
        .allow_origin(origin)
        .allow_private_network(true))
}

/// a caller the tailnet policy does not let in
pub struct Stranger {
    pub status: StatusCode,
    pub why: &'static str,
    /// who it is, when tailscale could tell
    pub who: Option<Peer>,
}

/// who `caller` is, if the tailnet policy lets it in
pub async fn recognize(
    whois: &Whois,
    policy: &Policy,
    Caller(caller): Caller,
) -> Result<Peer, Stranger> {
    let address = caller.ip().to_canonical();
    let forbidden = |why, who| Stranger {
        status: StatusCode::FORBIDDEN,
        why,
        who,
    };
    let peer = match whois.ask(address).await {
        Ok(Some(peer)) => peer,
        Ok(None) => return Err(forbidden("not a tailnet peer", None)),
        Err(error) => {
            warn!("could not tell who {address} is: {error:#}");
            return Err(Stranger {
                status: StatusCode::SERVICE_UNAVAILABLE,
                why: "tailscale did not answer",
                who: None,
            });
        }
    };
    match policy.judge(&peer) {
        Verdict::Welcome => Ok(peer),
        Verdict::Tagged => Err(forbidden(
            "the tailnet policy grants this tagged node no access",
            Some(peer),
        )),
        Verdict::NotGranted => Err(forbidden("the tailnet policy grants no access", Some(peer))),
    }
}

async fn session(
    State(signin): State<Arc<Signin>>,
    ConnectInfo(caller): ConnectInfo<Caller>,
    Json(request): Json<SignIn>,
) -> Response {
    let refused = |status: StatusCode, why: &'static str| (status, why).into_response();
    let now = Timestamp::now();
    if fresh(request.ts, now).is_err() {
        return refused(
            StatusCode::BAD_REQUEST,
            "signed too far from now: is this device's clock right?",
        );
    }
    let Ok(key) = DeviceKey::from_jwk(&request.key) else {
        return refused(StatusCode::BAD_REQUEST, "not a P-256 public key");
    };
    let signed = signature(&request.sig)
        .is_ok_and(|sig| key.verifies(&Proof::signin(&signin.origin, request.ts), &sig));
    if !signed {
        return refused(StatusCode::BAD_REQUEST, "the signature is not the key's");
    }

    let peer = match recognize(&signin.whois, &signin.policy, caller).await {
        Ok(peer) => peer,
        Err(stranger) => {
            if let Some(peer) = &stranger.who {
                info!("refused {} on {}: not granted", peer.login, peer.device);
            }
            return refused(stranger.status, stranger.why);
        }
    };

    let session = signin.sessions.issue(peer.login, peer.device, key, now);
    info!(
        "signed {} in on {}",
        session.claims.sub, session.claims.device
    );
    Json(SignedIn {
        token: session.token,
        viewer: Viewer {
            login: session.claims.sub,
            device: session.claims.device,
            expires_at: session.claims.exp,
        },
    })
    .into_response()
}
