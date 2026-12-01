use super::{keypair, seal, seal_classic};
use crate::bootstrap::secrets::{Header, Stanza, Verdict};

#[test]
fn a_header_counts_its_post_quantum_recipients() {
    let keys: Vec<_> = (0..3).map(|_| keypair().1).collect();
    for count in 1..=3 {
        let wanted: Vec<_> = keys[..count].iter().collect();
        for armored in [false, true] {
            let file = seal(b"secret", &wanted, armored);
            let header = Header::from_reader(&file[..]).unwrap();

            assert_eq!(header.armored, armored);
            assert_eq!(header.post_quantum(), count);
            // age adds one grease stanza to every file it writes
            assert!(header.stanzas.contains(&Stanza::Grease), "{header:?}");
        }
    }
}

#[test]
fn only_the_header_is_read() {
    let (_, key) = keypair();
    let file = seal(b"secret", &[&key], false);
    let end = file
        .windows(4)
        .position(|window| window == b"\n---")
        .unwrap();
    let line_end = end
        + 1
        + file[end + 1..]
            .iter()
            .position(|&byte| byte == b'\n')
            .unwrap();

    let mut cut = file[..=line_end].to_vec();
    cut.extend_from_slice(b"\xff\xfe not a payload");
    let header = Header::from_reader(&cut[..]).unwrap();
    assert_eq!(header.post_quantum(), 1);
}

#[test]
fn as_many_recipients_as_stanzas_is_current_whatever_their_order() {
    let (_, a) = keypair();
    let (_, b) = keypair();
    let header = Header::from_reader(&seal(b"secret", &[&a, &b], true)[..]).unwrap();

    assert_eq!(header.verdict(&[b.clone(), a.clone()]), Verdict::Current);
    // `[ host ] ++ admins` may name a key twice
    assert_eq!(
        header.verdict(&[a.clone(), b.clone(), a.clone()]),
        Verdict::Current
    );
}

#[test]
fn a_recipient_more_or_fewer_is_stale() {
    let (_, a) = keypair();
    let (_, b) = keypair();
    let (_, c) = keypair();
    let header = Header::from_reader(&seal(b"secret", &[&a, &b], false)[..]).unwrap();

    assert_eq!(
        header.verdict(&[a.clone(), b.clone(), c.clone()]),
        Verdict::Stale {
            missing: 1,
            extra: 0
        }
    );
    assert_eq!(
        header.verdict(std::slice::from_ref(&a)),
        Verdict::Stale {
            missing: 0,
            extra: 1
        }
    );
}

#[test]
fn a_classic_recipient_makes_the_file_unreadable() {
    let (_, a) = keypair();
    let header = Header::from_reader(&seal_classic(b"secret")[..]).unwrap();

    let kinds: Vec<&str> = header
        .stanzas
        .iter()
        .filter_map(|stanza| match stanza {
            Stanza::Classic { kind } => Some(kind.as_str()),
            _ => None,
        })
        .collect();
    assert_eq!(kinds, ["X25519", "ssh-ed25519"]);
    let Verdict::Unreadable(why) = header.verdict(std::slice::from_ref(&a)) else {
        panic!("{header:?}");
    };
    assert!(
        why.contains("X25519") && why.contains("post-quantum"),
        "{why}"
    );
}

#[test]
fn what_is_not_an_age_header_is_refused() {
    assert!(Header::from_reader(&b"hello\n"[..]).is_err());
    assert!(Header::from_reader(&b""[..]).is_err());

    let (_, a) = keypair();
    let file = seal(b"secret", &[&a], false);
    let end = file
        .windows(4)
        .position(|window| window == b"\n---")
        .unwrap();
    assert!(Header::from_reader(&file[..end]).is_err());
}

/// `file` with a stanza of `kind` put before its `---` line
fn with_stanza(file: &[u8], kind: &str) -> Vec<u8> {
    let end = file
        .windows(4)
        .position(|window| window == b"\n---")
        .unwrap();
    let mut changed = file[..=end].to_vec();
    changed.extend_from_slice(format!("-> {kind} c29tZQ\nYm9keQ\n").as_bytes());
    changed.extend_from_slice(&file[end + 1..]);
    changed
}

#[test]
fn a_recipient_coeus_does_not_know_makes_the_file_unreadable() {
    let (_, a) = keypair();
    let file = seal(b"secret", &[&a], false);
    for kind in ["piv-p256", "scrypt", "age-plugin-tpm"] {
        let header = Header::from_reader(&with_stanza(&file, kind)[..]).unwrap();

        let Verdict::Unreadable(why) = header.verdict(std::slice::from_ref(&a)) else {
            panic!("{kind}: {header:?}");
        };
        assert!(why.contains(kind), "{why}");
    }
}

#[test]
fn grease_is_not_a_recipient() {
    let (_, a) = keypair();
    let file = with_stanza(&seal(b"secret", &[&a], false), "x7)-grease");
    let header = Header::from_reader(&file[..]).unwrap();

    assert_eq!(header.verdict(std::slice::from_ref(&a)), Verdict::Current);
}
