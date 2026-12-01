//! a machine's age recipient: the public half of its host identity, a
//! hybrid post-quantum ML-KEM-768 + X25519 key, `age1pq1…` as
//! `age-keygen -pq` prints it. every secret is encrypted to recipients of
//! this kind only: an X25519 or ssh recipient opens to whoever can run
//! Shor's algorithm on its public key, and the files are kept for years.

use std::{fmt, str::FromStr};

use eyre::{Report, eyre};
use serde::{Deserialize, Serialize};
use zeroize::Zeroizing;

/// `age1pq1…`, as age writes it, so two spellings of one key are equal
#[derive(Clone, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(try_from = "String", into = "String")]
pub struct Recipient(String);

impl Recipient {
    /// one `age1pq1…` recipient, surrounding whitespace ignored
    pub fn parse(text: &str) -> eyre::Result<Self> {
        let text = text.trim();
        let recipient: age::pq::Recipient = text.parse().map_err(|why| {
            eyre!(
                "not a post-quantum age recipient ({why}): {}",
                abbreviate(text)
            )
        })?;
        Ok(Self(recipient.to_string()))
    }

    /// what age encrypts to
    pub fn age(&self) -> age::pq::Recipient {
        self.0.parse().expect("parsed when made")
    }

    /// `age1pq1qy3z…7mxk`: a whole recipient is 1,960 characters
    pub fn short(&self) -> String {
        abbreviate(&self.0)
    }
}

/// a new identity and its recipient, for a machine that has none
pub struct NewIdentity {
    /// `AGE-SECRET-KEY-PQ-1…`
    pub secret: Zeroizing<String>,
    pub recipient: Recipient,
}

impl NewIdentity {
    pub fn generate() -> Self {
        use age::secrecy::ExposeSecret;

        let identity = age::pq::Identity::generate();
        Self {
            secret: Zeroizing::new(identity.to_string().expose_secret().to_owned()),
            recipient: Recipient(identity.to_public().to_string()),
        }
    }
}

/// the start and the end of a long key, enough to tell two apart by eye
fn abbreviate(text: &str) -> String {
    const SHOWN: usize = 12;
    match text.char_indices().nth(SHOWN * 2 + 1) {
        None => text.to_owned(),
        Some(_) => {
            let head: String = text.chars().take(SHOWN).collect();
            let tail: Vec<char> = text.chars().rev().take(4).collect();
            format!("{head}…{}", tail.into_iter().rev().collect::<String>())
        }
    }
}

impl fmt::Display for Recipient {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.0)
    }
}

impl fmt::Debug for Recipient {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "Recipient({})", self.short())
    }
}

impl FromStr for Recipient {
    type Err = Report;

    fn from_str(text: &str) -> Result<Self, Self::Err> {
        Self::parse(text)
    }
}

impl TryFrom<String> for Recipient {
    type Error = Report;

    fn try_from(text: String) -> Result<Self, Self::Error> {
        Self::parse(&text)
    }
}

impl From<Recipient> for String {
    fn from(recipient: Recipient) -> Self {
        recipient.0
    }
}
