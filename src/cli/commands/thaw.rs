use clap::Args;
use eyre::Result;

use crate::cli::{Context, exit::Exit, freeze};

#[derive(Args, Debug)]
pub struct ThawArgs {
    /// Machines to thaw, whoever froze them
    #[arg(value_name = "TARGETS", required = true)]
    pub targets: Vec<String>,
}

impl ThawArgs {
    pub async fn run(self, context: &Context) -> Result<Exit> {
        let fleet = context.fleet(context.targets(&self.targets)?)?;
        Ok(freeze::thaw(&fleet).await)
    }
}
