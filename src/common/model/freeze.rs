use serde::{Deserialize, Serialize};

use super::{Origin, Timestamp};

/// one `coeus freeze`, shared by every machine it reaches; whoever knows it
/// may extend or lift it
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(transparent)]
pub struct FreezeId(pub u64);

impl FreezeId {
    pub fn random() -> Self {
        Self(rand::random())
    }
}

/// a machine kept as it is: it refuses every order until `until`, by its own
/// clock, and catches up afterwards
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Freeze {
    pub id: FreezeId,
    pub by: Origin,
    pub reason: Option<String>,
    pub since: Timestamp,
    pub until: Timestamp,
}

/// what a machine made of a freeze or of extending one
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum FreezeReport {
    Frozen(Freeze),
    /// someone else's freeze is in place, which stays as it is
    Taken(Freeze),
    /// there is no such freeze to extend
    Gone,
}
