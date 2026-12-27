use crate::{
    client::Targets,
    config::{ClientSettings, HostEntry},
};

#[tokio::test]
async fn stages_a_snapshot_beneath_no_symlink() {
    let tree = tempfile::tempdir().unwrap();
    let status = std::process::Command::new("git")
        .arg("-C")
        .arg(tree.path())
        .args(["init", "--quiet"])
        .status()
        .unwrap();
    assert!(status.success());

    let stage = crate::client::Snapshot::stage(tree.path()).await.unwrap();
    assert_eq!(
        stage.path(),
        std::fs::canonicalize(stage.path()).unwrap(),
        "nix 2.34 will not pack a path beneath a symlink"
    );
}

fn inventory() -> ClientSettings {
    let mut settings = ClientSettings::default();
    for (name, tags) in [
        ("altar", vec!["darwin"]),
        ("lab", vec!["nixos", "canary"]),
        ("oracle-1", vec!["nixos", "server"]),
        ("oracle-2", vec!["nixos", "server"]),
    ] {
        settings.hosts.insert(
            name.parse().unwrap(),
            HostEntry {
                tags: tags.into_iter().map(str::to_owned).collect(),
                ..Default::default()
            },
        );
    }
    settings
}

fn select(expressions: &[&str]) -> eyre::Result<Vec<String>> {
    let expressions: Vec<String> = expressions.iter().map(|value| value.to_string()).collect();
    Ok(Targets::select(&expressions, &inventory())?
        .hosts()
        .iter()
        .map(ToString::to_string)
        .collect())
}

#[test]
fn selects_names_groups_and_exclusions() {
    assert_eq!(
        select(&["@all"]).unwrap(),
        ["altar", "lab", "oracle-1", "oracle-2"]
    );
    assert_eq!(select(&["@server"]).unwrap(), ["oracle-1", "oracle-2"]);
    assert_eq!(
        select(&["@nixos", "!oracle-2"]).unwrap(),
        ["lab", "oracle-1"]
    );
    assert_eq!(select(&["!@nixos"]).unwrap(), ["altar"]);
    assert_eq!(select(&["lab", "altar", "lab"]).unwrap(), ["lab", "altar"]);
}

#[test]
fn reaches_names_outside_the_inventory_and_rejects_unknown_groups() {
    assert_eq!(select(&["desktop-nixos"]).unwrap(), ["desktop-nixos"]);
    assert!(select(&["@nothing"]).is_err());
    assert!(select(&["!@all"]).is_err());
}

mod doctor {
    use crate::{
        client::{Checkup, Severity},
        common::model::{
            Action, DaemonState, Failure, FdaStatus, Follow, Freeze, FreezeId, HostInfo, JobId,
            JobState, JobSummary, MachineView, OrderId, Origin, Outcome, Phase, Pinned, Platform,
            Source, SystemInfo, Timestamp,
        },
    };

    fn view(platform: Platform) -> MachineView {
        MachineView {
            host: HostInfo {
                hostname: "altar".parse().unwrap(),
                platform,
                system: "aarch64-darwin".into(),
                version: "0.2.0".into(),
            },
            system: SystemInfo {
                current: Some(
                    "/nix/store/h0myp2wfggr0x8pfacciv8sfhxyb845d-darwin-system-26.11"
                        .parse()
                        .unwrap(),
                ),
                generation: Some(10),
                pending_boot: false,
                reboot_required: false,
                deployed: None,
                follow: None,
                fda: FdaStatus::Granted,
                checked_at: Timestamp(0),
            },
            daemon: DaemonState::Serving,
            running: None,
            next: None,
            recent: Vec::new(),
            frozen: None,
        }
    }

    #[test]
    fn a_healthy_machine_says_so() {
        let checkup = Checkup::of(&view(Platform::Darwin), "0.2.0");
        assert_eq!(checkup.severity(), Severity::Ok);
    }

    #[test]
    fn missing_full_disk_access_warns_with_the_fix() {
        let mut view = view(Platform::Darwin);
        view.system.fda = FdaStatus::Missing;

        let checkup = Checkup::of(&view, "0.2.0");
        assert_eq!(checkup.severity(), Severity::Warn);
        assert!(
            checkup.findings[0]
                .fix
                .as_ref()
                .unwrap()
                .contains("coeus-launcher")
        );
    }

    #[test]
    fn a_frozen_machine_is_not_said_to_catch_up_on_its_own() {
        let mut view = view(Platform::NixOs);
        view.system.follow = Some(Follow {
            git_ref: "deployed".into(),
            latest: Some(Pinned {
                git_ref: "deployed".into(),
                rev: "caf4e2b9a1d6c3e8f0b2a4c6d8e0f1a3b5c7d9e1".parse().unwrap(),
                committed_at: Timestamp(0),
            }),
            paused: false,
        });
        let titles = |view: &MachineView| {
            let checkup = Checkup::of(view, "0.2.0");
            assert_eq!(checkup.severity(), Severity::Warn);
            let titles = checkup.findings.iter().map(|finding| finding.title.clone());
            titles.collect::<Vec<_>>()
        };
        assert_eq!(
            titles(&view),
            ["behind deployed (caf4e2b), catching up on its own"]
        );

        view.frozen = Some(Freeze {
            id: FreezeId(9),
            by: Origin::Follow,
            reason: Some("benchmarks".into()),
            since: Timestamp(0),
            until: Timestamp(i64::MAX),
        });
        let frozen = titles(&view);
        assert!(frozen[0].starts_with("frozen for another"), "{frozen:?}");
        assert_eq!(
            frozen[1],
            "behind deployed (caf4e2b), catches up once it thaws"
        );
        let fix = Checkup::of(&view, "0.2.0").findings[0].fix.clone();
        assert_eq!(fix.as_deref(), Some("coeus thaw altar"));
    }

    #[test]
    fn version_skew_reboots_and_failures_are_warnings_worst_first() {
        let mut view = view(Platform::NixOs);
        view.system.reboot_required = true;
        view.system.current = None;
        view.recent.push(JobSummary {
            id: JobId(7),
            order: OrderId(1),
            source: Source::Generation(3),
            action: Action::Switch,
            origin: Origin::Follow,
            state: JobState::Finished(Outcome::Failed(Failure::new(Phase::Building, "boom"))),
            ordered_at: Timestamp(0),
            started_at: None,
            finished_at: None,
            toplevel: None,
            attempt: 1,
        });

        let checkup = Checkup::of(&view, "0.3.0");
        let titles: Vec<&str> = checkup
            .findings
            .iter()
            .map(|finding| finding.title.as_str())
            .collect();

        assert_eq!(checkup.findings[0].severity, Severity::Fail);
        assert!(titles.iter().any(|title| title.contains("0.2.0")));
        assert!(titles.iter().any(|title| title.contains("kernel")));
        assert!(
            titles
                .iter()
                .any(|title| title.contains("#7 failed building: boom"))
        );
    }
}

mod tailnet {
    use std::time::{Duration, Instant};

    use crate::{
        client::{Fleet, FleetEvent, Link, Offline, Tailnet, Targets, Unreach},
        common::model::Timestamp,
        config::{ClientSettings, HostEntry, Key},
    };

    /// a tailscale in touch with its coordination server, which sees `gone`
    /// offline since 2026-11-15 23:41 UTC and `here` online
    const CURRENT: &[u8] = br#"{"BackendState":"Running",
        "Self":{"HostName":"altar","DNSName":"altar.tail1.ts.net.","TailscaleIPs":["100.64.0.1"],"Online":true},
        "Peer":{
            "nodekey:a":{"HostName":"desktop","DNSName":"gone.tail1.ts.net.","TailscaleIPs":["100.64.0.2","fd7a::2"],"Online":false,"LastSeen":"2026-11-15T23:41:00Z"},
            "nodekey:b":{"HostName":"here","DNSName":"here.tail1.ts.net.","TailscaleIPs":["100.64.0.3"],"Online":true,"LastSeen":"0001-01-01T00:00:00Z"},
            "nodekey:c":{"HostName":"never","DNSName":"never.tail1.ts.net.","TailscaleIPs":["100.64.0.4"],"Online":false,"LastSeen":"0001-01-01T00:00:00Z"}
        }}"#;

    fn current() -> Tailnet {
        Tailnet::parse(CURRENT).unwrap()
    }

    #[test]
    fn a_peer_is_found_by_its_magicdns_name() {
        let status = br#"{"MagicDNSSuffix":"tail1.ts.net","Peer":{
            "nodekey:a":{"HostName":"localhost","DNSName":"nova.tail1.ts.net.","TailscaleIPs":["100.99.40.45","fd7a::1"]},
            "nodekey:b":{"HostName":"nova","DNSName":"nova-1.tail1.ts.net.","TailscaleIPs":["100.1.2.3"]}
        }}"#;
        let tailnet = Tailnet::parse(status).unwrap();
        assert_eq!(
            tailnet.address("nova").as_deref(),
            Some("100.99.40.45"),
            "MagicDNS's name wins over the machine's own hostname"
        );
        assert_eq!(tailnet.address("lab"), None);
        assert!(Tailnet::parse(b"not json").is_none());
    }

    #[test]
    fn a_machine_the_coordination_server_sees_offline_is_named_by_any_address_coeus_dials() {
        let tailnet = current();
        let last_seen = Some(Timestamp(1_794_786_060_000));
        for host in [
            "gone",
            "GONE",
            "gone.tail1.ts.net",
            "gone.tail1.ts.net.",
            "100.64.0.2",
            "fd7a::2",
        ] {
            assert_eq!(tailnet.offline(host), Some(Offline { last_seen }), "{host}");
        }
        assert_eq!(
            tailnet.offline("never"),
            Some(Offline { last_seen: None }),
            "the zero time means it was never seen"
        );
        assert_eq!(tailnet.offline("here"), None, "online");
        assert_eq!(tailnet.offline("100.64.0.3"), None, "online");
        assert_eq!(tailnet.offline("lab"), None, "not in the tailnet");
        assert_eq!(tailnet.offline("127.0.0.1"), None, "not in the tailnet");
    }

    #[test]
    fn a_tailscale_out_of_touch_with_its_coordination_server_names_nobody_offline() {
        let status = String::from_utf8(CURRENT.to_vec()).unwrap();
        let cut_off = status.replacen(r#""Online":true}"#, r#""Online":false}"#, 1);
        let stopped = status.replace(r#""Running""#, r#""Stopped""#);
        for status in [cut_off, stopped] {
            let tailnet = Tailnet::parse(status.as_bytes()).unwrap();
            assert_eq!(tailnet.offline("gone"), None, "{status}");
        }
        assert_eq!(Tailnet::default().offline("gone"), None);
    }

    #[test]
    fn a_logged_out_tailscale_is_in_trouble_and_has_no_addresses() {
        // tailscale 1.104.6 before its first login, writing every empty list as null
        let status = br#"{"Version":"1.104.6","TUN":true,"BackendState":"NeedsLogin",
            "AuthURL":"","TailscaleIPs":null,
            "Self":{"ID":"","DNSName":"","TailscaleIPs":null,"Online":false,"LastSeen":"0001-01-01T00:00:00Z"},
            "Health":null,"MagicDNSSuffix":"","CurrentTailnet":null,"Peer":null,"User":null}"#;
        let tailnet = Tailnet::parse(status).unwrap();
        assert_eq!(
            tailnet.trouble().as_deref(),
            Some("tailscale is NeedsLogin")
        );
        assert!(tailnet.addresses().is_empty());
        assert_eq!(tailnet.address("lab"), None);
    }

    /// tailscale with `health` as its warnings, `online` as its long poll to
    /// the coordination server
    fn warning(state: &str, online: bool, health: &[&str]) -> Tailnet {
        let status = serde_json::json!({
            "BackendState": state,
            "Self": { "Online": online },
            "Health": health,
        });
        Tailnet::parse(status.to_string().as_bytes()).unwrap()
    }

    #[test]
    fn a_tailscale_cut_off_from_its_coordination_server_or_relays_is_in_trouble() {
        assert_eq!(current().trouble(), None);
        assert_eq!(
            warning("Running", true, &[]).trouble(),
            None,
            "how a healthy tailscale 1.104 reports itself"
        );
        assert_eq!(
            warning("Stopped", true, &[]).trouble().as_deref(),
            Some("tailscale is Stopped")
        );
        assert_eq!(
            warning("Running", false, &[]).trouble().as_deref(),
            Some("tailscale is out of touch with its coordination server")
        );

        // tailscale 1.104's own words, from its health package
        for cut_off in [
            "Unable to connect to the Tailscale coordination server to synchronize the state of \
             your tailnet. Peer reachability might degrade over time.",
            "Tailscale hasn't received a network map from the coordination server in 2m0s.",
            "Tailscale could not connect to any relay server. Check your Internet connection.",
            "Tailscale could not connect to the 'São Paulo' relay server. Your Internet \
             connection might be down, or the server might be temporarily unavailable.",
            "Tailscale hasn't heard from the 'São Paulo' relay server in 1m5s. The server might \
             be temporarily unavailable, or your Internet connection might be down.",
            "Tailscale cannot connect because the network is down. Check your Internet \
             connection.",
        ] {
            let tailnet = warning("Running", true, &["An update is available.", cut_off]);
            assert_eq!(
                tailnet.trouble(),
                Some(format!("tailscale warns: {cut_off}"))
            );
        }

        for harmless in [
            "An update from version 1.104.5 to 1.104.6 is available.",
            "Some peers are advertising routes but --accept-routes is false",
        ] {
            assert_eq!(
                warning("Running", true, &[harmless]).trouble(),
                None,
                "{harmless}"
            );
        }
    }

    #[test]
    fn an_offline_machine_says_when_tailscale_last_saw_it() {
        let seen = Timestamp(1_794_786_060_000);
        let now = seen.after(Duration::from_secs(17 * 3600));
        assert_eq!(
            Offline {
                last_seen: Some(seen)
            }
            .describe(now),
            "offline, tailscale last saw it 17h ago"
        );
        assert_eq!(
            Offline { last_seen: None }.describe(now),
            "offline, as tailscale sees it"
        );
    }

    /// a fleet of one machine, reached at a port that accepts connections
    /// and never says a word, as a machine whose coeusd hangs
    async fn silent(
        address: &str,
        timeout: Duration,
    ) -> (
        Fleet,
        tokio::net::TcpListener,
        crate::common::model::Hostname,
    ) {
        let listener = tokio::net::TcpListener::bind((address, 0)).await.unwrap();
        let mut settings = ClientSettings {
            connect_timeout: timeout,
            ..ClientSettings::default()
        };
        let host = crate::common::model::Hostname::try_from("gone".to_owned()).unwrap();
        settings.hosts.insert(
            host.clone(),
            HostEntry {
                address: Some(address.to_owned()),
                port: Some(listener.local_addr().unwrap().port()),
                ..HostEntry::default()
            },
        );
        let targets = Targets::select(&["gone".to_owned()], &settings).unwrap();
        (
            Fleet::new(settings, Key::generate(), targets),
            listener,
            host,
        )
    }

    #[tokio::test]
    async fn an_offline_machine_fails_without_waiting_out_the_connect_timeout() {
        let (fleet, _listener, host) = silent("127.0.0.1", Duration::from_secs(30)).await;
        let status = String::from_utf8(CURRENT.to_vec())
            .unwrap()
            .replace("100.64.0.2", "127.0.0.1");
        let fleet = fleet.seeing(Tailnet::parse(status.as_bytes()).unwrap());

        let started = Instant::now();
        let error = fleet.connect(&host).await.err().unwrap();
        assert!(
            started.elapsed() < Duration::from_secs(5),
            "{:?}",
            started.elapsed()
        );
        assert_eq!(
            error,
            Unreach::Offline(Offline {
                last_seen: Some(Timestamp(1_794_786_060_000))
            })
        );
    }

    #[tokio::test]
    async fn a_watched_machine_tailscale_sees_offline_is_unreachable_as_offline() {
        let (fleet, _listener, host) = silent("127.0.0.1", Duration::from_secs(30)).await;
        let status = String::from_utf8(CURRENT.to_vec())
            .unwrap()
            .replace("100.64.0.2", "127.0.0.1");
        let mut events = fleet
            .seeing(Tailnet::parse(status.as_bytes()).unwrap())
            .watch();

        let Some(FleetEvent::Link { host: seen, link }) = events.recv().await else {
            panic!("a link event first");
        };
        assert_eq!(seen, host);
        assert_eq!(
            link,
            Link::Unreachable(Unreach::Offline(Offline {
                last_seen: Some(Timestamp(1_794_786_060_000))
            }))
        );
    }

    #[test]
    fn a_connect_turned_away_refuses_and_anything_else_fails() {
        for kind in [
            std::io::ErrorKind::ConnectionRefused,
            std::io::ErrorKind::ConnectionReset,
            std::io::ErrorKind::ConnectionAborted,
        ] {
            assert!(
                matches!(
                    super::super::connect_error(kind.into()),
                    Unreach::Refused(_)
                ),
                "{kind:?}"
            );
        }
        assert!(matches!(
            super::super::connect_error(std::io::ErrorKind::TimedOut.into()),
            Unreach::Failed(_)
        ));
    }

    #[tokio::test]
    async fn a_machine_that_turns_the_connection_away_refuses_it() {
        let (fleet, listener, host) = silent("127.0.0.1", Duration::from_secs(5)).await;
        let hangs_up = tokio::spawn(async move {
            let (socket, _) = listener.accept().await.unwrap();
            drop(socket);
        });
        let error = fleet.connect(&host).await.err().unwrap();
        hangs_up.await.unwrap();
        assert!(
            matches!(&error, Unreach::Refused(detail) if detail.contains("fleet key")),
            "{error:?}"
        );

        let error = fleet.connect(&host).await.err().unwrap();
        assert!(
            matches!(error, Unreach::Refused(_)),
            "nothing listens: {error:?}"
        );
    }

    #[tokio::test]
    async fn a_machine_tailscale_sees_online_gets_the_whole_connect_timeout() {
        let (fleet, _listener, host) = silent("127.0.0.1", Duration::from_millis(300)).await;
        let status = String::from_utf8(CURRENT.to_vec())
            .unwrap()
            .replace("100.64.0.3", "127.0.0.1");
        let fleet = fleet.seeing(Tailnet::parse(status.as_bytes()).unwrap());

        let started = Instant::now();
        let error = fleet.connect(&host).await.err().unwrap();
        assert!(started.elapsed() >= Duration::from_millis(300));
        assert!(error.to_string().starts_with("no answer within"), "{error}");
    }
}
