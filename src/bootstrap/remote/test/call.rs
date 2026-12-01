use zeroize::Zeroizing;

use crate::{
    bootstrap::{
        NewIdentity, SshKey,
        remote::{AdoptCall, Call, IdentityLines, Privilege},
    },
    common::model::OrderId,
};

const KEY: &str =
    "ssh-ed25519 AAAAC3NzaC1lZDI1NTE5AAAAIBqyOKVkbPDCemEVQJa2aQiocqctG5AenH2AeYZEHd/L";
const COEUS: &str = "/nix/store/0123456789abcdfghijklmnpqrsvwxyz-coeus-0.2.0";
const SOURCE: &str = "/nix/store/0123456789abcdfghijklmnpqrsvwxyz-source";
const NIX_PATH: &str =
    r#"PATH="/nix/var/nix/profiles/default/bin:/run/current-system/sw/bin:$PATH" exec "$@""#;

fn adopt(install_bootloader: bool, follow: Option<u64>) -> Call {
    adopt_as(false, install_bootloader, follow)
}

fn adopt_as(boot: bool, install_bootloader: bool, follow: Option<u64>) -> Call {
    Call::Adopt(AdoptCall {
        coeus: COEUS.parse().unwrap(),
        source: SOURCE.into(),
        nar_hash: "sha256-AAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAA="
            .parse()
            .unwrap(),
        label: "altar:coeus/bootstrap/nova@a1b2c3d".into(),
        hostname: "nova".parse().unwrap(),
        order: OrderId(0x5f0e_0000_0000_00ff),
        boot,
        install_bootloader,
        follow,
    })
}

fn adopt_status() -> Call {
    Call::AdoptStatus {
        coeus: COEUS.parse().unwrap(),
        nar_hash: "sha256-AAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAA="
            .parse()
            .unwrap(),
        source: SOURCE.into(),
        hostname: "nova".parse().unwrap(),
    }
}

#[test]
fn the_probe_reads_its_script_on_stdin_and_is_told_the_login() {
    let call = Call::Probe {
        login_user: "nixos".into(),
    };
    assert_eq!(call.argv(), ["sh", "-s", "--", "nixos"]);
    assert_eq!(call.stdin(), Some(include_bytes!("../probe.sh").as_slice()));
    assert!(!call.privileged());
}

#[test]
fn adopt_passes_every_flag_and_only_asked_ones() {
    let prefix = [
        "sh",
        "-c",
        NIX_PATH,
        "sh",
        &format!("{COEUS}/bin/coeusd"),
        "adopt",
    ];
    let flags = [
        "--source",
        SOURCE,
        "--nar-hash",
        "sha256-AAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAA=",
        "--label",
        "altar:coeus/bootstrap/nova@a1b2c3d",
        "--hostname",
        "nova",
        "--order",
        "5f0e0000000000ff",
    ];
    let plain: Vec<&str> = prefix.iter().chain(&flags).copied().collect();
    assert_eq!(adopt(false, None).argv(), plain);

    let mut full = plain.clone();
    full.extend(["--install-bootloader", "--follow", "214"]);
    assert_eq!(adopt(true, Some(214)).argv(), full);
    assert!(adopt(true, None).privileged());

    let mut boot = plain.clone();
    boot.extend(["--boot", "--install-bootloader", "--follow", "0"]);
    assert_eq!(adopt_as(true, true, Some(0)).argv(), boot);
}

#[test]
fn the_fleets_coeus_is_built_from_the_shipped_source_with_its_substituters() {
    let call = Call::BuildCoeus {
        source: SOURCE.parse().unwrap(),
        attribute: "nixosConfigurations.nova.config.services.coeus.package".into(),
    };
    let argv = call.argv();
    assert_eq!(argv[..4], ["sh", "-c", NIX_PATH, "sh"]);
    assert_eq!(argv[4], "nix");
    for flag in ["--no-write-lock-file", "--json", "--no-link"] {
        assert!(argv.contains(&flag.to_owned()), "{flag}");
    }
    assert!(
        argv.windows(3)
            .any(|w| w == ["--option", "accept-flake-config", "true"])
    );
    assert!(
        argv.windows(2)
            .any(|w| w == ["--log-format", "internal-json"])
    );
    assert_eq!(
        argv.last().unwrap(),
        &format!("path:{SOURCE}#nixosConfigurations.nova.config.services.coeus.package")
    );
    assert!(call.privileged());
}

#[test]
fn the_identity_is_read_as_the_login_and_written_as_root_from_stdin() {
    let read = Call::ReadRecipient {
        identity: "/etc/age/host_key".into(),
    };
    assert_eq!(read.argv()[3..], ["sh", "/etc/age/host_key"]);
    assert!(!read.privileged());
    assert_eq!(read.stdin(), None);

    let new = NewIdentity::generate();
    let install = Call::InstallIdentity {
        identity: "/etc/age/host_key".into(),
        lines: IdentityLines::from(&new),
    };
    assert_eq!(install.argv()[3..], ["sh", "/etc/age/host_key"]);
    assert!(install.privileged());
    let stdin = String::from_utf8(install.stdin().unwrap().to_vec()).unwrap();
    assert_eq!(
        stdin,
        format!("{}\n{}\n", new.secret.as_str(), new.recipient)
    );
    // the key never reaches argv or a log line
    assert!(!install.argv().concat().contains(new.secret.as_str()));
    assert!(!format!("{install:?}").contains(new.secret.as_str()));
}

#[test]
fn the_session_key_line_carries_its_comment_and_removal_matches_the_key() {
    let key = SshKey::parse(KEY).unwrap();
    let install = Call::InstallSessionKey {
        key: key.clone(),
        host: "nova".parse().unwrap(),
    };
    let argv = install.argv();
    assert_eq!(argv[..2], ["sh", "-c"]);
    assert_eq!(
        argv[3..],
        ["sh", &format!("{KEY} coeus-bootstrap@nova"), KEY]
    );

    let remove = Call::RemoveSessionKey { key }.argv();
    assert_eq!(remove[3..], ["sh", KEY]);
    assert!(install.privileged());
}

#[test]
fn the_rest_are_pinned() {
    assert_eq!(
        Call::RepairNix.argv(),
        ["/nix/nix-installer", "repair", "--no-confirm"]
    );
    assert!(Call::InstallNix.argv()[2].ends_with("| sh -s -- install --no-confirm"));
    assert!(Call::InstallNix.argv()[2].contains("https://install.determinate.systems/nix"));
    assert_eq!(
        Call::HardwareConfig.argv()[4..],
        ["nixos-generate-config", "--show-hardware-config"]
    );
    let status = adopt_status();
    assert_eq!(
        status.argv()[5..],
        [
            "adopt",
            "--status",
            "--nar-hash",
            "sha256-AAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAA=",
            "--source",
            SOURCE,
            "--hostname",
            "nova"
        ]
    );
    assert!(status.privileged());
    assert!(Call::MoveEtcAside.privileged());
    assert!(!Call::Tailscale.privileged());
    assert_eq!(Call::Reboot.argv()[4..], ["systemctl", "reboot"]);
    assert!(Call::Reboot.privileged());
    assert!(Call::Running.argv()[2].contains("/run/current-system"));
    assert!(Call::Running.argv()[2].contains("boot_id"));
    assert!(!Call::Running.privileged());
}

#[test]
fn sudo_wraps_only_privileged_calls_and_reads_its_password_first() {
    let probe = Call::Probe {
        login_user: "nixos".into(),
    };
    let password = Privilege::SudoPassword(Zeroizing::new("hunter2".into()));

    for privilege in [Privilege::Root, Privilege::Sudo, password] {
        assert_eq!(privilege.wrap(&probe), (probe.argv(), None));
    }

    let call = Call::HardwareConfig;
    assert_eq!(Privilege::Root.wrap(&call), (call.argv(), None));

    let (argv, line) = Privilege::Sudo.wrap(&call);
    assert_eq!(argv[..4], ["sudo", "-H", "-n", "--"]);
    assert_eq!(argv[4..], call.argv());
    assert_eq!(line, None);

    let password = Privilege::SudoPassword(Zeroizing::new("hunter2".into()));
    let (argv, line) = password.wrap(&call);
    assert_eq!(argv[..7], ["sudo", "-H", "-k", "-S", "-p", "", "--"]);
    assert_eq!(argv[7..], call.argv());
    assert_eq!(line, Some("hunter2"));
}

/// what the CLI runs on a machine must be what that machine's coeusd takes
#[test]
fn coeusd_parses_every_adopt_it_is_sent() {
    use clap::Parser;

    use crate::cli::daemon::DaemonCLIArgs;

    let status = adopt_status();
    let calls = [
        adopt(false, None),
        adopt(true, Some(214)),
        adopt_as(true, true, Some(0)),
        adopt_as(true, false, None),
        status,
    ];
    for call in calls {
        let argv = call.argv();
        let coeusd = argv
            .iter()
            .position(|word| word.ends_with("/bin/coeusd"))
            .expect("the call runs coeusd");
        DaemonCLIArgs::try_parse_from(&argv[coeusd..])
            .unwrap_or_else(|error| panic!("coeusd refuses {:?}: {error}", &argv[coeusd..]));
    }
}

#[test]
fn the_full_disk_access_pane_opens_for_whoever_sits_at_the_mac() {
    let call = Call::OpenFullDiskAccess {
        launcher: "/Library/Application Support/coeus/coeus-launcher".into(),
    };
    let argv = call.argv();
    assert!(call.privileged(), "launchctl asuser needs root");
    assert!(argv[2].contains("Privacy_AllFiles"), "{argv:?}");
    assert_eq!(
        argv.last().unwrap(),
        "/Library/Application Support/coeus/coeus-launcher"
    );
}

#[test]
fn what_the_machine_runs_is_read_from_its_lines() {
    use crate::bootstrap::remote::Running;

    let system = "/nix/store/0123456789abcdfghijklmnpqrsvwxyz-nixos-system-nixos-25.11";
    let running = Running::parse(&format!(
        "system={system}\nboot=6f1c0a9e-2b4d-4e8f-9a1b-3c5d7e9f0a2b\n"
    ))
    .unwrap();
    assert_eq!(running.system, Some(system.parse().unwrap()));
    assert_eq!(
        running.boot.as_deref(),
        Some("6f1c0a9e-2b4d-4e8f-9a1b-3c5d7e9f0a2b")
    );

    let mac = Running::parse("system=\nboot=\n").unwrap();
    assert_eq!(mac, Running::default(), "an empty key is unknown");
    assert!(Running::parse("system=/etc/static\n").is_err());
}
