//! the machine's age identity, which its secrets are encrypted to: read
//! where the contract keeps it, or made on the admin and written there
//! when the machine has none. its configuration keeps it from then on.

use std::path::Path;

use eyre::{Result, WrapErr, eyre};

use super::{Call, IdentityLines, Stock};
use crate::{
    bootstrap::{NewIdentity, Recipient, Step},
    cli::Console,
    ui::checklist::Mark,
};

/// `<identity>.pub` on the machine, after writing a new identity there
/// when it has none
pub async fn recipient(stock: &Stock, identity: &Path, console: &Console) -> Result<Recipient> {
    if let Some(held) = read(stock, identity).await? {
        return Ok(held);
    }

    console.mark(
        Step::Enroll,
        Mark::Active,
        format!(
            "writing a post-quantum age identity to {}",
            identity.display()
        ),
    );
    let new = NewIdentity::generate();
    stock
        .run(&Call::InstallIdentity {
            identity: identity.to_owned(),
            lines: IdentityLines::from(&new),
        })
        .await
        .wrap_err_with(|| format!("failed to write {} on the machine", identity.display()))?;

    match read(stock, identity).await? {
        Some(held) if held == new.recipient => Ok(held),
        Some(held) => Err(eyre!(
            "{}.pub holds {}, not the recipient just written",
            identity.display(),
            held.short()
        )),
        None => Err(eyre!(
            "{}.pub is missing right after writing it",
            identity.display()
        )),
    }
}

async fn read(stock: &Stock, identity: &Path) -> Result<Option<Recipient>> {
    let text = stock
        .run(&Call::ReadRecipient {
            identity: identity.to_owned(),
        })
        .await?;
    if text.trim().is_empty() {
        return Ok(None);
    }
    Recipient::parse(&text)
        .map(Some)
        .wrap_err_with(|| format!("in {}.pub on the machine", identity.display()))
}
