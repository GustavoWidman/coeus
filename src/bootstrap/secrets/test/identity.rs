use std::fs;

use tempfile::tempdir;

use super::{keypair, seal, write_identity};
use crate::bootstrap::secrets::{AdminIdentity, Header, generate::ssh_ed25519};

#[tokio::test]
async fn an_identity_file_opens_what_is_sealed_to_it() {
    let directory = tempdir().unwrap();
    let path = write_identity(directory.path(), "host_key");
    let public = AdminIdentity::public(&path).unwrap();
    let identity = AdminIdentity::unlock(&path).await.unwrap();
    assert_eq!(identity.recipient(), &public);

    let (_, other) = keypair();
    for armored in [false, true] {
        let file = seal(b"the plaintext", &[&other, &public], armored);
        assert_eq!(&*identity.decrypt(&file).unwrap(), b"the plaintext");
    }
    let elsewhere = seal(b"the plaintext", &[&other], false);
    assert!(identity.decrypt(&elsewhere).is_err());
}

#[tokio::test]
async fn a_private_key_that_is_not_its_pub_files_is_refused() {
    let directory = tempdir().unwrap();
    let path = write_identity(directory.path(), "host_key");
    let (_, other) = keypair();
    fs::write(directory.path().join("host_key.pub"), format!("{other}\n")).unwrap();

    let error = AdminIdentity::unlock(&path).await.err().unwrap();
    assert!(
        format!("{error:#}").contains("not the one its .pub file names"),
        "{error:#}"
    );
}

#[tokio::test]
async fn an_ssh_host_key_is_no_admin_identity() {
    let directory = tempdir().unwrap();
    let path = directory.path().join("ssh_host_ed25519_key");
    let (private, public) = ssh_ed25519("root@altar").unwrap();
    fs::write(&path, private.as_bytes()).unwrap();
    fs::write(path.with_extension("pub"), format!("{public}\n")).unwrap();

    // its .pub names no post-quantum recipient, so no key is read at all
    let error = AdminIdentity::unlock(&path).await.err().unwrap();
    assert!(
        format!("{error:#}").contains("not a post-quantum age recipient"),
        "{error:#}"
    );

    // nor does a post-quantum .pub make an ssh key its private half
    let (_, recipient) = keypair();
    fs::write(path.with_extension("pub"), format!("{recipient}\n")).unwrap();
    let error = AdminIdentity::unlock(&path).await.err().unwrap();
    assert!(
        format!("{error:#}").contains("post-quantum age identity"),
        "{error:#}"
    );
}

/// an identity and files written by Go's age 1.3.2 (`age-keygen -pq`,
/// `age -R`, `age -a -R`), the age agenix decrypts with on every machine
#[tokio::test]
async fn what_go_age_writes_opens_and_counts() {
    let directory = tempdir().unwrap();
    let path = directory.path().join("host_key");
    fs::write(&path, include_str!("fixtures/go-age.key")).unwrap();
    fs::write(
        directory.path().join("host_key.pub"),
        include_str!("fixtures/go-age.key.pub"),
    )
    .unwrap();
    let identity = AdminIdentity::unlock(&path).await.unwrap();

    let files: [(&[u8], usize, bool); 2] = [
        (include_bytes!("fixtures/go-age.age"), 2, false),
        (include_bytes!("fixtures/go-age.armored.age"), 1, true),
    ];
    for (file, recipients, armored) in files {
        assert_eq!(&*identity.decrypt(file).unwrap(), b"opened by go age 1.3.2");
        let header = Header::from_reader(file).unwrap();
        assert_eq!(header.post_quantum(), recipients);
        assert_eq!(header.armored, armored);
    }
}
