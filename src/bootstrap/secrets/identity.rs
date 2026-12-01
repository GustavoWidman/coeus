//! the identity an admin opens every secret with: its host identity, a
//! post-quantum age key. its recipient, in `<identity>.pub`, is
//! world-readable and checked first; the private key is read once, through
//! `sudo cat` when only root may read it (sudo prompts on the terminal
//! itself, so Touch ID and the person's pam setup apply), and lives in
//! memory only.

use std::{
    io,
    path::{Path, PathBuf},
    process::Stdio,
};

use eyre::{WrapErr, bail};
use tokio::process::Command;
use zeroize::Zeroizing;

use crate::{bootstrap::Recipient, utils::secret};

pub struct AdminIdentity {
    public: Recipient,
    /// in memory only, read once
    identity: age::pq::Identity,
}

impl AdminIdentity {
    /// `<path>.pub`, no privilege needed
    pub fn public(path: &Path) -> eyre::Result<Recipient> {
        let file = public_path(path);
        let text = std::fs::read_to_string(&file)
            .wrap_err_with(|| format!("failed to read the admin's recipient {}", file.display()))?;
        Recipient::parse(&text).wrap_err_with(|| format!("in {}", file.display()))
    }

    /// the private key at `path`, read directly when this user may, through
    /// `sudo cat` otherwise; the caller hands the terminal to sudo
    pub async fn unlock(path: &Path) -> eyre::Result<Self> {
        let public = Self::public(path)?;
        let private = match std::fs::read(path) {
            Ok(bytes) => Zeroizing::new(bytes),
            Err(error) if error.kind() == io::ErrorKind::PermissionDenied => sudo_cat(path).await?,
            Err(error) => {
                return Err(error).wrap_err_with(|| {
                    format!("failed to read the admin's identity {}", path.display())
                });
            }
        };
        Self::from_private(public, &private)
            .wrap_err_with(|| format!("in the admin's identity {}", path.display()))
    }

    /// an age identity file holding one post-quantum key, whose recipient
    /// must be `public`
    fn from_private(public: Recipient, private: &[u8]) -> eyre::Result<Self> {
        let identity = secret::post_quantum_identity(private)?;
        let found = Recipient::parse(&identity.to_public().to_string())?;
        if found != public {
            bail!(
                "the private key is not the one its .pub file names ({})",
                public.short()
            );
        }
        Ok(Self { public, identity })
    }

    pub fn recipient(&self) -> &Recipient {
        &self.public
    }

    /// the plaintext of an age file, binary or armored
    pub fn decrypt(&self, ciphertext: &[u8]) -> eyre::Result<Zeroizing<Vec<u8>>> {
        secret::decrypt(&self.identity, ciphertext)
    }
}

fn public_path(path: &Path) -> PathBuf {
    let mut file = path.as_os_str().to_owned();
    file.push(".pub");
    PathBuf::from(file)
}

/// `sudo cat <path>`, the terminal inherited so sudo can prompt
async fn sudo_cat(path: &Path) -> eyre::Result<Zeroizing<Vec<u8>>> {
    let output = Command::new("sudo")
        .arg("cat")
        .arg("--")
        .arg(path)
        .stdin(Stdio::inherit())
        .stdout(Stdio::piped())
        .stderr(Stdio::inherit())
        .output()
        .await
        .wrap_err("failed to run sudo")?;
    let private = Zeroizing::new(output.stdout);
    if !output.status.success() {
        bail!("`sudo cat {}` failed ({})", path.display(), output.status);
    }
    Ok(private)
}
