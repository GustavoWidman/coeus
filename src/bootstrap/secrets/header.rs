//! who an age file is encrypted to, read without any key:
//!
//! ```text
//! age-encryption.org/v1
//! -> mlkem768x25519 <encapsulated key>  one stanza per recipient
//! <body>
//! -> 8d-grease …                         random stanzas age adds; not recipients
//! -> ssh-ed25519 <tag> <share>           a classic recipient, which a quantum
//! <body>                                 computer opens from its public key
//! -> piv-p256 …                          a plugin's recipient, which coeus can
//!                                         neither name nor encrypt to
//! --- <mac>
//! <payload>
//! ```
//!
//! a post-quantum stanza names nobody, on purpose: only how many there are
//! can be compared with the recipients. an armored file is the same behind
//! `-----BEGIN AGE ENCRYPTED FILE-----`.

use std::{
    collections::BTreeSet,
    fs::File,
    io::{BufRead, BufReader, Read},
    path::Path,
};

use age::armor::ArmoredReader;
use eyre::{WrapErr, bail, eyre};

use crate::bootstrap::Recipient;

/// the first line of every age file
const VERSION: &str = "age-encryption.org/v1";
/// what an armored file starts with
const ARMOR: &[u8] = b"-----BEGIN AGE ENCRYPTED FILE-----";
/// a header longer than this is not one age wrote; it bounds what a broken
/// file makes coeus read
const LONGEST: u64 = 1 << 20;

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Header {
    pub stanzas: Vec<Stanza>,
    pub armored: bool,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Stanza {
    /// `mlkem768x25519`, a hybrid post-quantum recipient: the only kind
    /// coeus encrypts to
    PostQuantum,
    /// `ssh-ed25519`, `ssh-rsa` or `X25519`: whoever runs Shor's algorithm
    /// on the recipient's public key opens the file
    Classic { kind: String },
    /// `<anything>-grease`, random stanzas age adds: not recipients
    Grease,
    /// a recipient coeus does not know, such as a plugin's or a passphrase:
    /// it cannot tell who it is, nor rekey the file without losing it
    Unknown { kind: String },
}

/// how a file stands against its recipients
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Verdict {
    /// one post-quantum stanza for each recipient, and no other
    Current,
    /// `missing` recipients must be added, `extra` stanzas dropped
    Stale { missing: usize, extra: usize },
    /// a file coeus cannot rekey: not an age file it can read the header
    /// of, or one encrypted to a recipient it cannot keep or open
    Unreadable(String),
}

impl Header {
    /// reads up to the `---` line only; the payload is never read
    pub fn read(path: &Path) -> eyre::Result<Self> {
        let file =
            File::open(path).wrap_err_with(|| format!("failed to open {}", path.display()))?;
        Self::from_reader(file)
            .wrap_err_with(|| format!("failed to read the age header of {}", path.display()))
    }

    /// the header at the start of `input`, binary or armored
    pub fn from_reader(input: impl Read) -> eyre::Result<Self> {
        let mut input = BufReader::new(input);
        let armored = input.fill_buf()?.trim_ascii_start().starts_with(ARMOR);
        let stanzas = if armored {
            stanzas(BufReader::new(ArmoredReader::new(input).take(LONGEST)))?
        } else {
            stanzas(input.take(LONGEST))?
        };
        Ok(Self { stanzas, armored })
    }

    /// against the recipients the contract gives, by count, since a
    /// post-quantum stanza names nobody. duplicates among the recipients
    /// collapse, since `[ host ] ++ admins` may name a key twice. a file
    /// also encrypted to a recipient coeus does not know, or to a classic
    /// one, is unreadable: the first would be lost by a rekey, and an
    /// admin's post-quantum identity cannot open the second
    pub fn verdict(&self, recipients: &[Recipient]) -> Verdict {
        for stanza in &self.stanzas {
            match stanza {
                Stanza::Unknown { kind } => {
                    return Verdict::Unreadable(format!(
                        "it is also encrypted to a {kind} recipient, which coeus cannot keep"
                    ));
                }
                Stanza::Classic { kind } => {
                    return Verdict::Unreadable(format!(
                        "it is encrypted to {kind} recipients, which a quantum computer \
                         opens: rekey it to post-quantum recipients first"
                    ));
                }
                Stanza::PostQuantum | Stanza::Grease => {}
            }
        }
        let wanted = recipients.iter().collect::<BTreeSet<_>>().len();
        let held = self.post_quantum();
        match (wanted.saturating_sub(held), held.saturating_sub(wanted)) {
            (0, 0) => Verdict::Current,
            (missing, extra) => Verdict::Stale { missing, extra },
        }
    }

    /// how many post-quantum recipients the file has
    pub fn post_quantum(&self) -> usize {
        self.stanzas
            .iter()
            .filter(|stanza| **stanza == Stanza::PostQuantum)
            .count()
    }
}

/// the stanzas of a binary header, up to its `---` line
fn stanzas(mut input: impl BufRead) -> eyre::Result<Vec<Stanza>> {
    let mut line = Vec::new();
    if next_line(&mut input, &mut line)? != Some(VERSION) {
        bail!("not an age file: it does not start with {VERSION}");
    }

    let mut stanzas = Vec::new();
    loop {
        let Some(text) = next_line(&mut input, &mut line)? else {
            bail!("the age header ends before its `---` line");
        };
        if text == "---" || text.starts_with("--- ") {
            return Ok(stanzas);
        }
        // a line that is neither a stanza's start nor the end is the body of
        // the stanza before it
        if let Some(args) = text.strip_prefix("-> ") {
            stanzas.push(Stanza::parse(args)?);
        } else if stanzas.is_empty() {
            bail!("the age header has a line outside any stanza");
        }
    }
}

/// the next line without its newline, or `None` at the end
fn next_line<'a>(input: &mut impl BufRead, line: &'a mut Vec<u8>) -> eyre::Result<Option<&'a str>> {
    line.clear();
    if input.read_until(b'\n', line)? == 0 {
        return Ok(None);
    }
    let bytes = line.strip_suffix(b"\n").unwrap_or(line);
    let text = std::str::from_utf8(bytes).map_err(|_| eyre!("the age header is not text"))?;
    Ok(Some(text))
}

impl Stanza {
    /// `<type> <args…>`, what follows `-> `
    fn parse(args: &str) -> eyre::Result<Self> {
        let kind = args.split(' ').next().unwrap_or_default();
        Ok(match kind {
            "mlkem768x25519" => Self::PostQuantum,
            "ssh-ed25519" | "ssh-rsa" | "X25519" => Self::Classic {
                kind: kind.to_owned(),
            },
            kind if kind.ends_with("-grease") => Self::Grease,
            kind => Self::Unknown {
                kind: kind.to_owned(),
            },
        })
    }
}
