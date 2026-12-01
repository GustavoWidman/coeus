//! age files opened in memory, the plaintext zeroed on drop

use std::{io::Read, iter};

use age::armor::ArmoredReader;
use eyre::{Result, eyre};
use zeroize::Zeroizing;

/// the one key an age identity file holds: `AGE-SECRET-KEY-PQ-1…`, with
/// `#` comments and blank lines around it, as `age-keygen -pq` writes it
pub fn post_quantum_identity(private: &[u8]) -> Result<age::pq::Identity> {
    let text = std::str::from_utf8(private).map_err(|_| eyre!("not an age identity file"))?;
    let keys: Vec<&str> = text
        .lines()
        .map(str::trim)
        .filter(|line| !line.is_empty() && !line.starts_with('#'))
        .collect();
    let key = match keys.as_slice() {
        [key] if key.starts_with("AGE-SECRET-KEY-PQ-1") => key,
        [first, _, ..] if first.starts_with("AGE-SECRET-KEY-") => {
            return Err(eyre!("an age identity file with exactly one key is needed"));
        }
        _ => {
            return Err(eyre!(
                "a post-quantum age identity (AGE-SECRET-KEY-PQ-1…, `age-keygen -pq`) is needed"
            ));
        }
    };
    key.parse()
        .map_err(|why| eyre!("not a post-quantum age identity: {why}"))
}

/// what opens a secret: an age identity file (post-quantum or X25519), or
/// an unencrypted OpenSSH ed25519 or rsa private key
pub fn identity(private: &[u8]) -> Result<Box<dyn age::Identity + Send + Sync>> {
    if private.starts_with(b"-----BEGIN OPENSSH PRIVATE KEY-----") {
        return ssh_identity(private).map(|identity| Box::new(identity) as _);
    }
    let file = age::IdentityFile::from_buffer(private)
        .map_err(|error| eyre!("not an age identity file: {error}"))?;
    let mut identities = file
        .into_identities()
        .map_err(|error| eyre!("not an age identity file: {error}"))?;
    match (identities.pop(), identities.is_empty()) {
        (Some(identity), true) => Ok(identity),
        (None, _) => Err(eyre!("the age identity file holds no key")),
        (Some(_), false) => Err(eyre!("an age identity file with exactly one key is needed")),
    }
}

/// an unencrypted OpenSSH ed25519 or rsa private key
fn ssh_identity(private: &[u8]) -> Result<age::ssh::Identity> {
    let identity = age::ssh::Identity::from_buffer(private, None)
        .map_err(|error| eyre!("not an ssh private key: {error}"))?;
    match identity {
        age::ssh::Identity::Unencrypted(_) => Ok(identity),
        age::ssh::Identity::Encrypted(_) => Err(eyre!(
            "the key is protected by a passphrase, which coeus does not ask"
        )),
        age::ssh::Identity::Unsupported(_) => Err(eyre!("an ssh-ed25519 or ssh-rsa key is needed")),
    }
}

/// the plaintext of an age file, binary or armored
pub fn decrypt(identity: &dyn age::Identity, ciphertext: &[u8]) -> Result<Zeroizing<Vec<u8>>> {
    let decryptor = age::Decryptor::new(ArmoredReader::new(ciphertext))?;
    let mut reader = decryptor.decrypt(iter::once(identity))?;
    // the plaintext is never longer than the file, so the buffer never
    // grows and leaves no copy behind
    let mut plaintext = Zeroizing::new(Vec::with_capacity(ciphertext.len()));
    reader.read_to_end(&mut plaintext)?;
    Ok(plaintext)
}
