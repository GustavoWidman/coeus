use std::{ffi::OsString, time::Duration};

use clap::Args;
use eyre::Result;
use humantime_serde::re::humantime;

use crate::cli::{
    Context,
    exit::Exit,
    freeze::{self, Lease},
};

#[derive(Args, Debug)]
pub struct FreezeArgs {
    /// Machines to freeze
    #[arg(value_name = "TARGETS", required = true)]
    pub targets: Vec<String>,

    /// How long to keep the machines frozen, such as 90m, 16h or "1d 2h"
    #[arg(
        long = "for",
        value_name = "DURATION",
        value_parser = duration,
        required_unless_present = "command",
        conflicts_with = "command"
    )]
    pub lasts: Option<Duration>,

    /// Why, for whoever runs into the freeze
    #[arg(long, value_name = "TEXT")]
    pub reason: Option<String>,

    /// Have the freeze in place, whoever placed it, last at least this much
    /// longer from now
    #[arg(long, conflicts_with_all = ["reason", "command"])]
    pub extend: bool,

    /// Run this once the machines are idle, thaw them when it ends and exit
    /// with its exit code
    #[arg(value_name = "COMMAND", last = true)]
    pub command: Vec<OsString>,
}

impl FreezeArgs {
    pub async fn run(self, context: &Context) -> Result<Exit> {
        let fleet = context.fleet(context.targets(&self.targets)?)?;
        match self.lasts {
            Some(lasts) if self.extend => Ok(freeze::extend(&fleet, lasts).await),
            Some(lasts) => freeze::keep(&fleet, self.reason, lasts).await,
            None => freeze::run(&fleet, self.reason, &self.command, &Lease::default()).await,
        }
    }
}

fn duration(text: &str) -> Result<Duration, String> {
    match humantime::parse_duration(text) {
        Ok(Duration::ZERO) => Err("a freeze has to last a while".into()),
        Ok(duration) => Ok(duration),
        Err(error) => Err(error.to_string()),
    }
}
