use serde::{Deserialize, Serialize};

use crate::common::{
    model::{Generation, Vitals},
    proto::Packet,
};

#[derive(Debug, Serialize, Deserialize, Packet)]
pub struct GenerationsRequest {}

#[derive(Debug, Serialize, Deserialize, Packet)]
pub struct GenerationsResponse {
    /// newest first
    pub generations: Vec<Generation>,
}

/// ask how hard the machine works right now
#[derive(Debug, Serialize, Deserialize, Packet)]
pub struct VitalsRequest {}

#[derive(Debug, Serialize, Deserialize, Packet)]
pub struct VitalsResponse {
    pub vitals: Vitals,
}

/// reboot the machine once no job is activating
#[derive(Debug, Serialize, Deserialize, Packet)]
pub struct RebootRequest {}

#[derive(Debug, Serialize, Deserialize, Packet)]
pub struct Ack {}
