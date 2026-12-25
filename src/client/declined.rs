use std::fmt;

use crate::common::model::Hostname;

/// a daemon's own words for why it did not do what it was asked, unlike a
/// connection that broke before it answered
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Declined {
    pub host: Hostname,
    pub message: String,
}

impl fmt::Display for Declined {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(formatter, "{}: {}", self.host, self.message)
    }
}

impl std::error::Error for Declined {}
