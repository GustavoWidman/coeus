use std::{error::Error, fmt};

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

impl Error for Declined {}

/// a daemon too old to be asked something, which it never was: a daemon drops
/// a connection that brings a packet it does not know
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Outdated {
    pub host: Hostname,
    pub version: String,
    /// what a daemon of its version does not do, after `which`
    pub lacks: &'static str,
}

impl fmt::Display for Outdated {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        let Self {
            host,
            version,
            lacks,
        } = self;
        write!(formatter, "{host} runs coeus {version}, which {lacks}")
    }
}

impl Error for Outdated {}
