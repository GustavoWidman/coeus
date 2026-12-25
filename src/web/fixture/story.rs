//! what the simulated fleet did in the weeks before the timeline starts, as
//! tables: its machines, the commits of its flake and what each changes, and
//! what was ordered. times are Brazil's, where it is 12:00 on 11-17 as the
//! timeline starts.

use crate::common::model::Platform;

/// a machine of the fleet as the timeline starts
pub struct Machine {
    pub name: &'static str,
    pub platform: Platform,
    pub system: &'static str,
    /// the newest generation of its system profile
    pub generation: u32,
    /// the last job it finished
    pub job: u64,
    /// when it last booted
    pub booted: &'static str,
    /// seconds a flake takes it to evaluate
    pub evaluates: f64,
}

pub const MACHINES: [Machine; 6] = [
    Machine {
        name: "altar",
        platform: Platform::Darwin,
        system: "aarch64-darwin",
        generation: 412,
        job: 42,
        booted: "11-02 08:12",
        evaluates: 7.0,
    },
    Machine {
        name: "desktop-nixos",
        platform: Platform::NixOs,
        system: "x86_64-linux",
        generation: 1366,
        job: 88,
        booted: "11-16 19:05",
        evaluates: 11.0,
    },
    Machine {
        name: "lab",
        platform: Platform::NixOs,
        system: "x86_64-linux",
        generation: 1371,
        job: 60,
        booted: "11-14 23:48",
        evaluates: 21.0,
    },
    Machine {
        name: "laptop-mac",
        platform: Platform::Darwin,
        system: "aarch64-darwin",
        generation: 388,
        job: 36,
        booted: "11-09 09:30",
        evaluates: 8.0,
    },
    Machine {
        name: "oracle-1",
        platform: Platform::NixOs,
        system: "aarch64-linux",
        generation: 804,
        job: 24,
        booted: "11-14 13:20",
        evaluates: 14.0,
    },
    Machine {
        name: "oracle-2",
        platform: Platform::NixOs,
        system: "aarch64-linux",
        generation: 798,
        job: 31,
        booted: "11-17 10:31",
        evaluates: 14.0,
    },
];

/// the flake's commits, oldest first: when | hash | branch | subject, each
/// followed by what it changes, as `machines: package before > after MiB`.
/// `-` is a package that comes or goes. `nixpkgs` names the pin systems are
/// called by, `servers` are all but the desktop that run NixOS, and a commit that
/// changes `nothing` builds the same systems
pub const COMMITS: &str = "
10-18 20:11 | 9f41d7c | main | flake: start from nixpkgs 25.11
  nixpkgs 20261012.4b1f0ad
10-19 21:02 | 1c7b0de | main | zsh: keep history per directory
10-20 22:31 | e36a5f8 | main | lab: watch disks with smartd
  lab: smartmontools - > 7.4 3.1
10-22 05:09 | a1d9f03 | flake-update | flake: update inputs
  nixpkgs 20261021.d10c5be
  all: git 2.46.1 > 2.46.2 0.0
10-22 20:45 | 07bd92c | main | caddy: serve grafana under its own name
10-23 21:50 | d85f1e6 | main | backups: prune restic snapshots weekly
  lab+desktop-nixos: restic 0.17.1 > 0.17.3 0.2
10-25 05:08 | f3308ce | flake-update | flake: update inputs
  nixpkgs 20261024.93e7a02
  all: git 2.46.1 > 2.46.2 0.0; curl 8.10.1 > 8.11.0 0.1
10-25 17:22 | 5a0c3e1 | main | oracle-1: join the fleet
10-26 19:40 | b91d44f | main | coeus: ask machines for jobs they missed
10-27 13:58 | 3b1e9d4 | main | coeus: 0.3.4
  all: coeusd 0.3.3 > 0.3.4 0.1
10-28 05:09 | c7e2a90 | flake-update | flake: update inputs
  nixpkgs 20261027.5e1d2c8
  all: nix 2.24.9 > 2.24.10 0.1; git 2.46.1 > 2.46.2 0.0
  servers: linux 6.12.4 > 6.12.5 0.1
  desktop-nixos: linux-zen 6.12.4 > 6.12.5 0.1
  nixos: systemd 256.6 > 256.7 0.0; openssl 3.3.0 > 3.3.1 0.0
10-28 20:57 | 8d2f7a6 | main | neovim: pick files with snacks instead of telescope
  altar+desktop-nixos: vimplugin-snacks.nvim - > 2.11.0 0.9; vimplugin-telescope.nvim 0.1.8 > - -0.4
10-28 21:24 | c41b90e | main | desktop: pin the greeter to the left monitor
10-29 20:02 | f6e7d18 | main | tailscale: 1.76.6
  all: tailscale 1.76.1 > 1.76.6 0.0
10-30 23:21 | 0aa94c7 | main | flake: update inputs (#58)
  nixpkgs 20261027.5e1d2c8
  all: nix 2.24.9 > 2.24.10 0.1; git 2.46.1 > 2.46.2 0.0
  servers: linux 6.12.4 > 6.12.5 0.1
  desktop-nixos: linux-zen 6.12.4 > 6.12.5 0.1
  nixos: systemd 256.6 > 256.7 0.0; openssl 3.3.0 > 3.3.1 0.0
  lab+desktop-nixos: zfs-kernel 2.2.5 > 2.2.6 0.0
  desktop-nixos: firefox 131.0.3 > 132.0 1.2; mesa 24.2.6 > 24.2.7 0.0
  lab: grafana 11.2.2 > 11.3.0 6.8; python3.11 3.11.9 > 3.11.10 0.0
10-31 16:11 | e93c5b2 | main | fonts: monaspace everywhere a terminal runs
  altar+desktop-nixos+laptop-mac: monaspace - > 1.101 61.3
11-01 05:10 | 64bf1d2 | flake-update | flake: update inputs
  nixpkgs 20261031.0c84e6f
  altar+desktop-nixos+lab: python3.12-pgspecial 2.1.2 > 2.1.3 0.0
11-02 21:50 | 71d8fe0 | main | lab: give postgres its own dataset
11-02 22:09 | b50e6ad | main | zfs: scrub once a month
11-03 05:10 | 9ce0732 | flake-update | flake: update inputs
  nixpkgs 20261102.7a9b3d4
  altar+desktop-nixos+lab: python3.12-pgspecial 2.1.2 > 2.1.3 0.0
11-03 21:33 | 2f84c9a | main | pgcli: hold pgspecial at 2.1.2 until its tests pass
11-04 20:12 | 96ab1d3 | main | ssh: accept only keys that live in hardware
11-04 20:47 | d7c05f4 | main | fish: complete coeus's machines
11-05 05:10 | 18a6bb7 | flake-update | flake: update inputs
  nixpkgs 20261104.c2f8e15
  all: curl 8.10.1 > 8.11.0 0.1
11-05 22:58 | 4e19b8c | main | coeus: 0.3.5
  all: coeusd 0.3.4 > 0.3.5 0.1
11-06 20:55 | a2f6d07 | main | alertmanager: page only for what is down
11-07 05:11 | 5b70fe4 | flake-update | flake: update inputs
  nixpkgs 20261106.b6d0a37
  all: curl 8.10.1 > 8.11.0 0.1
  servers: linux 6.12.5 > 6.12.7 0.1
  desktop-nixos: linux-zen 6.12.5 > 6.12.7 0.1
  nixos: systemd 256.7 > 256.8 0.0
11-07 15:20 | c8b37e5 | main | flake: update inputs (#62)
  nixpkgs 20261106.b6d0a37
  all: curl 8.10.1 > 8.11.0 0.1
  servers: linux 6.12.5 > 6.12.7 0.1
  desktop-nixos: linux-zen 6.12.5 > 6.12.7 0.1
  nixos: systemd 256.7 > 256.8 0.0
  altar+desktop-nixos: neovim 0.10.1 > 0.10.2 0.1
  desktop-nixos: firefox 132.0 > 132.0.1 0.0; mesa 24.2.7 > 24.2.8 0.0
  lab: grafana 11.3.0 > 11.3.1 0.1; rustc 1.82.0 > 1.83.0 9.4
  laptop-mac: ffmpeg 7.0.1 > 7.0.2 0.1
11-09 05:11 | e2c41a8 | flake-update | flake: update inputs
  nixpkgs 20261108.1f5e9cb
  servers: linux 6.12.7 > 6.12.8 0.1
  desktop-nixos: linux-zen 6.12.7 > 6.12.8 0.1
11-09 22:16 | 13fd6a9 | main | forgejo: mirror the flake every hour
  lab: forgejo - > 9.0.2 121.7
11-10 20:31 | 6b92e4f | main | forgejo: sign in with tailscale
11-10 21:06 | e5a07c3 | main | lab: let the tunnel reach forgejo
  lab: cloudflared - > 2024.11.1 41.2
11-11 05:12 | 07dfa36 | flake-update | flake: update inputs
  nixpkgs 20261110.e80b2f6
  servers: linux 6.12.7 > 6.12.8 0.1
  desktop-nixos: linux-zen 6.12.7 > 6.12.8 0.1
11-11 20:25 | 90d4b1e | main | coeus: 0.3.6
  all: coeusd 0.3.5 > 0.3.6 0.1
11-12 22:41 | 7fe3a58 | main | grafana: chart how long deployments take
11-13 05:12 | 3a95c0e | flake-update | flake: update inputs
  nixpkgs 20261112.38d7c4a
  all: curl 8.11.0 > 8.11.1 0.0
  servers: linux 6.12.7 > 6.12.8 0.1
  desktop-nixos: linux-zen 6.12.7 > 6.12.8 0.1
11-14 11:40 | b8215cd | main | flake: update inputs (#65)
  nixpkgs 20261112.38d7c4a
  all: curl 8.11.0 > 8.11.1 0.0
  servers: linux 6.12.7 > 6.12.8 0.1
  desktop-nixos: linux-zen 6.12.7 > 6.12.8 0.1
  desktop-nixos: firefox 132.0.1 > 132.0.2 0.0
11-14 12:10 | 0c4e8f1 | main | oracle: swap on zram
11-15 05:12 | d4c8e67 | flake-update | flake: update inputs
  nixpkgs 20261114.7c6f4e1
  all: git 2.46.2 > 2.47.0 0.1
11-15 11:51 | a90de13 | main | readme: how to add a machine
  nothing
11-16 11:24 | f4b09c3 | main | ci: deploy to every machine at once
11-16 11:31 | b71c2f9 | main | flake: shorten the name of coeus's input
11-16 11:46 | c02d5ea | main | ci: a canary first, then the rest in waves
11-16 11:49 | 4d7ab26 | main | flake: call coeus's input by its name again
11-16 11:57 | e04b7d2 | main | coeus: 0.4.0
  all: coeusd 0.3.6 > 0.4.0 0.2
11-17 05:12 | 6d13b0a | flake-update | flake: update inputs
  nixpkgs 20261114.7c6f4e1
  all: nix 2.24.10 > 2.24.11 0.1; git 2.46.2 > 2.47.0 0.0
11-17 09:41 | 91f0e2a | main | flake: update inputs (#67)
  nixpkgs 20261114.7c6f4e1
  mac: nix 2.24.10 > 2.24.11 0.1; git 2.46.2 > 2.47.0 0.0
  laptop-mac: ffmpeg 7.0.2 > 7.1 4.8
11-17 10:26 | b03d7fa | main | nixos: linux 6.12.9 and systemd 257
  nixos: systemd 256.8 > 257.2 1.3
  servers: linux 6.12.8 > 6.12.9 0.4; openssl 3.3.1 > 3.3.2 0.0
  lab+desktop-nixos: zfs-kernel 2.2.6 > 2.2.7 0.3
  desktop-nixos: linux-zen 6.12.8 > 6.13 0.4; mesa 24.2.8 > 24.3.1 3.4; firefox 132.0.2 > 133.0 1.9
11-17 11:17 | e8814c6 | main | coeus: 0.4.1
  all: coeusd 0.4.0 > 0.4.1 0.1
  lab: rustc 1.83.0 > 1.84.0 12.1; python3.11 3.11.10 > - -48.2; python3.12 - > 3.12.7 51.6
11-17 11:50:48 | 2cbe6da | main | macs: ghostty for a terminal
  mac: nix 2.24.11 > 2.25.3 0.6; git 2.47.0 > 2.47.1 0.0; ghostty - > 1.0.1 38.4
  altar: neovim 0.10.2 > 0.10.3 0.1
  oracle-1: tailscale 1.76.6 > 1.78.1 2.2
";

/// the commits that call coeus's input by a name no module uses, so no machine
/// evaluates
pub const MISNAMED: [&str; 2] = ["b71c2f9", "c02d5ea"];

/// the kernel zfs has no module for, and the pgspecial whose tests fail
pub const NO_MODULE: (&str, &str) = ("linux-zen", "6.13");
pub const NO_TESTS: (&str, &str) = ("python3.12-pgspecial", "2.1.3");

/// what was ordered, oldest first: when | action | source | origin |
/// machines, each with the seconds its job ran. `>` ends a wave, a job not
/// told otherwise succeeded, and `@` names when its runner started. `back`
/// is the generation before the one a machine is on
pub const ORDERS: &str = "
10-19 21:10 | switch | main@1c7b0de | actions · deploy #1071 | lab 212 > desktop-nixos 148, oracle-2 66 boot > altar 41, laptop-mac 52
10-20 22:40 | switch | main@e36a5f8 | actions · deploy #1074 | lab 198 > desktop-nixos 131, oracle-2 61 boot > altar 39
10-21 09:14 | switch | deployed@e36a5f8 | catch-up | laptop-mac 48
10-22 05:14 | build | flake-update@a1d9f03 | actions · preview #56 | altar 302, desktop-nixos 911, lab 743
10-22 20:52 | switch | main@07bd92c | actions · deploy #1079 | lab 187 > desktop-nixos 133, oracle-2 64 boot > altar 38, laptop-mac 49
10-23 21:58 | switch | main@d85f1e6 | actions · deploy #1083 | lab 194 > desktop-nixos 140, oracle-2 63 boot > altar 40
10-24 13:06 | switch | deployed@d85f1e6 | catch-up | laptop-mac 51
10-25 05:13 | build | flake-update@f3308ce | actions · preview #57 | altar 288, desktop-nixos 874, lab 702
10-25 17:30 | switch | main@5a0c3e1 | actions · deploy #1089 | lab 201 > desktop-nixos 129, oracle-2 62 boot > altar 37, laptop-mac 50
10-26 21:40 | switch | main@b91d44f | gustavo@altar | oracle-1 341
10-27 14:05 | switch | main@3b1e9d4 | actions · deploy #1096 | oracle-1 94 > desktop-nixos 152, lab 233, oracle-2 70 boot > altar 58
10-27 19:48 | switch | deployed@3b1e9d4 | catch-up | laptop-mac 66
10-28 05:14 | build | flake-update@c7e2a90 | actions · preview #58 | altar 412, desktop-nixos 1286, lab 1044
10-28 21:32 | switch | main@c41b90e | actions · deploy #1099 | oracle-1 61 > desktop-nixos 144, lab 171, oracle-2 58 boot > altar 63, laptop-mac 57
10-29 20:11 | switch | main@f6e7d18 | actions · deploy #1103 | oracle-1 83 > desktop-nixos 139, lab 186, oracle-2 75 boot > altar 52
10-30 11:20 | switch | deployed@f6e7d18 | catch-up | laptop-mac 55
10-30 23:47 | switch | main@0aa94c7 | actions · deploy #1107 | oracle-1 412 > desktop-nixos 688, lab 904, oracle-2 391 boot > altar 171
10-31 10:02 | switch | deployed@0aa94c7 | catch-up | laptop-mac 196
10-31 16:20 | switch | main@e93c5b2 | actions · deploy #1110 | oracle-1 59 > desktop-nixos 151, lab 168, oracle-2 57 boot > altar 74, laptop-mac 81
11-01 05:14 | build | flake-update@64bf1d2 | actions · preview #59 | altar 254 failed pgspecial, desktop-nixos 361 failed pgspecial, lab 418 failed pgspecial
11-01 10:12 | test | snapshot 52c1d9e | gustavo@desktop-nixos | desktop-nixos 63
11-02 22:18 | switch | main@b50e6ad | actions · deploy #1118 | oracle-1 60 > desktop-nixos 143, lab 214, oracle-2 61 boot > altar 41
11-03 05:14 | build | flake-update@9ce0732 | actions · preview #60 | altar 231 failed pgspecial, desktop-nixos 344 failed pgspecial, lab 397 failed pgspecial
11-03 12:31 | switch | deployed@b50e6ad | catch-up | laptop-mac 47
11-03 21:40 | switch | main@2f84c9a | actions · deploy #1121 | oracle-1 58 > desktop-nixos 141, lab 173, oracle-2 60 boot > altar 44, laptop-mac 49
11-04 20:55 | switch | main@d7c05f4 | actions · deploy #1125 | oracle-1 62 > desktop-nixos 146, lab 178, oracle-2 63 boot > altar 45
11-05 05:14 | build | flake-update@18a6bb7 | actions · preview #61 | altar 336, desktop-nixos 742, lab 688
11-05 19:27 | switch | deployed@d7c05f4 | catch-up | laptop-mac 50
11-05 23:12 | switch | main@4e19b8c | actions · deploy #1129 | oracle-1 91 > desktop-nixos 158, lab 226, oracle-2 72 boot > altar 61
11-06 21:03 | switch | main@a2f6d07 | actions · deploy #1133 | oracle-1 57 > desktop-nixos 140, lab 169, oracle-2 59 boot > altar 40, laptop-mac 63
11-07 05:14 | build | flake-update@5b70fe4 | actions · preview #62 | altar 398, desktop-nixos 1417, lab 1190
11-07 15:36 | switch | main@c8b37e5 | actions · deploy #1136 | oracle-1 388 > desktop-nixos 702, lab 861, oracle-2 402 boot > altar 184
11-08 11:44 | switch | deployed@c8b37e5 | catch-up | laptop-mac 211
11-08 16:52 | boot | main@c8b37e5 | gustavo@altar | lab 28 up to date
11-09 05:14 | build | flake-update@e2c41a8 | actions · preview #63 | altar 143, desktop-nixos 934, lab 803
11-09 22:27 | switch | main@13fd6a9 | actions · deploy #1144 | oracle-1 60 > desktop-nixos 142, lab 311, oracle-2 62 boot > altar 42, laptop-mac 48
11-10 21:15 | switch | main@e5a07c3 | actions · deploy #1147 | oracle-1 59 > desktop-nixos 139, lab 244, oracle-2 58 boot > altar 43
11-10 23:08 | switch | snapshot e7c41f0 | gustavo@altar | lab 2294
11-11 05:14 | build | flake-update@07dfa36 | actions · preview #64 | altar 157, desktop-nixos 951, lab 812
11-11 08:58 | switch | deployed@e5a07c3 | catch-up | laptop-mac 46
11-11 20:38 | switch | main@90d4b1e | actions · deploy #1151 | oracle-1 92 > desktop-nixos 161, lab 238, oracle-2 74 boot > altar 60, laptop-mac 67
11-12 22:50 | switch | main@7fe3a58 | actions · deploy #1155 | oracle-1 58 > desktop-nixos 143, lab 192, oracle-2 61 boot > altar 41
11-13 05:14 | build | flake-update@3a95c0e | actions · preview #65 | altar 349, desktop-nixos 1102, lab 957
11-14 12:17 | switch | main@0c4e8f1 | actions · deploy #1158 | oracle-1 51 interrupted
11-14 12:23 | switch | main@0c4e8f1 | actions · deploy #1158, attempt 2 | oracle-1 344 > desktop-nixos 571, lab 702, oracle-2 338 boot > altar 166
11-14 18:40 | switch | deployed@0c4e8f1 | catch-up | laptop-mac 188
11-15 05:14 | build | flake-update@d4c8e67 | actions · preview #66 | altar 172, desktop-nixos 488, lab 503
11-15 11:58 | switch | main@a90de13 | actions · deploy #1160 | oracle-1 17 up to date > desktop-nixos 14 up to date, lab 24 up to date, oracle-2 17 boot up to date > altar 10 up to date
11-15 14:54 | switch | snapshot 1d0e3b2 | gustavo@laptop-mac | laptop-mac 302 interrupted
11-15 16:41 | switch | deployed@a90de13 | catch-up | laptop-mac 11 up to date
11-16 11:39 | switch | main@b71c2f9 | actions · deploy #1168 | oracle-1 17 failed coeus, desktop-nixos 15 failed coeus, lab 25 failed coeus, oracle-2 18 boot failed coeus, altar 11 failed coeus, laptop-mac 12 failed coeus
11-16 11:55 | build | snapshot 3f9a1c0 | gustavo@altar | lab 430
11-16 11:56 | switch | main@4d7ab26 | actions · deploy #1170 | oracle-1 63 > desktop-nixos 147, lab 0 superseded, oracle-2 61 boot
11-16 12:00 | switch | main@e04b7d2 | actions · deploy #1171 | oracle-1 92 > desktop-nixos 188 rolled back greetd, lab 241, oracle-2 78 boot > altar 81
11-16 12:40 | switch | back | gustavo@altar | desktop-nixos 21
11-16 16:18 | switch | deployed@e04b7d2 | catch-up | laptop-mac 102
11-16 21:14 | test | snapshot 8b2f4d1 | gustavo@altar | lab 61 cancelled
11-16 22:20 | switch | snapshot 7c1e0aa | gustavo@altar | altar 59, oracle-2 58
11-16 22:31 | test | snapshot 7c1e0aa | gustavo@desktop-nixos | desktop-nixos 44
11-17 05:14 | build | flake-update@6d13b0a | actions · preview #67 | altar 321, desktop-nixos 902, lab 760
11-17 05:46 | test | snapshot 3f9a1c0 | gustavo@altar | lab 126 rolled back coeusd
11-17 09:46 | switch | main@91f0e2a | actions · deploy #1179 | oracle-1 87 > desktop-nixos 205, lab 252, oracle-2 66 boot > altar 74
11-17 11:53:18 | switch | main@2cbe6da | actions · deploy #1184 | oracle-1 98 @11:53:28 > desktop-nixos 74 failed zfs @11:55:40, oracle-2 71 boot @11:56:37
";
