//! what a runner's log holds around nix's builds: the flake it fetches, what
//! evaluation warns of, and the activation's own output

use super::{log::Log, nix::Derivation, rng::Rng};
use crate::common::model::{ClosureDiff, JobEvent, Platform, Source, StorePath};

pub const REPOSITORY: &str = "GustavoWidman/nix";

pub fn started(version: &str, attempt: u8) -> JobEvent {
    JobEvent::Started {
        attempt,
        pid: 4242,
        version: version.to_owned(),
    }
}

/// nix fetches the flake, and `pin`, the nixpkgs it names, when the machine
/// does not have it yet
pub fn fetch(log: &mut Log, source: &Source, pin: Option<&str>) {
    match source {
        Source::Git { rev, .. } => log.fetch(&format!(
            "git+ssh://git@github.com/{REPOSITORY}?rev={rev}&shallow=1"
        )),
        Source::Snapshot { label, .. } => {
            log.fetch(&format!("path:/var/lib/coeus/snapshots/{label}"));
        }
        Source::Generation(_) => {}
    }
    if let Some(pin) = pin {
        let url = format!("github:NixOS/nixpkgs/{pin}");
        log.fetch(&format!("github input '{url}'"));
        log.info(&format!("unpacking '{url}' into the Git cache..."));
    }
}

/// nix finds no commit `source` names in the flake's repository
pub fn misses_commit(log: &mut Log, source: &Source) {
    let Source::Git { rev, git_ref } = source else {
        return;
    };
    let git_ref = git_ref.as_deref().unwrap_or("main");
    log.error(&format!(
        "\u{1b}[31;1merror:\u{1b}[0m Cannot find Git revision '{rev}' in ref \
         'refs/heads/{git_ref}' of repository 'ssh://git@github.com/{REPOSITORY}'! Please make \
         sure that the rev exists on the ref you've specified or add allRefs = true; to fetchGit."
    ));
}

/// what evaluating `host`'s system warns of
pub fn evaluate(log: &mut Log, host: &str, platform: Platform) {
    match platform {
        Platform::NixOs => log.warning(&format!(
            "evaluation warning: {host}: `services.resolved.dnssec' is renamed to \
             `services.resolved.settings.Resolve.DNSSEC'"
        )),
        Platform::Darwin => log.warning(
            "evaluation warning: gustavo profile: `programs.git.userName' is renamed to \
             `programs.git.settings.user.name'",
        ),
    }
}

/// evaluation fails on an input no longer in the flake
pub fn misses_input(log: &mut Log, rng: &mut Rng, host: &str, platform: Platform) {
    let source = format!("/nix/store/{}-source", rng.hash());
    let nixpkgs = format!("/nix/store/{}-source", rng.hash());
    let configurations = platform.configurations();
    log.error(&format!(
        "\u{1b}[31;1merror:\u{1b}[0m
       … while evaluating the attribute '{configurations}.{host}.config.system.build.toplevel'
         at {nixpkgs}/lib/modules.nix:359:7:
          358|     options = mapAttrs (n: v: v) options;
          359|       config = mapAttrs (_: v: v.value) declaredConfig;
             |       ^
          360|     }};

       … while evaluating the module argument `inputs' in \"{source}/modules/common/coeus\":

       \u{1b}[31;1merror:\u{1b}[0m attribute 'coeus' missing
       at {source}/modules/common/coeus/default.nix:9:13:
            8|   imports = [
            9|     inputs.coeus.${{class}}.default
             |     ^
           10|   ];"
    ));
}

/// the units and agents a change restarts
fn restarted(diff: &ClosureDiff, platform: Platform) -> Vec<&'static str> {
    const UNITS: [(&str, &str, &str); 8] = [
        ("caddy", "caddy.service", ""),
        ("cloudflared", "cloudflared-tunnel.service", ""),
        ("coeusd", "coeusd.service", "org.nixos.coeusd"),
        ("forgejo", "forgejo.service", ""),
        ("grafana", "grafana.service", ""),
        ("nix", "nix-daemon.service", "org.nixos.nix-daemon"),
        ("openssl", "sshd.service", ""),
        ("tailscale", "tailscaled.service", "org.nixos.tailscaled"),
    ];
    let changed = |name: &str| diff.changes.iter().any(|change| change.name == name);
    UNITS
        .iter()
        .filter(|(name, ..)| changed(name))
        .map(|(_, unit, agent)| match platform {
            Platform::NixOs => *unit,
            Platform::Darwin => *agent,
        })
        .filter(|name| !name.is_empty())
        .collect()
}

/// what activating a system prints. `refused` is a unit that does not start
pub fn activate(
    log: &mut Log,
    platform: Platform,
    diff: &ClosureDiff,
    generation: u32,
    refused: Option<&str>,
) {
    let restarted = restarted(diff, platform);
    match platform {
        Platform::NixOs => {
            log.output("activating the configuration...");
            log.output(&format!(
                "[agenix] creating new generation in /run/agenix.d/{}",
                generation % 40 + 1
            ));
            log.output("[agenix] decrypting secrets...");
            log.output("[agenix] symlinking new secrets to /run/agenix...");
            log.output("[agenix] chowning...");
            log.output("setting up /etc...");
            log.output("reloading user units for gustavo...");
            log.output("restarting sysinit-reactivation.target");
            log.output("reloading the following units: dbus.service");
            if !restarted.is_empty() {
                log.output(&format!(
                    "restarting the following units: {}",
                    restarted.join(", ")
                ));
            }
            if let Some(unit) = refused {
                log.output(&format!(
                    "Job for {unit} failed because the control process exited with error code."
                ));
                log.output(&format!(
                    "See \"systemctl status {unit}\" and \"journalctl -xeu {unit}\" for details."
                ));
                log.output(&format!("warning: the following units failed: {unit}"));
                log.output(&format!(
                    "× {unit}\n     Loaded: loaded (/etc/systemd/system/{unit}; enabled; preset: ignored)\n     Active: failed (Result: exit-code)\n    Process: 20418 ExecStart (code=exited, status=1/FAILURE)"
                ));
            }
        }
        Platform::Darwin => {
            for step in [
                "setting up groups...",
                "setting up users...",
                "setting up /Applications/Nix Apps...",
                "setting up pam...",
                "applying patches...",
                "setting up /etc...",
                "system defaults...",
                "user defaults...",
                "setting up launchd services...",
            ] {
                log.output(step);
            }
            for agent in &restarted {
                log.output(&format!("reloading service {agent}"));
            }
            for step in [
                "configuring networking...",
                "Activating home-manager configuration for gustavo",
                "Starting Home Manager activation",
                "Activating checkFilesChanged",
                "Activating checkLinkTargets",
                "Activating writeBoundary",
                "Activating installPackages",
                "Activating linkGeneration",
                "Cleaning up orphan links from /Users/gustavo",
                "Creating home file links in /Users/gustavo",
                "Activating onFilesChange",
                "Activating setupLaunchAgents",
            ] {
                log.output(step);
            }
        }
    }
}

/// the program that activates `system`
pub fn activator(system: &StorePath, platform: Platform) -> String {
    match platform {
        Platform::NixOs => format!("{system}/bin/switch-to-configuration"),
        Platform::Darwin => format!("{system}/activate"),
    }
}

/// the last derivation of a system, which nix builds once it has the rest
pub fn joined(system: &StorePath, drv: &StorePath) -> Derivation {
    Derivation {
        name: system.name().to_owned(),
        drv: drv.to_string(),
        output: system.to_string(),
        lines: Vec::new(),
    }
}
