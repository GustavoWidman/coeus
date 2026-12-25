//! what the simulated machines' systems are made of: the packages they
//! build, what their builders print, and the files and paths around them

use super::{
    nix::{Derivation, Todo},
    rng::Rng,
};

/// how a package is built, which decides what its builder prints
#[derive(Clone, Copy, Debug)]
enum Build {
    Autotools,
    Cargo,
    CMake,
    Go,
    Kernel,
    Modules,
    Node,
    Python,
    Zig,
}

fn build_of(package: &str) -> Build {
    let name = package.trim_end_matches(|ch: char| ch != '-');
    match name.trim_end_matches('-') {
        "linux" | "linux-zen" => Build::Kernel,
        name if name.starts_with("zfs-kernel") => Build::Modules,
        "llvm" | "neovim" | "grafana-image-renderer" | "ffmpeg" | "mesa" | "nix" | "systemd" => {
            Build::CMake
        }
        "rustc" | "cargo" | "coeusd" | "ripgrep" | "starship" | "bat" | "zellij" => Build::Cargo,
        "tailscale" | "grafana" | "caddy" | "cloudflared" | "forgejo" => Build::Go,
        "ghostty" => Build::Zig,
        "home-assistant-frontend" | "vaultwarden-webvault" => Build::Node,
        name if name.starts_with("python3.") => Build::Python,
        _ => Build::Autotools,
    }
}

const CRATES: [&str; 44] = [
    "libc v0.2.168",
    "proc-macro2 v1.0.92",
    "unicode-ident v1.0.14",
    "quote v1.0.37",
    "syn v2.0.90",
    "autocfg v1.4.0",
    "cfg-if v1.0.0",
    "serde v1.0.215",
    "memchr v2.7.4",
    "once_cell v1.20.2",
    "bytes v1.9.0",
    "smallvec v1.13.2",
    "itoa v1.0.14",
    "pin-project-lite v0.2.15",
    "futures-core v0.3.31",
    "parking_lot_core v0.9.10",
    "mio v1.0.3",
    "socket2 v0.5.8",
    "tokio-macros v2.4.0",
    "tokio v1.42.0",
    "tracing-core v0.1.33",
    "tracing v0.1.41",
    "http v1.2.0",
    "hashbrown v0.15.2",
    "indexmap v2.7.0",
    "h2 v0.4.7",
    "hyper v1.5.1",
    "ring v0.17.8",
    "rustls v0.23.19",
    "serde_json v1.0.133",
    "aho-corasick v1.1.3",
    "regex-automata v0.4.9",
    "regex v1.11.1",
    "clap_lex v0.7.4",
    "clap_builder v4.5.23",
    "clap v4.5.23",
    "thiserror-impl v2.0.6",
    "thiserror v2.0.6",
    "tower-service v0.3.3",
    "tower v0.5.1",
    "axum-core v0.4.5",
    "axum v0.7.9",
    "sha2 v0.10.8",
    "chacha20poly1305 v0.10.1",
];

/// directories of the kernel's source, and files compiled in each
const KERNEL: [(&str, &[&str]); 16] = [
    ("kernel/sched", &["core", "fair", "rt", "deadline", "ext"]),
    (
        "kernel/bpf",
        &["core", "syscall", "verifier", "btf", "helpers"],
    ),
    (
        "mm",
        &["memory", "page_alloc", "slub", "vmscan", "shmem", "swap"],
    ),
    (
        "fs/ext4",
        &["inode", "super", "extents", "mballoc", "namei"],
    ),
    (
        "fs/btrfs",
        &["inode", "extent-tree", "disk-io", "ctree", "scrub"],
    ),
    ("fs/nfsd", &["nfs4proc", "nfs4state", "vfs", "export"]),
    ("block", &["blk-core", "blk-mq", "bio", "elevator", "genhd"]),
    (
        "net/core",
        &["dev", "skbuff", "sock", "filter", "rtnetlink"],
    ),
    (
        "net/ipv4",
        &["tcp", "tcp_input", "tcp_output", "udp", "route"],
    ),
    (
        "net/netfilter",
        &["nf_tables_api", "nft_ct", "x_tables", "nf_nat_core"],
    ),
    (
        "drivers/net/wireguard",
        &["device", "peer", "send", "receive", "noise"],
    ),
    ("drivers/nvme/host", &["core", "pci", "multipath", "ioctl"]),
    (
        "drivers/gpu/drm/amd/amdgpu",
        &["amdgpu_device", "amdgpu_vm", "gfx_v11_0", "sdma_v6_0"],
    ),
    (
        "drivers/gpu/drm/i915",
        &["i915_gem", "i915_irq", "intel_uncore", "i915_perf"],
    ),
    ("drivers/usb/core", &["hub", "hcd", "driver", "message"]),
    (
        "sound/pci/hda",
        &["patch_realtek", "hda_intel", "hda_codec", "patch_hdmi"],
    ),
];

const ZFS: [&str; 18] = [
    "zfs/arc",
    "zfs/dbuf",
    "zfs/dmu",
    "zfs/dnode",
    "zfs/dsl_dataset",
    "zfs/dsl_pool",
    "zfs/metaslab",
    "zfs/spa",
    "zfs/vdev",
    "zfs/vdev_raidz",
    "zfs/zap",
    "zfs/zil",
    "zfs/zio",
    "icp/algs/aes/aes_impl",
    "lua/lapi",
    "nvpair/nvpair",
    "os/linux/spl/spl-kmem-cache",
    "os/linux/zfs/zpl_file",
];

/// what the builder of `package` prints, in about `lines` lines
pub fn output(rng: &mut Rng, package: &str, lines: usize) -> Vec<String> {
    let mut said = Vec::with_capacity(lines + 8);
    let mut say = |line: String| said.push(line);
    let source = rng.hash();
    let out = format!("/nix/store/{}-{package}", rng.hash());
    let middle = lines.saturating_sub(16).max(4);

    say("Running phase: unpackPhase".into());
    say(format!(
        "unpacking source archive /nix/store/{source}-source"
    ));
    say("source root is source".into());
    say("Running phase: patchPhase".into());
    say("Running phase: configurePhase".into());
    match build_of(package) {
        Build::Cargo => {
            say("Finished cargoSetupPostUnpackHook".into());
            say("Running phase: buildPhase".into());
            say("cargoBuildHook flags: -j 8 --target x86_64-unknown-linux-gnu --offline --profile release".into());
            for name in CRATES.iter().take(middle) {
                say(format!("   Compiling {name}"));
            }
            // a large workspace has more crates of its own than it depends on
            for at in 0..middle.saturating_sub(CRATES.len()) {
                say(format!("   Compiling {package}-part{at} v0.1.0"));
            }
            let seconds = rng.between(8, 58);
            say(format!(
                "    Finished `release` profile [optimized] target(s) in {}m {seconds:02}s",
                rng.between(1, 6)
            ));
        }
        Build::Kernel => {
            say("Running phase: buildPhase".into());
            say("make: Entering directory '/build/source'".into());
            for at in 0..middle {
                say(kernel(rng, at));
            }
            say("  LD      vmlinux".into());
            say("  OBJCOPY arch/x86/boot/vmlinux.bin".into());
            say("Kernel: arch/x86/boot/bzImage is ready  (#1-NixOS)".into());
        }
        Build::Modules => {
            for check in [
                "kernel source directory... /nix/store/…-linux-dev/lib/modules/build/source",
                "whether modules can be built... yes",
                "whether bdev_nr_bytes() is available... yes",
                "whether folio_wait_bit() exists... yes",
            ] {
                say(format!("checking {check}"));
            }
            say("Running phase: buildPhase".into());
            for at in 0..middle {
                let file = ZFS[at % ZFS.len()];
                say(match at % 6 {
                    5 => format!("  LD [M]  module/{file}.o"),
                    _ => format!("  CC [M]  module/{file}.o"),
                });
            }
            say("  MODPOST module/Module.symvers".into());
        }
        Build::CMake => {
            say("Running phase: buildPhase".into());
            say("build flags: -j8".into());
            let steps = middle * rng.between(3, 9) as usize;
            let name = package.split('-').next().unwrap_or(package);
            for at in 0..middle {
                let step = (at + 1) * steps / middle;
                let part = *rng.pick(&["core", "util", "parser", "config", "loop", "api", "io"]);
                say(match rng.between(0, 7) {
                    0 => format!("[{step}/{steps}] Linking static target src/lib{name}-{part}.a"),
                    1 => format!("[{step}/{steps}] Generating src/{part}.h with a custom command"),
                    _ => format!(
                        "[{step}/{steps}] Compiling C object src/lib{name}.so.p/{part}_{}.c.o",
                        at + 1
                    ),
                });
            }
        }
        Build::Go => {
            say("Running phase: buildPhase".into());
            say("Building subPackage ./cmd/...".into());
            for _ in 0..middle {
                let host = rng.pick(&["golang.org/x", "github.com/prometheus", "internal", "net"]);
                let part = rng.pick(&["net/http2", "sys/unix", "crypto/ssh", "client", "text"]);
                say(format!("{host}/{part}"));
            }
        }
        Build::Node => {
            say("Running phase: buildPhase".into());
            say("> build".into());
            say("> vite build".into());
            for _ in 0..middle {
                let size = rng.within(0.4, 180.0);
                say(format!(
                    "dist/assets/{}.js  {size:.2} kB │ gzip: {:.2} kB",
                    &rng.hash()[..8],
                    size / 3.1
                ));
            }
        }
        Build::Python => {
            say("Running phase: buildPhase".into());
            say("Executing pypaBuildPhase".into());
            say("* Getting build dependencies for wheel...".into());
            say("* Building wheel...".into());
            for at in 0..middle {
                say(match at % 3 {
                    0 => format!("copying src/module_{at}.py -> build/lib"),
                    1 => format!("adding 'module_{at}.py'"),
                    _ => format!(
                        "tests/test_module_{at}.py .......... [{:>3}%]",
                        at * 100 / middle
                    ),
                });
            }
            say("Successfully built 1 wheel".into());
        }
        Build::Zig => {
            say("Running phase: buildPhase".into());
            say("zig build flags: -Dcpu=baseline -Doptimize=ReleaseFast -j8".into());
            for at in 0..middle {
                say(format!("[{at}/{middle}] zig build-lib renderer_{at}"));
            }
        }
        Build::Autotools => {
            say(format!(
                "configure flags: --disable-dependency-tracking --prefix={out}"
            ));
            const CHECKS: [&str; 8] = [
                "for a BSD-compatible install... /nix/store/…-coreutils-9.5/bin/install -c",
                "for gcc... gcc",
                "whether the C compiler works... yes",
                "for suffix of object files... o",
                "how to run the C preprocessor... gcc -E",
                "for stdint.h... yes",
                "for size_t... yes",
                "whether byte ordering is bigendian... no",
            ];
            let checks = (middle / 3).min(CHECKS.len());
            for check in &CHECKS[..checks] {
                say(format!("checking {check}"));
            }
            say("config.status: creating Makefile".into());
            say("Running phase: buildPhase".into());
            say("build flags: -j8 SHELL=/nix/store/…-bash-5.2p37/bin/bash".into());
            for at in 0..middle - checks {
                let file = rng.pick(&["main", "util", "buffer", "hash", "error", "table", "opts"]);
                say(match at % 12 {
                    11 => format!("  CCLD     lib{file}.la"),
                    _ => format!("  CC       lib/{file}-{at}.lo"),
                });
            }
        }
    }
    say("Running phase: installPhase".into());
    say(format!("installing to {out}"));
    say("Running phase: fixupPhase".into());
    say(format!(
        "shrinking RPATHs of ELF executables and libraries in {out}"
    ));
    say(format!("patching script interpreter paths in {out}"));
    say(format!(
        "stripping (with command strip and flags -S -p) in  {out}/lib"
    ));
    said
}

/// line `at` of a kernel's build
fn kernel(rng: &mut Rng, at: usize) -> String {
    let (dir, files) = &KERNEL[(at / 7) % KERNEL.len()];
    let file = rng.pick(files);
    let part = at / (7 * KERNEL.len());
    let file = match part {
        0 => format!("{dir}/{file}"),
        part => format!("{dir}/{file}_{part}"),
    };
    match at % 7 {
        6 => format!("  AR      {dir}/built-in.a"),
        5 => format!("  LD [M]  {file}.ko"),
        3 | 4 => format!("  CC [M]  {file}.o"),
        _ => format!("  CC      {file}.o"),
    }
}

/// what the builder of zfs's kernel module says of a kernel it does not know
pub fn unknown_kernel(rng: &mut Rng, kernel: &str) -> Vec<String> {
    let dev = format!("/nix/store/{}-{kernel}-dev", rng.hash());
    let version = kernel.rsplit('-').next().unwrap_or(kernel);
    let mut said: Vec<String> = [
        "Running phase: unpackPhase".to_owned(),
        format!("unpacking source archive /nix/store/{}-source", rng.hash()),
        "source root is source".to_owned(),
        "Running phase: patchPhase".to_owned(),
        "substituteStream() in derivation: WARNING: '--replace' is deprecated".to_owned(),
        "Running phase: autoreconfPhase".to_owned(),
        "autoreconf: export WARNINGS=".to_owned(),
        "autoreconf: Entering directory '.'".to_owned(),
        "libtoolize: putting auxiliary files in AC_CONFIG_AUX_DIR, 'config'.".to_owned(),
        "configure.ac:59: installing 'config/compile'".to_owned(),
        "configure.ac:37: installing 'config/missing'".to_owned(),
        "Running phase: configurePhase".to_owned(),
        format!(
            "configure flags: --with-linux={dev}/lib/modules/{version}/source --with-config=kernel"
        ),
        "checking for gawk... gawk".to_owned(),
        "checking metadata... META file".to_owned(),
        "checking build system type... x86_64-pc-linux-gnu".to_owned(),
        "checking host system type... x86_64-pc-linux-gnu".to_owned(),
        "checking target system type... x86_64-pc-linux-gnu".to_owned(),
        "checking whether to enable maintainer-specific portions of Makefiles... no".to_owned(),
        "checking whether make supports nested variables... yes".to_owned(),
        "checking for a BSD-compatible install... /nix/store/…-coreutils-9.5/bin/install -c"
            .to_owned(),
        "checking whether build environment is sane... yes".to_owned(),
        "checking for gcc... gcc".to_owned(),
        "checking whether the C compiler works... yes".to_owned(),
        "checking for C compiler default output file name... a.out".to_owned(),
        "checking whether we are cross compiling... no".to_owned(),
        "checking for suffix of object files... o".to_owned(),
        "checking whether the compiler supports GNU C... yes".to_owned(),
        "checking for ld used by gcc... ld".to_owned(),
        "checking for nm... nm".to_owned(),
        "checking whether make sets $(MAKE)... yes".to_owned(),
    ]
    .into();
    said.extend([
        format!("checking kernel source directory... {dev}/lib/modules/{version}/source"),
        format!("checking kernel build directory... {dev}/lib/modules/{version}/build"),
        format!("checking kernel source version... {version}"),
        "checking for kernel config option compatibility... done".to_owned(),
        "checking kernel file name for module symbols... Module.symvers".to_owned(),
        "checking whether CONFIG_MODULES is defined... yes".to_owned(),
        "checking whether modules can be built... no".to_owned(),
        "configure: error: ".to_owned(),
        "\t*** Unable to build an empty module.".to_owned(),
        "\t".to_owned(),
    ]);
    said
}

/// what the builder of a python package says when its tests fail
pub fn failed_tests(rng: &mut Rng, system: &str) -> Vec<String> {
    let system = system.rsplit('-').next().unwrap_or(system);
    let source = format!("/nix/store/{}-source", rng.hash());
    [
        "Sourcing python-remove-tests-dir-hook",
        "Sourcing pytest-check-hook",
        "Using pytestCheckPhase",
        "Running phase: unpackPhase",
        &format!("unpacking source archive {source}"),
        "source root is source",
        "Running phase: buildPhase",
        "Executing pypaBuildPhase",
        "* Building wheel...",
        "Successfully built pgspecial-2.1.3-py3-none-any.whl",
        "Running phase: installPhase",
        "Successfully installed pgspecial-2.1.3",
        "Running phase: pythonImportsCheckPhase",
        "Executing pythonImportsCheckPhase",
        "Check whether the following modules can be imported: pgspecial",
        "Running phase: pytestCheckPhase",
        "Executing pytestCheckPhase",
        "============================= test session starts ==============================",
        &format!("platform {system} -- Python 3.12.7, pytest-8.3.3, pluggy-1.5.0"),
        "rootdir: /build/source",
        "collected 78 items / 45 deselected / 33 selected",
        "",
        "tests/test_internal.py ...F.........                                     [ 39%]",
        "tests/test_specials.py ....................                              [100%]",
        "",
        "=================================== FAILURES ===================================",
        "_________________________ test_named_queries_with_args _________________________",
        "",
        "    def test_named_queries_with_args():",
        "        query = NamedQueries({'by_id': 'select * from t where id = $1'})",
        ">       assert query.format('by_id', [1]) == 'select * from t where id = 1'",
        "E       TypeError: sql.format() got an unexpected keyword argument 'reindent'",
        "",
        "tests/test_internal.py:41: TypeError",
        "=========================== short test summary info ============================",
        "FAILED tests/test_internal.py::test_named_queries_with_args - TypeError: sql.format() got an unexpected keyword argument 'reindent'",
        "================= 1 failed, 32 passed, 45 deselected in 1.84s ==================",
    ]
    .into_iter()
    .map(str::to_owned)
    .collect()
}

const SERVICES: [&str; 36] = [
    "acme-dashboards",
    "alertmanager",
    "avahi-daemon",
    "blackbox-exporter",
    "caddy",
    "cloudflared-tunnel",
    "coeusd",
    "dbus",
    "fail2ban",
    "firewall",
    "forgejo",
    "fstrim",
    "getty@",
    "grafana",
    "home-assistant",
    "home-manager-gustavo",
    "logrotate",
    "loki",
    "network-local-commands",
    "nftables",
    "nix-daemon",
    "nix-gc",
    "node-exporter",
    "postgresql",
    "postgresql-backup",
    "prometheus",
    "promtail",
    "resolvconf",
    "restic-backups-home",
    "smartd",
    "sshd",
    "systemd-tmpfiles-resetup",
    "tailscaled",
    "vaultwarden",
    "zfs-scrub",
    "zfs-snapshot-daily",
];
const AGENTS: [&str; 12] = [
    "coeusd",
    "tailscaled",
    "nix-daemon",
    "nix-gc",
    "nix-optimise",
    "skhd",
    "yabai",
    "sketchybar",
    "ollama",
    "restic-backup",
    "gpg-agent",
    "activate-system",
];
const HOME: [&str; 26] = [
    "bat-config",
    "btop.conf",
    "direnvrc",
    "fish-completions",
    "fzf-config",
    "ghostty-config",
    "git-config",
    "gitignore_global",
    "helix-config.toml",
    "hm_librewolf",
    "hm_session-vars.sh",
    "lazygit-config.yml",
    "man-cache",
    "neovim-init.lua",
    "neovim-rplugin.vim",
    "npmrc",
    "nushell-config.nu",
    "ripgreprc",
    "ssh_config",
    "starship.toml",
    "tmux.conf",
    "user-dirs.dirs",
    "vim-pack-dir",
    "yazi-theme.toml",
    "zellij.kdl",
    "zshrc",
];
const ETC: [&str; 22] = [
    "etc-fstab",
    "etc-hostid",
    "etc-hosts",
    "etc-issue",
    "etc-locale.conf",
    "etc-nix-registry.json",
    "etc-os-release",
    "etc-pam-environment",
    "etc-profile",
    "etc-resolvconf.conf",
    "etc-sshd_config",
    "etc-sudoers",
    "etc-sysctl.d-60-nixos.conf",
    "etc-zshenv",
    "login.pam",
    "nftables-rules",
    "nix.conf",
    "polkit-rules",
    "ssh-known-hosts",
    "sshd.conf-final",
    "sudo.pam",
    "udev-rules",
];

/// the files of a system that change with it: units, the scripts they run,
/// and what lands in `/etc` and in homes
fn files(rng: &mut Rng, count: usize, darwin: bool) -> Vec<Derivation> {
    let mut names: Vec<String> = Vec::new();
    let homes = HOME.iter().map(|name| (*name).to_owned());
    match darwin {
        true => {
            names.extend(homes);
            names.extend(AGENTS.iter().map(|name| format!("org.nixos.{name}.plist")));
            names.extend(AGENTS.iter().map(|name| format!("{name}-start")));
            names.extend(ETC[..14].iter().map(|name| (*name).to_owned()));
        }
        false => {
            for service in SERVICES {
                names.push(format!("unit-{service}.service"));
                names.push(format!("X-Restart-Triggers-{service}"));
                names.push(format!("unit-script-{service}-start"));
            }
            names.extend(homes);
            names.extend(ETC.iter().map(|name| (*name).to_owned()));
            for service in SERVICES {
                names.push(format!("unit-script-{service}-pre-start"));
                names.push(format!("unit-{service}.timer"));
                names.push(format!("{service}-config.json"));
                names.push(format!("{service}-tmpfiles.conf"));
                names.push(format!("unit-script-{service}-post-start"));
                names.push(format!("{service}-credentials"));
            }
        }
    }
    // a small change touches a few files anywhere, a large one all of them
    let from = match count < names.len() {
        true => rng.between(0, (names.len() - count) as u32) as usize,
        false => 0,
    };
    let picked = names.iter().cycle().skip(from).take(count);
    picked
        .map(|name| Derivation::new(rng, name, Vec::new()))
        .collect()
}

const FETCHED: [&str; 74] = [
    "acl-2.3.2",
    "alsa-lib-1.2.12",
    "aom-3.11.0",
    "at-spi2-core-2.54.0",
    "attr-2.5.2",
    "audit-4.0.2",
    "avahi-0.8",
    "bash-5.2p37",
    "bind-9.20.4",
    "binutils-2.43.1",
    "boost-1.81.0",
    "brotli-1.1.0",
    "btrfs-progs-6.11",
    "bzip2-1.0.8",
    "cairo-1.18.2",
    "coreutils-9.5",
    "cryptsetup-2.7.5",
    "cups-2.4.11",
    "curl-8.11.1",
    "dav1d-1.5.0",
    "dbus-1.14.10",
    "diffutils-3.10",
    "e2fsprogs-1.47.1",
    "elfutils-0.191",
    "expat-2.6.4",
    "ffmpeg-headless-7.1",
    "file-5.45",
    "findutils-4.10.0",
    "fish-3.7.1",
    "fontconfig-2.15.0",
    "freetype-2.13.3",
    "gawk-5.3.1",
    "gcc-13.3.0",
    "gdbm-1.24",
    "gettext-0.21.1",
    "git-2.47.1",
    "glib-2.82.4",
    "glibc-2.40-66",
    "gmp-6.3.0",
    "gnugrep-3.11",
    "gnupg-2.4.7",
    "gnutar-1.35",
    "gnutls-3.8.6",
    "gtk4-4.16.7",
    "harfbuzz-10.1.0",
    "icu4c-74.2",
    "iptables-1.8.11",
    "jq-1.7.1",
    "kbd-2.6.4",
    "kmod-33",
    "krb5-1.21.3",
    "less-668",
    "libarchive-3.7.7",
    "libcap-2.70",
    "libdrm-2.4.124",
    "libgcrypt-1.10.3",
    "libidn2-2.3.7",
    "libpng-1.6.44",
    "libuv-1.48.0",
    "libxml2-2.13.5",
    "lvm2-2.03.28",
    "ncurses-6.4",
    "nghttp2-1.64.0",
    "openssh-9.9p1",
    "pcre2-10.44",
    "perl-5.40.0",
    "readline-8.2p13",
    "sqlite-3.47.2",
    "strace-6.12",
    "util-linux-2.40.2",
    "wayland-1.23.1",
    "xz-5.6.3",
    "zlib-1.3.1",
    "zstd-1.5.6",
];
const MODULES: [&str; 28] = [
    "aiohttp-3.11.9",
    "attrs-24.2.0",
    "certifi-2024.8.30",
    "cffi-1.17.1",
    "click-8.1.7",
    "cryptography-43.0.3",
    "dbus-python-1.3.2",
    "docutils-0.21.2",
    "idna-3.10",
    "jinja2-3.1.4",
    "lxml-5.3.0",
    "markupsafe-3.0.2",
    "numpy-1.26.4",
    "packaging-24.2",
    "pillow-11.0.0",
    "psutil-6.1.0",
    "psycopg-3.2.3",
    "pycparser-2.22",
    "pygments-2.18.0",
    "pyyaml-6.0.2",
    "requests-2.32.3",
    "rich-13.9.4",
    "setuptools-75.1.1",
    "six-1.16.0",
    "sqlparse-0.5.2",
    "typing-extensions-4.12.2",
    "urllib3-2.2.3",
    "wcwidth-0.2.13",
];

/// `count` paths the cache has, `bytes` to download between them
fn paths(rng: &mut Rng, count: usize, bytes: u64) -> Vec<(String, u64)> {
    const OUTPUTS: [&str; 7] = ["", "-lib", "-bin", "-dev", "-man", "-doc", "-info"];
    let mut names: Vec<String> = Vec::new();
    for output in OUTPUTS {
        names.extend(FETCHED.iter().map(|name| format!("{name}{output}")));
        for python in ["python3.12", "python3.13"] {
            let modules = MODULES.iter();
            names.extend(modules.map(|module| format!("{python}-{module}{output}")));
        }
    }
    let shares: Vec<f64> = (0..count).map(|_| rng.next().powi(6) + 0.002).collect();
    let whole: f64 = shares.iter().sum();
    let from = rng.between(0, 60) as usize;
    let mut left = bytes;
    let mut picked = Vec::with_capacity(count);
    for (at, share) in shares.iter().enumerate() {
        let size = match at + 1 == count {
            true => left,
            false => ((bytes as f64 * share / whole) as u64).min(left),
        };
        left -= size;
        // a stride no list length shares a factor with, so names come mixed
        let name = &names[(from + at * 397) % names.len()];
        picked.push((format!("/nix/store/{}-{name}", rng.hash()), size));
    }
    picked
}

/// how much there is to build and fetch for a system
#[derive(Clone, Copy, Debug)]
pub struct Amount {
    pub builds: usize,
    pub paths: usize,
    pub bytes: u64,
    /// lines its builders print between them
    pub lines: usize,
}

/// what it takes to build the system `toplevel` with `packages` in it, given
/// the last derivation's
pub fn todo(
    rng: &mut Rng,
    amount: Amount,
    packages: &[&str],
    system: Derivation,
    darwin: bool,
) -> Todo {
    let mut joining: Vec<Derivation> = ["system-path", "etc"]
        .iter()
        .map(|name| Derivation::new(rng, *name, Vec::new()))
        .collect();
    joining.push(system);
    let kept = amount.builds.min(joining.len());
    joining.drain(..joining.len() - kept);

    let room = amount.builds - joining.len();
    let packages = &packages[..packages.len().min(room)];
    // kernels take longer to build than what is around them
    let weight = |package: &&str| match build_of(package) {
        Build::Kernel => 3.0,
        Build::Cargo | Build::CMake => 1.4,
        _ => 0.8,
    };
    let whole: f64 = packages.iter().map(weight).sum();
    let packages: Vec<Derivation> = packages
        .iter()
        .map(|package| {
            let lines = amount.lines as f64 * weight(package) / whole;
            let printed = output(rng, package, lines as usize);
            Derivation::new(rng, *package, printed)
        })
        .collect();
    Todo {
        files: files(rng, room - packages.len(), darwin),
        packages,
        joining,
        paths: paths(rng, amount.paths, amount.bytes),
    }
}
