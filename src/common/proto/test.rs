use std::time::Duration;

use crate::common::{
    model::{
        Action, FreezeId, FreezeReport, JobId, JobSelector, NixOptions, Order, OrderId, Origin,
        Source, Timestamp, Vitals,
    },
    proto::envelope::PacketEnvelope,
};

use super::*;

#[test]
fn packet_round_trips_with_stable_kind() {
    let packet = Packet::from(ResolveRequest {
        git_ref: "main".into(),
    });

    assert_eq!(packet.kind(), 0x0105);

    let encoded = postcard::to_stdvec(&packet).unwrap();
    assert_eq!(
        encoded,
        vec![0x85, 0x02, 0x05, 0x04, b'm', b'a', b'i', b'n']
    );

    let Packet::ResolveRequest(request) = postcard::from_bytes(&encoded).unwrap() else {
        panic!("decoded the wrong packet variant");
    };
    assert_eq!(request.git_ref, "main");
}

#[test]
fn packet_envelope_round_trips() {
    let envelope = PacketEnvelope::new(Packet::from(WatchRequest { follow: true }));

    let encoded = postcard::to_stdvec(&envelope).unwrap();
    let decoded: PacketEnvelope = postcard::from_bytes(&encoded).unwrap();
    decoded.validate().unwrap();

    assert_eq!(decoded.packet.kind(), 0x0200);
}

#[test]
fn vitals_and_commits_have_stable_kinds() {
    let rev = "caf4e2b9a1d6c3e8f0b2a4c6d8e0f1a3b5c7d9e1".parse().unwrap();
    let vitals = Vitals {
        at: Timestamp(1),
        cpu: 0.5,
        cores: 8,
        memory_used: 1,
        memory_total: 2,
        disk_used: 3,
        disk_total: 4,
        booted_at: Timestamp(0),
    };
    let packets: [(Packet, u16); 4] = [
        (CommitsRequest { rev, limit: 1 }.into(), 0x0210),
        (CommitsResponse { commits: vec![] }.into(), 0x0211),
        (VitalsRequest {}.into(), 0x0304),
        (VitalsResponse { vitals }.into(), 0x0305),
    ];

    for (packet, kind) in packets {
        let encoded = postcard::to_stdvec(&packet).unwrap();
        let decoded: Packet = postcard::from_bytes(&encoded).unwrap();
        assert_eq!((packet.kind(), decoded.kind()), (kind, kind));
    }
}

#[test]
fn freezing_and_thawing_have_stable_kinds() {
    let packets: [(Packet, u16); 5] = [
        (freeze().into(), 0x0109),
        (extend().into(), 0x010a),
        (
            FreezeResponse {
                report: FreezeReport::Gone,
            }
            .into(),
            0x010b,
        ),
        (ThawRequest { id: None }.into(), 0x010c),
        (ThawResponse { lifted: None }.into(), 0x010d),
    ];

    for (packet, kind) in packets {
        let encoded = postcard::to_stdvec(&packet).unwrap();
        let decoded: Packet = postcard::from_bytes(&encoded).unwrap();
        assert_eq!((packet.kind(), decoded.kind()), (kind, kind));
    }
}

fn freeze() -> FreezeRequest {
    FreezeRequest {
        id: FreezeId(9),
        by: Origin::Follow,
        reason: Some("benchmarks".into()),
        lasts: Duration::from_secs(3600),
    }
}

fn extend() -> ExtendRequest {
    ExtendRequest {
        id: Some(FreezeId(9)),
        lasts: Duration::from_secs(3600),
    }
}

#[test]
fn rejects_unknown_packet_kinds() {
    let encoded = [0xff, 0x7f, 0x00];
    assert!(postcard::from_bytes::<Packet>(&encoded).is_err());
}

#[test]
fn daemons_that_cannot_draw_still_read_an_attach_request() {
    let envelope = PacketEnvelope::new(Packet::from(AttachRequest {
        job: JobSelector::Id(JobId(6)),
        from: 42,
        terminal: Some(TerminalSize {
            columns: 140,
            rows: 40,
        }),
    }));
    let encoded = postcard::to_stdvec(&envelope).unwrap();

    let (version, kind, payload): (u8, u16, Vec<u8>) = postcard::from_bytes(&encoded).unwrap();
    assert_eq!((version, kind), (PROTOCOL_VERSION, 0x0202));

    let request: (JobSelector, u64) = postcard::from_bytes(&payload).unwrap();
    assert_eq!(request, (JobSelector::Id(JobId(6)), 42));
}

#[test]
fn a_read_only_key_may_watch_and_read_but_never_make_the_daemon_work() {
    let terminal = TerminalSize {
        columns: 80,
        rows: 24,
    };
    let order = Order {
        id: OrderId(1),
        source: Source::Generation(3),
        action: Action::Switch,
        options: NixOptions::default(),
        origin: Origin::Follow,
        now: false,
    };
    let table: Vec<(Packet, bool)> = vec![
        (WatchRequest { follow: false }.into(), true),
        (WatchRequest { follow: true }.into(), true),
        (HistoryRequest { limit: 10 }.into(), true),
        (GenerationsRequest {}.into(), true),
        (VitalsRequest {}.into(), true),
        (
            CommitsRequest {
                rev: "caf4e2b9a1d6c3e8f0b2a4c6d8e0f1a3b5c7d9e1".parse().unwrap(),
                limit: 10,
            }
            .into(),
            true,
        ),
        (
            AttachRequest {
                job: JobSelector::Current,
                from: 0,
                terminal: None,
            }
            .into(),
            true,
        ),
        (
            AttachRequest {
                job: JobSelector::Current,
                from: 0,
                terminal: Some(terminal),
            }
            .into(),
            false,
        ),
        (AttachResize { size: terminal }.into(), false),
        (DeployRequest { order }.into(), false),
        (
            CancelRequest {
                job: JobSelector::Current,
            }
            .into(),
            false,
        ),
        (
            ResolveRequest {
                git_ref: "main".into(),
            }
            .into(),
            false,
        ),
        (CatchUpRequest {}.into(), false),
        (freeze().into(), false),
        (extend().into(), false),
        (ThawRequest { id: None }.into(), false),
        (RebootRequest {}.into(), false),
        (
            UploadBegin {
                nar_hash: format!("sha256-{}", "A".repeat(44)).parse().unwrap(),
                size: 0,
            }
            .into(),
            false,
        ),
        (UploadChunk { data: vec![0] }.into(), false),
        (HelloRequest {}.into(), false),
        (HelloFinished { compatible: true }.into(), false),
        (
            Error {
                message: "no".into(),
            }
            .into(),
            false,
        ),
        (Ack {}.into(), false),
    ];

    for (packet, allowed) in &table {
        assert!(Role::Full.allows(packet), "{:#06x}", packet.kind());
        assert_eq!(
            Role::Read.allows(packet),
            *allowed,
            "a read-only key sending {:#06x}",
            packet.kind()
        );
    }
}
