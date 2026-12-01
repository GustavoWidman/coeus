//! age files made by the age crate, for keys made on the spot

mod generate;
mod header;
mod identity;
mod seal;

use std::{io::Write, path::Path};

use age::armor::{ArmoredWriter, Format};

use super::AdminIdentity;
use crate::bootstrap::{NewIdentity, Recipient};

/// a new post-quantum identity: its identity file, as `age-keygen -pq`
/// writes it, and its recipient
fn keypair() -> (String, Recipient) {
    let new = NewIdentity::generate();
    let file = format!(
        "# created: 2026-12-01T10:00:00-03:00\n# public key: {}\n{}\n",
        new.recipient,
        new.secret.as_str()
    );
    (file, new.recipient)
}

/// `plaintext` encrypted the way `age -R` would
fn seal(plaintext: &[u8], recipients: &[&Recipient], armored: bool) -> Vec<u8> {
    let recipients: Vec<age::pq::Recipient> = recipients.iter().map(|key| key.age()).collect();
    write(
        age::Encryptor::with_recipients(
            recipients
                .iter()
                .map(|recipient| recipient as &dyn age::Recipient),
        )
        .unwrap(),
        plaintext,
        armored,
    )
}

/// `plaintext` encrypted to an X25519 and an ssh-ed25519 recipient, as
/// files were before post-quantum keys
#[allow(deprecated)]
fn seal_classic(plaintext: &[u8]) -> Vec<u8> {
    let x25519 = age::x25519::Identity::generate().to_public();
    let (_, public) = super::generate::ssh_ed25519("root@old").unwrap();
    let ssh: age::ssh::Recipient = public.parse().unwrap();
    write(
        age::Encryptor::with_recipients(
            [&x25519 as &dyn age::Recipient, &ssh as &dyn age::Recipient].into_iter(),
        )
        .unwrap(),
        plaintext,
        false,
    )
}

fn write(encryptor: age::Encryptor, plaintext: &[u8], armored: bool) -> Vec<u8> {
    let format = if armored {
        Format::AsciiArmor
    } else {
        Format::Binary
    };
    let mut file = Vec::new();
    let mut writer = encryptor
        .wrap_output(ArmoredWriter::wrap_output(&mut file, format).unwrap())
        .unwrap();
    writer.write_all(plaintext).unwrap();
    writer.finish().unwrap().finish().unwrap();
    file
}

/// an admin whose identity is a readable age identity file in `directory`
async fn admin(directory: &Path, name: &str) -> AdminIdentity {
    let path = write_identity(directory, name);
    AdminIdentity::unlock(&path).await.unwrap()
}

/// writes `<name>` and `<name>.pub` and returns the identity's path
fn write_identity(directory: &Path, name: &str) -> std::path::PathBuf {
    let (private, public) = keypair();
    let path = directory.join(name);
    std::fs::write(&path, private.as_bytes()).unwrap();
    std::fs::write(directory.join(format!("{name}.pub")), format!("{public}\n")).unwrap();
    path
}
