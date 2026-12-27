# coeus

![rust](https://img.shields.io/badge/rust-2024-orange?logo=rust)
![nix](https://img.shields.io/badge/nix-flake-5277C3?logo=nixos)
![platforms](https://img.shields.io/badge/runs_on-nixos%20%7C%20nix--darwin-lightgrey)
![license](https://img.shields.io/badge/license-MIT-lightgrey)

a deployment daemon for a nix fleet. you order, the machines deploy themselves.

every machine runs `coeusd`. the `coeus` cli hands one of them, a handful or the
whole fleet a commit of your configuration repository, and each machine fetches,
evaluates, builds and switches on its own. close the laptop halfway through and
nothing stops. it deploys nixos and nix-darwin, and you follow along from a
terminal or from your phone.

<picture>
  <source media="(prefers-color-scheme: dark)" srcset="docs/dashboard-dark.webp">
  <img src="docs/dashboard-light.webp" alt="the dashboard on a desktop, halfway through a rollout to a simulated fleet of six: a dial with a stretch of marks for each machine, lab filling up blue at 247 of 388 builds and desktop-nixos stopped in red, the failed build and two waiting reboots beside it, and every machine's job on one shared clock below">
</picture>

named after the titan whose other name was polos, the axis the sky turns around.
this one mostly turns generations over.

## why

ssh-ing into every machine to run a deploy script stops being fun around the
third machine. the script dies with the connection, the laptop is asleep
whenever you run it, and one bad firewall rule locks you out of the box you
can't walk up to.

most deploy tools push. one machine evaluates everyone's configuration, copies
closures around over ssh, and has to stay up until the last machine is done.
coeus only sends the order. a machine that takes it has everything it needs to
finish, to go back when the switch goes wrong, and to catch up by itself with
whatever it slept through.

## how a deployment runs

`coeus deploy` looks the branch up once, so every machine gets the same commit,
and from the moment a machine says it took the order, `coeus` is only watching.

on the machine the order becomes a job, a directory under `/var/lib/coeus/jobs`
with the order, an append-only log and, at the end, a summary. `coeusd` hands it
to a runner, which it starts through systemd or launchd rather than as its own
child. that way a deployment survives `coeusd` restarting, crashing, or being
replaced by a newer version halfway through its own switch. the runner:

1. fetches the pinned commit with nix's own fetchers.
2. evaluates the machine's system, and stops there if the machine already runs it.
3. builds it, logging nix's internal json so progress bars and
   nix-output-monitor can read it.
4. diffs the closure against the running system.
5. switches, with `switch-to-configuration` on nixos or nix-darwin's `activate`.
6. checks for up to two minutes that `coeusd` still answers and tailscale still
   runs.

when step 5 or 6 fails, the runner switches back to what the machine ran before.
that's the part that lets me deploy firewall changes to a server on another
continent and then go make coffee.

a machine runs one job at a time. at most one deployment and one build wait
behind it, the deployment first, and a newer order replaces the waiting one of
its kind. nix sometimes hangs without a word, so a nix command that prints
nothing for two hours is stopped, the job fails with what nix said last, and the
next one starts.

## machines that are mostly off

point `follow.ref` at a branch and a machine keeps up with it without anyone
ordering anything. mine follow `deployed`, the last commit the fleet took
without a failure, so a laptop that slept through nine rollouts wakes up and
switches straight to the newest one.

- it looks the branch up 30 seconds after `coeusd` starts, after the machine
  wakes, every 15 minutes, and whenever `coeus catch-up` asks.
- a catch-up that fails before it builds has usually met a network that wasn't
  up yet, so it is tried again after 1 minute and then after 2. one that fails
  later waits for the branch to move.
- shutting the machine down halfway only pauses a catch-up. the job runs again
  after the next boot, and keeps what it already built.
- a machine you switched by hand keeps what it runs until the branch moves on.

every successful lookup also rewrites `/run/coeus/follow.json`
(`/var/run/coeus/follow.json` on macos), for other programs on the machine to
read:

```json
{ "ref": "deployed", "rev": "<40 hex digits>", "committed": 1794942959, "checked": 1794943200 }
```

`committed` is the commit's own time and `checked` is when the lookup worked,
both in unix seconds. [norn](https://github.com/GustavoWidman/norn), for
example, only deletes a dns record the fleet shares once `committed` says the
configuration that dropped it has rolled out.

## keeping a machine still

a benchmark means little when the machine switches systems halfway through it. so
a machine can be frozen for a while:

```sh
coeus freeze desktop-nixos --for 16h --reason "upstreamer benchmarks"
```

until then it refuses every order, builds, rollbacks and reboots included, and
doesn't catch up by itself. a rollout with `--skip-unreachable` passes it by like a
machine that's asleep, and once the freeze ends it switches straight to the newest
commit of the branch it follows.

- jobs it took before the freeze run to their end, and `coeus freeze` returns once
  the machine is idle.
- a freeze always has a deadline, by the machine's own clock. it lives in
  `/var/lib/coeus/freeze.json`, so it survives a restart and a reboot.
- a machine has one freeze at a time. a second one is refused and told who placed
  the first, which also keeps two benchmarks from meeting.
- `--extend` puts the deadline of the freeze in place off, and `coeus thaw` ends
  it. both work on anyone's.

when nobody knows how long it will take, hand it the command:

```sh
coeus freeze desktop-nixos --reason "upstreamer benchmarks" -- ./bench.sh
```

that freezes the machine for ten minutes, starts the command once the machine is
idle, and puts the deadline off every two minutes for as long as the command runs.
then it thaws the machine and exits with the command's exit code. if `coeus` gets
killed along the way, the machine thaws by itself within ten minutes.

the dashboard says who froze a machine and until when, and freezes and thaws one
itself if you let it [give orders](docs/dashboard.md#orders).

## the dashboard

`coeus web` watches every machine with a key that can only read, and serves the
page above. the fleet opens on a dial, where every machine has its own stretch.
its marks fill as the job moves along, stop in red where it failed, and thin out
to dots while the machine sleeps. "needs you" lists only what a person has to do
something about. below, every machine's job lies on one shared clock.

<picture>
  <source media="(prefers-color-scheme: dark)" srcset="docs/phone-dark.webp">
  <img src="docs/phone-light.webp" alt="the same rollout on a phone, three screens side by side: the fleet's dial, the log of lab's job with the time to scrub along at the bottom, and the deployment wave by wave with a small ring for each machine">
</picture>

a job is its log on a clock. scroll, and the hand moves along. drag the hand,
and the log follows. a failed job starts with nix's own reason and a button to
the line that says it, and the address names the line you picked, so you can
send someone to line 3008 and let them deal with it.

you sign in by being on the tailnet, and a session then works from anywhere for
a week. it can also deploy, cancel, catch up, roll back and reboot, once you set
`services.coeus.web.control.enable`. orders only ever go over the tailnet.

to see it without a fleet:

```sh
nix build github:GustavoWidman/coeus#coeus-web
nix run github:GustavoWidman/coeus -- web --fixture instrument --open --web-dir result
```

that serves six simulated machines in the middle of a rollout at
`http://127.0.0.1:7979`. they take orders too. one of them always fails.

[docs/dashboard.md](docs/dashboard.md) says how it is served from several
machines at once, how signing in works, and what to know before letting it order
things.

## setting a machine up

the flake exports `nixosModules.default` and `darwinModules.default`:

```nix
services.coeus = {
  enable = true;
  keyFile = config.age.secrets.coeus-key.path; # `coeus keygen`, shared by the fleet
  flake = "git+https://github.com/you/nix";
  follow.ref = "deployed"; # optional: catch up with this branch
  openFirewall = true; # nixos only: coeusd's port, on tailscale0 alone
  hosts = {
    # what @all and the tags mean to the cli
    lab.tags = [ "nixos" "canary" ];
    altar.tags = [ "darwin" ];
  };
};
```

on nixos `coeusd` runs as root under systemd, and on macos as a root launchd
daemon. the first switch that enables it has to come from somewhere else,
`nixos-rebuild`, `darwin-rebuild` or `coeus bootstrap`. from then on coeus
deploys the machine, itself included.

macos asks for one thing by hand. nix-darwin can't create users or touch the
apps in `/Applications/Nix Apps` without full disk access, and only a person may
grant that. run `coeus doctor --fix` on the mac and drag `coeus-launcher` into
the list it opens. coeusd never replaces that program, so the grant sticks. a
mac whose configuration has no apps and no users in it deploys without.

## bringing a new machine in

```sh
coeus bootstrap nova --to nixos@192.168.1.40
```

that takes a machine with a stock nixos on it, or a mac, all the way into the
fleet. it installs nix on a mac that has none, asks your repository what the
machine should be, writes its files, gives it its secrets and re-encrypts the
ones it must open, opens a pull request, and switches the machine under the same
guard as any other deployment. merging the pull request is what tells the rest
of the fleet.

stop it whenever you like. it keeps no record of its progress. running it again
looks at the machine and the repository and picks up from what it finds.

coeus knows nothing about how your repository is laid out. that knowledge lives
in a plain nix file there, `.coeus/bootstrap.nix`, and
[docs/bootstrap.md](docs/bootstrap.md) has its schema along with every step and
flag.

## rollouts from github actions

my configuration repository joins the tailnet as `tag:ci` on every push to
`main`, then runs:

```sh
coeus deploy @all --rev "$GITHUB_SHA" --ref main --canary @canary --skip-unreachable
git push --force origin "$GITHUB_SHA:refs/heads/deployed"
coeus catch-up @all --skip-unreachable
```

the canaries go first, and the rest only follow if they made it. a machine that
fails fails the run, and `deployed` stays where it was. a machine that's off
counts as neither, and catches up when it's back:

```text
HOST           OUTCOME                                             SOURCE        TOOK   DETAILS
altar          succeeded                                           main@040cc58  1m37s  coeus attach altar #451
desktop-nixos  unreachable: offline, tailscale last saw it 9d ago  main@040cc58
lab            succeeded                                           main@040cc58  1m21s  coeus attach lab #445
laptop-mac     succeeded                                           main@040cc58  34s    coeus attach laptop-mac #299
oracle-1       succeeded                                           main@040cc58  1m12s  coeus attach oracle-1 #457
oracle-2       succeeded                                           main@040cc58  48s    coeus attach oracle-2 #457
```

`tag:ci` needs to reach port 45729 and nothing else. the last line only saves
the machines from showing the new commit as not rolled out yet until their next
scheduled look.

## notifications

coeus can push to your phone's home screen or a browser. a deployment you follow
to its end sends one, however many machines it had:

```text
Deployed 3f2a9c1 · 4 of 6
chore(flake): bump nixpkgs
4 switched in 6m40s
pending: laptop-mac, desktop-nixos (asleep)
```

a machine that catches up on its own speaks for itself, and only complains once
it stops trying. [docs/notifications.md](docs/notifications.md) sets it up.

## commands

targets are machine names, `@all`, `@<tag>`, and `!name` or `!@tag` to leave
some out. a name outside the inventory is reached as a tailnet hostname. without
a target, `deploy` means the machine you're on, and the commands that only look
mean every machine.

```sh
# deploy main to this machine, or to all of them, canaries first
coeus deploy
coeus deploy @all --canary @canary

# deploy a branch, a commit, or the working tree as it is, uncommitted changes included
coeus deploy lab --ref feat/thing
coeus deploy lab --rev 3f2a9c1
coeus deploy lab --local

# only build it and show what would change
coeus deploy @nixos --build

# order it and leave
coeus deploy @all --detach

# follow everything that happens, whoever ordered it
coeus watch
coeus top        # the same on a full screen, where you can steer

# what does every machine run, and is something wrong with it
coeus status
coeus doctor

# one job: its build through nix-output-monitor, live or replayed, or its log as text
coeus attach lab
coeus attach lab '#445'
coeus logs lab --follow

# what happened before, and going back to it
coeus history lab
coeus generations lab
coeus rollback lab --to 751

# stop a job before it activates, reboot once nothing is activating
coeus cancel lab
coeus reboot lab

# have machines look up the branch they follow right now
coeus catch-up @all

# keep a machine as it is for a while, for longer, or while a command runs
coeus freeze desktop-nixos --for 16h
coeus freeze desktop-nixos --for 4h --extend
coeus freeze desktop-nixos -- ./bench.sh
coeus thaw desktop-nixos
```

`deploy` exits 0 when every job succeeded, 1 when one failed, and 2 when a
machine could not be reached or is frozen. `status`, `history`, `generations` and
`doctor` print json with `--json`, and `coeus completions` prints your shell's
completions, nushell's included.

## keys

`coeus` and `coeusd` talk over tcp, encrypted with noise
(`NNpsk0_25519_ChaChaPoly_BLAKE2s`) under a key the whole fleet shares. another
fleet's key never gets past the handshake.

a machine can take a second key, `readKeyFile`, for things that should see the
fleet and never touch it, like the dashboard. the key that opens the first
message decides what the connection may ask. a reader may watch, read history,
generations and logs, and see how loaded a machine is. everything else answers
`this key may only read`, and that includes the ones that look harmless, like
resolving a branch, which makes the machine run git. each packet names who may
send it, in a `match` with no wildcard, so a new one doesn't compile until
someone decides.

## sharp edges

- **the fleet key is root.** whoever holds it and can reach port 45729 can
  deploy any code to any machine, because that's the job. keep the port on the
  tailnet and the key where root keeps its secrets.
- **the guard only knows whether it can still reach the machine.** a switch that
  starts every unit, keeps tailscale up and serves an empty page to all your
  users is a success as far as coeus can tell.
- **a freeze only stops coeus.** `nixos-rebuild switch` by hand goes through as
  ever.
- **nothing reboots by itself.** coeus says which machine waits for a reboot,
  and `coeus reboot` does it when you say so.
- **it adopts machines, it doesn't install them.** `coeus bootstrap` never
  partitions or wipes a disk. bring something that already boots.
- **one daemon, one flake.** a machine deploys from the one repository in its
  `flake` option, plus whatever working tree you send it.

## file structure

```text
.
├── .github/          # checks for every pull request, releases to the cache
├── contract/         # an example of everything the dashboard is sent, which both ends test against
├── docs/             # the longer explanations, and the pictures above
├── flake.nix         # the packages, the modules, the checks and a dev shell
├── nix/
│   ├── package.nix   # both binaries, with the tests and clippy as checks
│   ├── web.nix       # the dashboard, with its tests and budgets as checks
│   ├── test.nix      # a nixos vm that catches up, gets killed and is shown the wrong key
│   ├── web-test.nix  # a nixos vm that serves the dashboard
│   └── modules/      # services.coeus, for nixos and nix-darwin
├── proto-macros/     # the macro that numbers the protocol's packets
├── src/
│   ├── bin/          # coeus, coeusd and the launcher macos grants things to
│   ├── common/       # the protocol, and what a machine, a job and a phase are
│   ├── engine/       # which job runs, which waits, and when to catch up
│   ├── runner/       # one job, from fetching to going back
│   ├── job/          # a job's directory and its log
│   ├── nix/          # reading what nix prints
│   ├── platform/     # what nixos and macos do differently
│   ├── server/       # coeusd's side of the connection
│   ├── client/       # the cli's side of it, and the inventory
│   ├── cli/, ui/     # the commands and what they draw
│   ├── adopt/        # the first switch, before any coeusd runs
│   ├── bootstrap/    # bringing a machine in
│   ├── push/         # notifications
│   └── web/          # the dashboard's server, and the simulated fleet
├── web/              # the dashboard, in svelte
└── worker/           # the page cloudflare shows when every host is down
```

## releases

the version lives in `Cargo.toml`, and a pull request has to raise it unless
it's labeled `no-release`. once a new version lands on `main`, ci builds coeus
and its dashboard for x86_64-linux, aarch64-linux and aarch64-darwin, pushes
them to `https://cache.r3dlust.com` and tags the release. a machine that would
rather not compile rust on a sunday can use the cache:

```nix
nix.settings = {
  substituters = [ "https://cache.r3dlust.com" ];
  trusted-public-keys = [
    "cache.r3dlust.com-1:Wdkf9mes2ued0P7C7CL3Jax1b4KPuJwQpM3h4G/Z+yI="
  ];
};
```

`stable` is a branch that moves to every release once its builds are in the cache.
a flake that follows it never has to build one:

```nix
inputs.coeus.url = "github:GustavoWidman/coeus/stable";
```

leave coeus's own `nixpkgs` alone (no `inputs.nixpkgs.follows`), though. the
cache holds the build of its exact inputs, and with another nixpkgs every
machine gets to compile its own.

## hacking on it

```sh
nix develop               # the toolchains, the browsers and the commands below
cargo test --workspace    # everything but the vms, over the real protocol
nix flake check           # all of the above, clippy, the dashboard's checks, and the vms on linux
e2e                       # the dashboard in webkit and chromium, on a simulated fleet
matrix-diff               # photographs every screen before and after your change
```

ci runs the checks on all three systems and the vm tests on x86_64-linux. it
never opens a browser, so the last two are on you.
[docs/hacking.md](docs/hacking.md) explains how the dashboard is put together
and what those commands measure.

---

coeus deploys coeus, too. so far it has survived every surgery it performed on
itself.
