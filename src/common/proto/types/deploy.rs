use std::time::Duration;

use serde::{Deserialize, Serialize};

use crate::common::{
    model::{
        Admission, CancelReport, Freeze, FreezeId, FreezeReport, JobSelector, Order, Origin,
        Pinned, Rejection,
    },
    proto::Packet,
};

/// order a deployment
#[derive(Debug, Serialize, Deserialize, Packet)]
pub struct DeployRequest {
    pub order: Order,
}

#[derive(Debug, Serialize, Deserialize, Packet)]
pub struct DeployAccepted {
    pub admission: Admission,
}

#[derive(Debug, Serialize, Deserialize, Packet)]
pub struct DeployRejected {
    pub rejection: Rejection,
}

/// withdraw a queued job or stop a running one before it activates
#[derive(Debug, Serialize, Deserialize, Packet)]
pub struct CancelRequest {
    pub job: JobSelector,
}

#[derive(Debug, Serialize, Deserialize, Packet)]
pub struct CancelResponse {
    pub report: CancelReport,
}

/// pin a ref of the daemon's flake repository to a commit
#[derive(Debug, Serialize, Deserialize, Packet)]
pub struct ResolveRequest {
    pub git_ref: String,
}

#[derive(Debug, Serialize, Deserialize, Packet)]
pub struct ResolveResponse {
    pub pinned: Pinned,
}

/// look the ref the machine follows up now, rather than on its schedule, so
/// it catches up right away when the ref moved
#[derive(Debug, Serialize, Deserialize, Packet)]
pub struct CatchUpRequest {}

#[derive(Debug, Serialize, Deserialize, Packet)]
pub struct CatchUpResponse {
    /// where the followed ref points
    pub pinned: Pinned,
}

/// keep the machine as it is. it refuses orders for as long as the freeze
/// `lasts`, a duration, so that only the machine's own clock decides when it
/// ends
#[derive(Debug, Serialize, Deserialize, Packet)]
pub struct FreezeRequest {
    pub id: FreezeId,
    pub by: Origin,
    pub reason: Option<String>,
    pub lasts: Duration,
}

/// have a freeze last at least this much longer from now
#[derive(Debug, Serialize, Deserialize, Packet)]
pub struct ExtendRequest {
    /// `None` for whichever freeze is in place
    pub id: Option<FreezeId>,
    pub lasts: Duration,
}

/// the answer to freezing and to extending
#[derive(Debug, Serialize, Deserialize, Packet)]
pub struct FreezeResponse {
    pub report: FreezeReport,
}

/// end a freeze before its deadline
#[derive(Debug, Serialize, Deserialize, Packet)]
pub struct ThawRequest {
    /// `None` for whichever freeze is in place
    pub id: Option<FreezeId>,
}

#[derive(Debug, Serialize, Deserialize, Packet)]
pub struct ThawResponse {
    /// the freeze that ended, if there was one to end
    pub lifted: Option<Freeze>,
}
