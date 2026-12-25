use serde::{Deserialize, Serialize};

use super::Timestamp;

/// how hard a machine works, read from its kernel when a client asks
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Vitals {
    pub at: Timestamp,
    /// share of all cores busy since the previous reading, 0 to 1
    pub cpu: f32,
    pub cores: u16,
    /// bytes programs hold: on macOS what Activity Monitor calls used, on
    /// linux what is not available to a new program
    pub memory_used: u64,
    pub memory_total: u64,
    /// bytes of the file system that holds `/nix/store`; on APFS, of the
    /// container its volumes share
    pub disk_used: u64,
    pub disk_total: u64,
    pub booted_at: Timestamp,
}
