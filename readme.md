# coeus

![rust](https://img.shields.io/badge/rust-2024-orange?logo=rust)
![nix](https://img.shields.io/badge/nix-flake-5277C3?logo=nixos)
![platforms](https://img.shields.io/badge/runs_on-nixos%20%7C%20nix--darwin-lightgrey)

a deployment daemon for a nix fleet. every machine runs `coeusd`, and the `coeus` cli orders nixos and nix-darwin deployments to one machine, a handful, or all of them, then follows them live.

because ssh-ing into every machine to run a deploy script one at a time stops being fun around the third machine.

## the idea

you order, the machine deploys. `coeus deploy` hands each machine a pinned commit of your configuration repository (or a snapshot of your working tree) and returns as soon as the machine says it took the order. from there each `coeusd` fetches, evaluates, builds and switches on its own, so closing the laptop doesn't stop anything.

you look whenever you want. `coeus watch` shows every machine's progress live, whoever ordered the deployment: you, another terminal, or a github actions run. `coeus attach` follows one machine's build through nix-output-monitor, at your terminal's size, live or replayed from the start.

nobody has to babysit it. a push to `main` can roll out to the whole fleet, canary first. a machine that slept through it catches up when it wakes. a switch that leaves a machine unreachable rolls itself back. adding a host to the fleet is just enabling the module.

## commands

| command | what it does |
| ------- | ------------ |
| `coeus deploy [targets]` | order a deployment and follow it; `--ref`, `--rev`, `--local [dir]`, `--boot`, `--test`, `--build`, `--canary`, `--batch`, `-d` to detach |
| `coeus watch [targets]` | everything happening on the fleet, live |
| `coeus top [targets]` | a full-screen dashboard: attach, cancel, roll back, reboot or deploy from it |
| `coeus status [targets]` | what every machine runs, its generation, last job and catch-up state; `-w` keeps it live |
| `coeus attach <host> [job]` | a job's build through nom, then its activation; `--raw` for the bare log |
| `coeus logs <host> [job]` | a job's log as plain text; `-f` follows it |
| `coeus history [targets]` | past jobs: who ordered what, how it ended, how long it took |
| `coeus cancel <targets>` | stop queued or running jobs before they activate |
| `coeus catch-up <targets>` | have machines look up the ref they follow now, and catch up if it moved; `--skip-unreachable` |
| `coeus rollback <host> [--to n]` | switch back to an earlier generation, as a job like any other |
| `coeus generations <host>` | the machine's system generations |
| `coeus reboot <host>` | reboot, once nothing is activating |
| `coeus bootstrap <host> --to <user@address>` | bring a machine that runs nixos, or a mac, into the fleet; without a host, list the bootstraps in progress |
| `coeus doctor [targets]` | problems and how to fix them; `--fix` on a mac walks through the one permission it needs |
| `coeus web` | serve the fleet's dashboard, live, to browsers signed in on the tailnet; `--fixture instrument` serves a simulated fleet instead |
| `coeus keygen` | a new fleet key |
| `coeus push keygen` | a new VAPID key for push notifications: the private half on stdout, the public half on stderr |
| `coeus push test` | send a test notification to every subscribed device and say how each went |
| `coeus completions <shell>` | completions for bash, zsh, fish and nushell |

targets are machine names, `@all`, `@<tag>` from the inventory, and `!name` or `!@tag` to leave some out. names outside the inventory are reached as tailnet hostnames. a machine the local tailscale sees offline counts as unreachable at once, with the time tailscale last saw it, instead of after the connect timeout. `status`, `history`, `generations` and `doctor` take `--json`, and `deploy` exits 0 when every job succeeded, 1 when one failed, and 2 when a machine could not be reached. `catch-up` exits 2 when a machine could not be reached or could not look its ref up.

## setting a machine up

enable the module. the flake exports `nixosModules.default` and `darwinModules.default`:

```nix
services.coeus = {
  enable = true;
  keyFile = config.age.secrets.coeus-key.path; # `coeus keygen`, shared by the fleet
  readKeyFile = config.age.secrets.coeus-read-key.path; # optional: a key that may only watch
  flake = "git+https://github.com/you/nix";
  follow.ref = "deployed"; # optional: catch up with this ref on its own
  hosts = {
    # the cli's inventory, for @all and tags
    lab.tags = [ "nixos" "canary" ];
    altar.tags = [ "darwin" ];
  };
};
```

the first switch that enables it comes from `coeus bootstrap` (below), or from somewhere else, like `nixos-rebuild` or `darwin-rebuild`. from then on coeus deploys the machine, coeus itself included.

on nixos, `coeusd` runs as root under systemd and opens its port on `tailscale0` with `openFirewall`. on macos it runs as a root launchd daemon. macos asks for one thing by hand: full disk access for `coeus-launcher`, the program deployments and nix-darwin's activation at boot run under. nix-darwin needs it to create or delete users and to update the apps in `/Applications/Nix Apps`, and macos only lets a person grant it. run `coeus doctor --fix` on the mac and drag `coeus-launcher` into the list it opens. a mac whose configuration installs no apps and leaves its users alone deploys without it.

## bringing a machine in

```sh
coeus bootstrap nova --to nixos@192.168.1.40
```

run from your checkout of the configuration repository on an admin machine (one whose identity opens every secret), it takes a machine that already runs nixos, or a mac, all the way into the fleet:

1. **reach**: ssh to the machine, show the host key it presents so you can compare it on its console, pin it, learn what the machine is, and put a per-machine session key in root's `authorized_keys`, so a run keeps root after the first switch removes the stock user
2. **nix**: on a mac without it, install determinate nix, and move aside the `/etc` shell files nix-darwin would refuse to replace
3. **enroll**: read the machine's age recipient where the contract keeps its identity, writing a new post-quantum identity there when it has none, ask the repository's questions, write the machine's files and make its own secrets in a private clone (`~/.local/state/coeus/bootstrap/<host>/repo`, so your checkout is never touched), and commit them on `coeus/bootstrap/<host>`
4. **rekey**: move the branch onto the base branch's head and re-encrypt every secret whose recipients changed, reading the admin's identity once through `sudo`
5. **push**: push the branch and open a draft pull request
6. **switch**: ship the clone, and the inputs only the admin can reach, into the machine's store and switch it with the coeus its own configuration pins, as an ordinary job guarded like any deployment: a switch that fails or leaves the machine unreachable rolls itself back. when nixos refuses to switch live (a pre-switch check, such as a new dbus implementation), the run boots the system instead and reboots into it, as nixos asks. on a mac, nix-darwin's first activation writes where only full disk access may, which only a person at the mac can grant: the run opens system settings on its screen and waits for the grant
7. **answer**: wait for its `coeusd` on the tailnet
8. **reboot**: offer one when it runs a kernel it did not boot
9. **review**: write what happened into the pull request and mark it ready
10. **cleanup**: take the session key out again, over the tailnet when it can, since the configuration may have closed ssh everywhere else

merging the pull request is what tells every other machine about the new one. stop it whenever you like: ctrl-c, a dropped connection, a dead laptop. a switch keeps going on the machine, and running `coeus bootstrap nova` again picks up from whatever it finds: it keeps no record of its progress, only how to reach the machine, your answers, what the machine was before its first switch and its age recipient. a second run of the same machine while one is going is refused, naming the first one's pid.

| option | |
| ------ | - |
| `--to <destination>` | how ssh reaches the stock machine; an alias of your ssh config works. saved for later runs |
| `--repo <dir>` | your checkout, the current directory by default. saved |
| `--base <branch>` | the branch of origin to enroll onto and open the pull request against, origin's default branch by default. saved |
| `--answer <id>=<value>` | answer a question ahead of time; without a terminal, every question needs one |
| `--identity <file>` | the identity that opens every secret, the contract's by default |
| `--host-key SHA256:…` | trust the key with this fingerprint without asking |
| `--retry` | order the switch of the same commit again after it failed; otherwise a failed switch waits for a fix on the branch |
| `--forget` | take the session key out of the machine if it can, and drop everything the admin keeps of this bootstrap; the branch and pull request stay |

`coeus bootstrap` with no host lists the bootstraps in progress and how each last ended. it exits 0 once the machine is in, 1 when a step failed or waits for you, 2 when the machine could not be reached and 130 when you detached. coeus adopts machines only: it never partitions or wipes a disk, and never pushes to the base branch.

the coeus the machine's configuration pins must know `coeusd adopt`, which admits the first switch while no `coeusd` runs yet.

## the bootstrap contract

coeus knows no repository layout. what a new machine adds, what to ask about it and who opens each secret come from a plain nix file at `.coeus/bootstrap.nix`, evaluated with builtins only:

```sh
nix eval --json --file .coeus/bootstrap.nix --apply '<function>'
```

so the file evaluates with no flake, no fetched input and no `--impure`. this is schema version 2.

```nix
{
  version = 2;
  identity = "/etc/age/host_key"; # where every machine keeps its age identity
  questions = input: [ question ];
  enroll = input: enrollment;
  recipients = path: [ "age1pq1…" ] or null;
}
```

every secret is encrypted to hybrid post-quantum age recipients (ML-KEM-768 + X25519, what `age-keygen -pq` makes) and to nothing else. an ssh or X25519 recipient opens to whoever runs Shor's algorithm on its public key, and a secret in a repository is kept, and copied, for years. `identity` is where every machine keeps its own identity, with its recipient beside it in `<identity>.pub`, readable by anyone: an admin opens every secret with its own, and a new machine without one gets one from the run, made on the admin and written there as root, the key readable by root alone. a key already there is never replaced. the machine's configuration keeps it from then on. version 1 encrypted to ssh host keys; coeus refuses it now, saying the contract needs updating.

**the input** every function gets is `{ name, hostKey, recipient, facts, answers }`:

- `name`: the machine's name in the fleet
- `hostKey`: the pinned ed25519 host key, `"ssh-ed25519 AAAA…"`, with no comment
- `recipient`: the machine's age recipient, `"age1pq1…"`, which its secrets are encrypted to
- `answers`: question id to answer, every value a string (a choice's value, `"true"` or `"false"`, or the text). questions not answered yet are absent
- `facts`, the machine as its stock system showed it:

| fact | |
| ---- | - |
| `platform` | `"nixos"` or `"darwin"` |
| `system` | `"x86_64-linux"`, `"aarch64-linux"`, `"aarch64-darwin"` or `"x86_64-darwin"` |
| `osVersion` | the nixos release (`"26.05"`) or the macos version (`"26.6.2"`) |
| `stateVersion` | the running system's `system.stateVersion`; `null` on a mac |
| `hostname` | what the machine calls itself now |
| `efi` | a bool |
| `bootLoader` | `"systemd-boot"`, `"grub"`, `"limine"` or `null` |
| `bootDevice` | grub's device, or `null` |
| `hardwareConfig` | `nixos-generate-config --show-hardware-config`; `null` on a mac |
| `timeZone` | an iana name, or `null` |
| `loginUser` | the user ssh logged in as |
| `mainUser` | on a mac the console user; on nixos the login user unless that is root, else `null` |
| `cpus`, `memoryMib` | integers |
| `nixVersion` | `nix --version`'s version, or `null` |

**`questions input`** is a list of `{ id; prompt; kind; choices ? [ { value; label; help ? null; } ]; default ? null; pattern ? null; }`, `kind` being `"choice"`, `"confirm"` or `"text"`. coeus asks the first question whose id is not in `answers`, then calls `questions` again with the answer added, so a question may depend on an earlier one. a confirm's default is `true`, `false`, `"true"` or `"false"`; a text's `pattern` is a regular expression its answer must match whole. answers are saved as they come and never asked twice.

**`enroll input`** says what the machine adds:

```nix
{
  files = { "hosts/nova/flake.nix" = "…"; };     # written when absent, never edited
  secrets = { "hosts/nova/password.age" = { kind = "password"; prompt = "…"; }; };
  firstSwitch.installBootloader = true;          # NIXOS_INSTALL_BOOTLOADER=1 on the first switch
  messages = {
    enroll = "feat(nova): join the fleet";       # the enroll commit's subject
    rekey = "chore(secrets): rekey for nova";    # the rekey commit's subject
    title = "feat(nova): join the fleet";        # the pull request's title
    body = "…\n";                                # the pull request's body above coeus's own section
  };
  notes = [ "what only a person can do" ];       # said when the run ends
}
```

paths are relative to the repository, normalized, and never under `.git`; a file that is on the base branch already means the machine is enrolled there, and the run stops. a secret is made only when its file is absent, by one of four generators, in memory, and encrypted straight to its recipients:

| `kind` | makes |
| ------ | ----- |
| `password` | a password typed twice (`prompt`), stored as a sha512-crypt hash, which `hashedPasswordFile` takes |
| `ssh-ed25519` | an openssh ed25519 private key (`comment`) |
| `random` | `bytes` random bytes (32 by default), as lowercase hex |
| `text` | a value typed once (`prompt`), such as a token |

a password or a text needs a terminal.

**`recipients path`** returns the age recipients that must open a `.age` file, or `null` for one the repository does not manage. coeus asks for every tracked secret in one evaluation and rekeys only those whose age header holds another number of recipients. a post-quantum stanza names nobody, on purpose, so the count is all a header can be compared on; a bootstrap only ever adds a machine, which the count always shows. a secret still encrypted to an ssh or X25519 recipient, or to one coeus does not know, stops the run instead: rekey it by hand. coeus asks for a new machine's secrets after writing its files, so the rules may read the machine's own recipient file. agenix's `secrets.nix` can derive its rules from the same function, so the two never disagree.

**errors.** a contract that refuses (`throw "write hosts/nova/boot.nix by hand"`, a missing answer, a name it does not take) is shown in its own words, and the run stops at the step that asked. output with an attribute the schema does not name is refused, so a typo fails loudly. a repository without the file, or with another `version`, is refused saying whether coeus or the contract needs updating.

## rollouts from github actions

the workflow joins the tailnet as `tag:ci` through a tailscale oauth client, then runs:

```sh
coeus deploy @all --rev "$GITHUB_SHA" --ref main --canary @canary --skip-unreachable
git push --force origin "$GITHUB_SHA:refs/heads/deployed"
coeus catch-up @all --skip-unreachable
```

canaries go first, and the rest only follow if they succeed. a failed machine fails the run. when everything that answered succeeded, the workflow moves a `deployed` branch to the commit, and machines following `deployed` catch up when they come back online. `coeus catch-up` has every machine that answers look `deployed` up at once: without it, a machine that took the commit by order shows it holding `deployed` until its next scheduled look. give `tag:ci` access to port 45729 and nothing else.

## machines that are mostly off

`deployed` is the last commit the fleet took without a failure, so a machine that was off or asleep through any number of rollouts switches straight to it, without anyone ordering it:

- 30 seconds after `coeusd` starts, right after the machine wakes up, and whenever `coeus catch-up` asks, it looks `deployed` up. while it can't reach the repository it looks again after 30 seconds, doubling the wait up to the follow interval.
- a catch-up that fails before building, which is where a network that comes and goes shows up, is tried again after 1 minute and then 2, three tries in all. one that fails while building or activating waits for `deployed` to move.
- shutting the machine down while it fetches or builds only pauses the catch-up: the job runs again after the next boot, keeping whatever it already built.
- a machine switched by hand after `deployed` last moved keeps what it runs until the fleet moves on.

every successful lookup, scheduled or asked for, rewrites `/run/coeus/follow.json` (`/var/run/coeus/follow.json` on macos, `follow.stateFile` in the module, `null` to turn it off), readable by every user and replaced whole, so a program on the machine can act on what the whole fleet has rolled out:

```json
{ "ref": "deployed", "rev": "<40 hex digits>", "committed": 1794942959, "checked": 1794943200 }
```

`committed` is the commit's time, exactly the flake's `lastModified`, and `checked` when the lookup succeeded, both in unix seconds. a failed lookup leaves the file as it was, so `checked` only ages while the repository is out of reach, and a reader should stop trusting a file it last checked long ago. a write that fails is logged and changes nothing else. a dns reconciler like norn, for example, deletes a record shared by the fleet only once `committed` is at least the `lastModified` of the configuration that dropped it.

## push notifications

coeus sends web push notifications to the devices you subscribed, the dashboard on your phone's home screen or a desktop browser tab, through [gjallar](https://crates.io/crates/gjallar). the module renders `[settings.push]` into both `coeusd.toml` and the cli's `coeus.toml`:

```nix
services.coeus.push = {
  origin = "https://coeus.example.com"; # the vapid subject, and where a tap leads
  vapidKeyFile = config.age.secrets.coeus-push-vapid.path;
  subscriptionsFile = config.age.secrets.coeus-push-subscriptions.path;
};
```

the vapid key is the base64url of a p-256 private scalar. `coeus push keygen` prints it on stdout and the public half, the page's `applicationServerKey`, on stderr, so the secret goes straight into agenix without landing on the screen:

```sh
coeus push keygen 2> vapid.pub | agenix -e secrets/coeus-push-vapid.age
```

the subscription file is a json array of what each browser's `PushSubscription.toJSON()` gave, with a name beside it. the name is all coeus ever prints, since the endpoint and its keys are enough to push to that browser:

```json
[{ "name": "iphone", "endpoint": "https://web.push.apple.com/…", "keys": { "p256dh": "B…", "auth": "…" } }]
```

both files are read at every send, so a deploy that changes them needs no restart. where they are still age files, as in a ci checkout, `identityFile` (`identity_file`) names an age identity file (`age-keygen -pq` makes a post-quantum one) or an ssh private key that opens them in memory, and nothing is ever written in clear. `coeus push test` sends "coeus test · from <host>" and prints one line per device:

```text
[✓] iphone: delivered
[⚠] old-laptop: gone (410): the device dropped this subscription, remove it from the list
[✗] desktop: refused (403): VapidPkHashMismatch
[•] ipad: retry later: the push service answered 429
```

a gone subscription stays in the file until you take it out, and a `VapidPkHashMismatch` is a subscription made under another vapid key, which the browser has to make again. what a push service answers never changes an exit status: `coeus push test` fails only when the settings or their files can't be used.

`coeus deploy` and `coeus rollback` push one notification for each order they follow to its end, never one per machine. it names the commit and its subject (when the repository you run it from has that commit), counts the machines that got there, and lists the ones that failed, were held back or are still pending:

```text
Deployed 3f2a9c1 · 4 of 6
chore(flake): bump nixpkgs
4 switched in 6m40s
pending: laptop-mac, desktop-nixos (asleep)
```

a machine that is asleep or out of reach is pending, not failed, since it catches up once it's back. only a failure or a refusal makes the notification urgent. a tap opens the deployment in the dashboard. the tag comes from the action and the commit, so a retried ci run replaces the notification from the run it retries instead of stacking a second one. a detached deploy doesn't know how things ended, so it sends nothing. sending waits at most ten seconds and, like everything push does, never changes the exit status. a device that comes back gone is a warning on stderr and a line in the GitHub Actions step summary.

`coeusd` speaks for the machine when it catches up on its own. a deploy's jobs are left to the deploy's own notification above, so a fleet-wide rollout never turns into one notification per machine. a catch-up that worked always says so. one that failed says so only when the machine stops trying that commit: a failure past evaluating does it at once, while one before building, usually a network not up yet after a wake, is tried twice more within minutes and speaks on the third. every notice of a machine shares one tag, so the next replaces it on the lock screen, and a tap opens the job's log:

```text
laptop-mac caught up to 3f2a9c1
switched in 4m10s

laptop-mac stopped catching up to 3f2a9c1
failed fetching 3 times: could not resolve github.com
tries again when deployed moves
```

the machine's history holds the tries, so a restart never repeats a notice. a `coeusd` restarting into a newer version waits up to ten seconds for the notices still on their way. a cancelled or superseded catch-up says nothing, and what a push service answers only lands in the journal.

the dashboard is where a device subscribes. give it the public key and the same list, and nothing else, since it never sends. it reads the list on every request as its own user, `coeus-web` (`_coeusweb` on macos), so it gets a copy that user owns, and a device shows as on right after the switch that adds it:

```nix
age.secrets.coeus-push-subscriptions-web = {
  file = ./secrets/coeus-push-subscriptions.age;
  owner = "coeus-web";
};

services.coeus.web.push = {
  publicKey = "BBgq…"; # what `coeus push keygen` put on stderr
  subscriptionsFile = config.age.secrets.coeus-push-subscriptions-web.path;
  edit = "agenix -e secrets/coeus-push-subscriptions.age"; # shown beside a new entry
};
```

settings has a notifications section, and the signed-in page a "turn on notifications" button under "open the fleet". a tap subscribes (safari asks only during one), and the app shows the entry to add to the list, name and all, with a copy button and the `edit` command. `/api/push` answers the key and, for each subscription in the list, the first 16 hex digits of its endpoint's sha-256. the app hashes its own the same way, which is how it knows "subscribed, not in the list yet" from "on" while the server learns nothing it didn't have. a subscription the browser replaced, or one made under a key the server no longer serves (which the app makes again on its own), shows as changed, with the new entry to put in place of the old one. turning it off shows the name to take out. on an iphone only the home screen app gets notifications, so a safari tab says to add it there. without `services.coeus.web.push`, `/api/push` is a 404 and the app offers nothing.

safari shows the fleet's declarative messages by itself and opens their link on a tap. elsewhere the service worker shows them, anything it can't read as a plain "coeus" (a site whose push shows nothing loses the permission), and a tap opens the screen they name in the window already open, or in a new one.

## how a deployment runs

each job is a directory under `/var/lib/coeus/jobs` holding its order, an append-only log and, once finished, a summary. `coeusd` hands the job to a runner it starts through the service manager, a transient systemd unit or a transient launchd job, so the runner survives `coeusd` restarting, crashing or replacing itself with a newer version in the middle of a switch. the runner:

1. fetches the pinned commit with nix's own fetchers,
2. evaluates the machine's system and stops early when the machine already runs it,
3. builds it, logging nix's internal json so the progress bars and nom can read it,
4. diffs the closure against the running system,
5. switches, with `switch-to-configuration` on nixos or nix-darwin's `activate`,
6. checks the machine is still reachable, and switches back if it isn't.

one job runs at a time, and at most one deployment and one build wait behind it, the deployment first. a newer order replaces the waiting one of its kind, so ordering a `--build` never costs you a deployment. `--now` replaces a job that hasn't started activating. a `coeusd` that starts up finishes the bookkeeping of whatever it finds on disk.

nix sometimes hangs without a word, and a job that never ends would block every deployment after it. so when a nix command prints nothing for two hours, the runner stops it, the job fails with what nix said last, and the next one starts.

## the protocol

`coeus` and `coeusd` talk over tcp encrypted with noise (`NNpsk0_25519_ChaChaPoly_BLAKE2s`) under the fleet's pre-shared key. packets are postcard-encoded and numbered by `#[packet_enum]`; every connection starts with a hello that names the machine and checks both ends speak the same protocol version.

a daemon can accept a second key, `read_key_file` (`readKeyFile` in the module), for things that should see the fleet and never touch it. the first noise message only decrypts under the key the client used, so coeusd tries the fleet key, then the read-only one, and the one that opens it decides what the connection may ask. a read-only connection may watch, read history, generations, the machine's vitals and the commits behind a revision it has, and attach to a log as plain frames. everything else gets `this key may only read` and the connection stays open: deploy, cancel and reboot obviously, but also resolving a ref, which makes the daemon fetch git, catching up, which can start a job, uploads, and a drawn attach, which spawns nix-output-monitor on the machine. `Role::allows` names every packet with no wildcard, so a new one does not compile until someone decides. coeusd refuses to start when both keys are the same.

## the dashboard

<picture>
  <source media="(prefers-color-scheme: dark)" srcset="docs/dashboard-dark.webp">
  <img src="docs/dashboard-light.webp" alt="the dashboard on a desktop, halfway through a rollout to a simulated fleet of six: a dial with a stretch of marks for each machine, lab filling up blue at 211 of 388 builds and desktop-nixos stopped in red, the failed build and two waiting reboots beside it, and every machine's job on one clock below">
</picture>

<picture>
  <source media="(prefers-color-scheme: dark)" srcset="docs/phone-dark.webp">
  <img src="docs/phone-light.webp" alt="the same rollout on a phone, three screens side by side: the fleet's dial, the log of lab's job with the time to scrub along at the bottom, and the deployment wave by wave with a small ring for each machine">
</picture>

the fleet opens on a dial. every machine has its stretch of it, always the same one: the marks fill as its job moves along, stop in red where a job failed, and thin out to dots while the machine is asleep. the middle says what matters most right now, usually how long the rollout has run, what is being built and about how long is left. "needs you" beside it lists only what a person has to do something about: a failed deployment and what broke, a machine that waits for a reboot. a preview build that failed changes no machine, so it stays in the history and out of that list. under it every machine's job lies on one shared clock, wave by wave, with cpu, memory and disk at the end of its row.

a machine shows what it runs and how far that is behind the ref it follows, its vitals, what it did and its generations. a deployment shows the same clock for its machines alone, the packages it changed, and why a machine failed. a job is its log on that clock: phases, then every build as a bar, then the lines. scroll the log and the hand moves along the clock, drag the hand and the log follows. a failed job starts with nix's own reason and a button to the line that says it. the address names the line you picked, so you can send someone to line 3008 and they land there.

on a phone the three places live in a bar under your thumb, and a job's log swaps that bar for one that jumps to the next error, to the end, searches, and scrubs. on a desktop the machines stay on the left, and `ctrl k` or `⌘ k` finds a machine, a deployment or an order to give.

### how it knows

`coeus web` watches every machine of its inventory with the read-only key and keeps one copy of the fleet, built by a single task from each machine's views. every machine, running build and deployment in it carries the number of the change that last touched it. a machine's view holds only its newest jobs, so coeus web asks each machine once for the history behind them (500 jobs) and keeps it while the machine is out of reach. every 5 s, and only while a browser watches, it asks each connected machine for its vitals, and it looks up the subject of every commit the fleet names, once, on whichever machine has it. a coeusd older than 0.23 knows neither question, so its row has no numbers and its commits stay hashes.

it reads `/etc/coeus/web.toml` (`web.example.toml` shows it), serves the built app from `--web-dir` (`COEUS_WEB_DIR`) and everything else under `/api`, on a unix socket only its own user can open, for cloudflared. anyone gets the app and `/api/hello` (where to sign in, the build, the schema, whether orders are taken). everything else under `/api` is an empty 401 without a session.

### signing in

signing in is a separate site, served over tls with the machine's own `*.ts.net` certificate on its tailnet addresses alone, so nothing that comes through cloudflare can reach it, whatever it carries. the app, loaded from the public origin, makes a p-256 key pair the browser won't export and posts its public half to `/auth/session`, signed. wireguard vouches for the caller's tailnet address, `tailscale whois` names the login and node behind it (any local user may ask; no operator needed), and a node gets a session when the tailnet policy grants it the app capability (`r3dlust.com/cap/coeus` unless `signin.capability` says otherwise) toward the serving host, or, for a user's node, when its login is in `signin.logins`. a tagged node has no login, so only a grant lets it in. `/auth/ping` answers 204, which is how the app knows it is on the tailnet. both routes let in the public origin alone, private network access preflights included.

a session is a token every serving host checks on its own: an hmac, under the fleet's session key, over the login, the node, the browser's public key and when it ends, a week after signing in. the key file holds one or more keys, 64 hex digits a line; the first signs and all of them check, so rotating means putting a new key first and dropping the old one a week later, or right away to end every session. every request also carries `Coeus-Proof: <ms>.<signature>`, the private key's signature over the method, path and query, that moment and the token's hash. a copied token is useless without the browser that holds the key, and a captured proof replays only within two minutes, on the same request, which needs no nonces shared between hosts. a stream ends when its session does, with an `expired` event. signing in again on the tailnet makes a new one, so off the tailnet a session runs out a week after the last sign-in.

### what it sends

`/api/stream` is server-sent events: a snapshot, then each thing again, whole, whenever it changes, with `<epoch>.<number>` as the id. come back with the last id as `Last-Event-ID` and you get only what changed since, unless the process restarted, or you were gone so long it forgot a removal, in which case you get a snapshot. a browser is nothing but that id, so one that stops reading costs no memory: when it reads again it gets the latest of each thing once, not everything it missed. a build's numbers go out at most every 250 ms, the rest within 50 ms. with nothing to say it still sends an empty comment every 15 s, and a browser that hears nothing for 20 s takes the connection for dead and asks again, so a phone that wanders off the wifi doesn't sit on old numbers. until it is back the clocks on the page stand still, and after 5 s it says from when it is.

a job's log is read from its machine once, by one task, however many browsers ask. coeus web turns nix's json, coeus's own events and whatever the builders printed into typed lines, each under the name of the derivation that printed it, and works out the report on the way: phases, builds, downloads, the closure diff, and the cause when it failed. what only repeats is marked as detail, which the app leaves out until you ask. the same log always gives the same lines, so line 3008 is line 3008 on every serving host. `/api/machines/<host>/jobs/<id>` is the report, `…/log?from=<line>` the lines so far, `…/log/live?from=<line>` the ones after them as they come, and `…/diff` the packages. up to 64 MiB of logs stay in memory, the least recently read going first.

### orders

the app can deploy, cancel, catch up, roll back and reboot, once you let it:

```nix
services.coeus.web.control.enable = true; # on every serving host, or on none
```

it is off by default because it gives coeus web the fleet key (`control.keyFile`, which is `keyFile` unless you say otherwise). the key places orders and nothing else, watching stays on the read-only one, and coeus web refuses to start when the key it was given is a read-only key.

orders go to `POST /control` on the sign-in site, which only answers on tailnet addresses, so nothing that comes through cloudflare can place one. the app finds a serving host that answers and signs the order with the session's key, over a digest of the exact body. the serving host asks tailscale who is calling, checks that the policy still grants them access, that the session belongs to that same login on that same device, and that this signature has not been used before. then it orders each machine and answers with what each one said. who ordered what, from which device, and every refusal, lands in the journal.

a deployment gets its id on the phone, and a machine never runs the same id twice, so sending one again, even through another serving host, does nothing. a rollback, a reboot and a cancel want the button held down for most of a second, since a pocket can tap but it rarely holds. away from the tailnet the app still shows everything and says why it can't order.

a few things to know before you turn it on. whoever controls the public hostname decides what code your signed-in browser runs, and that code can sign an order. the cloudflared that coeus web starts runs as the same user, so it can read the key too. turn control on only if you trust your cloudflare account as much as your fleet key. tailscale vouches for a device, not for the person holding it, so grant access to phones and laptops that are yours alone and not to a box other people or containers use. and a device you take out of the tailnet policy can still order for up to a minute, which is how long an answer from tailscale is remembered.

### serving it

a serving host connects to the cloudflare tunnel in `[settings.web.tunnel]` only while it can serve. every 2 s it checks that tailscale runs, holds its long poll to the coordination server and warns about neither that server nor its relays, and that its own coeusd shows its view to the read-only key on 127.0.0.1. three passes in a row bring the tunnel up and five fails in a row take it down, so a coeusd restarting into a new version, which listens again within tens of milliseconds, never bounces it. no other machine is asked, so the last host standing keeps serving. cloudflared runs as coeus web's child, `cloudflared tunnel --config cloudflared.json --protocol quic run` with a 10 s grace period, the config written beside the origin socket: the tunnel, its credentials, and the socket as its only ingress (`--url unix:` would carry raw tcp over websockets instead). leaving the tunnel sends it SIGTERM, then SIGKILL 15 s later; one that dies while the host is ready comes back after 1, 2, 5, then 10 s. it stays in coeus web's process group, so systemd's control group and launchd's process group (with `AbandonProcessGroup` false) take it down with coeus web however that dies.

on a serving host the module runs it, beside `readKeyFile` and the `hosts` it shows, in order:

```nix
services.coeus.web = {
  enable = true;
  publicOrigin = "https://coeus.example.com";
  # 64 hex digits a line (`coeus keygen`), the same file on every serving host
  sessionKeyFile = config.age.secrets.coeus-session-key.path;
  # every serving host's, so the app finds whichever answers
  signin.urls = [ "https://lab.tail0000.ts.net:45730" "https://altar.tail0000.ts.net:45730" ];
  tunnel = {
    id = "6f1c2a9e-3b7d-4e58-9a0c-d2e4f6a8b1c3"; # `cloudflared tunnel create`
    credentialsFile = config.age.secrets.coeus-tunnel.path;
  };
};
```

on nixos it is `coeus-web.service`, running as the `coeus-web` system user in a tight sandbox, which cloudflared and the tailscale cli it runs share. it gets the read key, the session key and the tunnel's credentials as systemd credentials, so they can stay root's, and keeps the origin socket and cloudflared's config in `/run/coeus-web`. the credentials are linked from `/run/credstore`, where systemd leaves out one whose file is missing instead of failing the start, and coeus web then names the file in the journal and tries again a minute later, so a secret that isn't there yet never fails the switch. `coeus-web-cert` asks tailscaled for the machine's `*.ts.net` certificate when coeus web starts and every hour after, which needs https certificates enabled for the tailnet, and coeus web picks a renewed one up without restarting. `signin.certFile` and `signin.keyFile` point it at one you already have instead. the sign-in port opens on the tailscale interface alone. on macos it is a launchd daemon running as `_coeusweb` (uid 471, `services.coeus.web.uid`), which must be able to read the files it is given, agenix's `owner`. there it keeps everything in `/var/lib/coeus-web`, since `/var/run` empties at boot and only root could make its directory again. either way it logs at info, to the journal or `/var/log/coeus-web.log`, so the host becoming ready, and the tunnel coming and going, show there.

`coeus web --fixture instrument` runs the same site over a simulated fleet on `127.0.0.1:7979`, with sign-in on that same address taking anyone as the fixture's viewer under a session key made up per run (`--open` skips signing in): six machines in the middle of a rollout, a failed build, a laptop that wakes to catch up, and then it all starts over (about 108 s). it never dials a coeusd. one seeded generator draws every number, so a moment looks the same however the clock got there. `POST /fixture/seek?t=<seconds>` moves the clock there and holds it, `&speed=1` runs it from there, and the answer, which comes once the site shows that moment, says what time it is in the simulated fleet, for a test to pin the browser's clock to.

the simulated machines take orders like real ones, under the same queueing and follow rules: a deploy takes 20 to 60 simulated seconds, a rollback 5 to 10, a reboot about 20 out of reach, and a commit that breaks a machine in the story breaks it again. an order counts from the moment the clock shows, shows up even while the clock is held, and is forgotten once the clock moves back or the story starts over. with `--open`, `POST /control` takes orders unsigned from the site's own page or from no page at all, like curl; that door only ever leads to a simulated fleet.

## development

```sh
nix develop -c cargo test   # unit and end-to-end tests over the real protocol
nix flake check             # the package and clippy, plus nixos vms running coeusd and coeus web on linux
```

the dashboard lives in `web/`, a svelte 5 app that vite builds into static files. `bun run dev` serves it with hot reload, talking to `cargo run -- web --fixture instrument`, and `nix build .#coeus-web` builds what ships. its checks hold each route's cold path, what the entry and the module that draws the route load before it renders, to its line in `web/perf-budget.json` (gzipped js and css; the fleet within 54 KiB of js, `/signin` within 30) and the built css to animating only `transform`, `opacity` and `clip-path`. after changing its dependencies, run `nix develop -c lock-web` so nix fetches the same ones.

the app reads `/api/stream` with `fetch`, checks every message against the generated types as it comes in (`web/src/lib/wire/parse.ts`), and keeps one copy of the fleet that every screen reads. `web/src/lib/derive/` turns that into what a person is told, as plain functions, so the same machine reads the same in the dial, the list and the finder. a screen is one file in `web/src/lib/screens/`, and the code of all but the fleet loads once the first one is up.

the page itself scrolls, on every screen, so ios treats it as any other page: its bars, its bounce, a tap on the clock to go up. in the home screen app the page starts under the status bar, in the page's own color, and the bar at the bottom reaches the edge of the glass with its buttons clear of the home indicator. ios reads how the status bar should look when the icon is added, so an icon added before 0.23 has to be added again. history is the browser's own, one entry a screen, and each entry remembers how far it was scrolled.

a log gives every line its place without drawing it: the font is one column wide, so the height of 20,000 wrapped lines is arithmetic. only the lines within a window's height of the screen are in the page. at its end a running log follows, and moving up lets go. everything that moves animates only `transform`, `opacity` or `clip-path`, and stays still under reduced motion.

`bun run test` runs the unit tests: the parser against every message in `contract/web.json`, and what the screens say about each machine and deployment. `nix develop -c e2e` builds coeus and the app and runs the end-to-end tests, live updates, navigation, the log, orders, signing in and renewing, notifications, the offline answers and the service worker, on a webkit phone and a chromium desktop, each worker against its own `coeus web --fixture instrument`.

the app signs itself in. on a device without a session it stays on `/signin`, asks every sign-in address `/api/hello` names for `/auth/ping` every 3 s, and signs in through the first that answers, which only happens on the tailnet. chrome counts a tailnet address as the local network and asks before it lets a public page reach one, so the page says when that was refused and signs in the moment it is allowed. the key pair lives in indexeddb as keys the browser won't export, next to the token, and every request to `/api` is signed with it. a session the server stops taking sends the app back there, saying it ended, and a session past a day old renews itself, unseen, whenever the app comes to the screen on the tailnet, so off it a session lasts a week from the last time the device was on. the sign-in page and the fleet load apart, so signing in loads none of the fleet's screens.

the fleet the stream last sent stays in indexeddb too, and a launch draws it at once, until the stream's own snapshot replaces it. a stream that breaks and is back within 5 s, as it does whenever you come back to the app, says nothing. after that a line on top says how old the fleet on screen is. a 530 from cloudflare, or the offline worker's marked 503, means every host is down, and the app asks again every 15 s. a service worker precaches each build and answers every navigation with the cached shell, so the app opens with no network at all and leaves `/api` alone. a new build waits for the next launch, a page that misses a file, as while a deploy has reached only some of the hosts, reloads until one that has it answers (the 404 says `no-store`, so cloudflare doesn't keep it), and a navigation with no shell cached that cloudflare answers 530 gets the build's copy of the offline worker's page.

`web/tests/matrix/states.ts` lists every state the dashboard can be in, each as a moment on the simulated fleet's clock, a page to open, and what the network answers or a person does before the screenshot. states the simulation never reaches, like a host that refuses the read key, rewrite the stream on its way into the page. `nix develop -c matrix` builds coeus and the app and runs every state in light and dark, on a 390x844 phone and a 1440x900 desktop, with full and reduced motion. each worker starts its own `coeus web --fixture instrument` and its own browsers. chromium opens every cell and webkit the phone ones, and each cell gets a screenshot, 2 s of the page at rest and, where the state moves, 10 s of live updates. chromium reports long tasks, dropped frames, layouts, style recalcs, paints and the area they cover, main-thread and raster time, composited layers, dom nodes, the heap and the page's gpu memory. every animation the page starts has to move only `transform`, `opacity` or `clip-path`, the same rule the css check holds. the run writes `web/test-results/matrix/` and fails on anything over `web/matrix-budget.json`. a stream message may cost the style recalcs and layouts that chromium spends on one digit rolling in by itself, plus two recalcs and half a layout for a dot whose ring outlasts the rolls; every run measures that first on a page of its own and prints it, and the budget keeps the measurement beside the allowance. dom growth counts what the page gains while a state holds still, at rest and again once the live window stops and the clock holds, so it finds leaks rather than what the updates added. `--only screen=fleet` (or `state=`, `theme=`, `viewport=`, `motion=`, `engine=`) narrows it, `--trace` keeps the traces for perfetto, and `--repeat 5` runs each live window five times and keeps the median, since a laptop drops a frame now and then all by itself.

the matrix is not part of `nix flake check` or ci. it's for when you change the dashboard. `nix develop -c matrix-diff` photographs every state at `origin/main`, or at a revision named first (`matrix-diff v0.21.0 --only screen=fleet`), then runs the whole matrix on your tree and lists each screen whose screenshot changed, with a picture of the pixels that moved in `web/test-results/matrix-diff/head/against/`, and each state that is new, gone or no longer reached. both runs draw on your machine, since an amd and an intel cpu draw some pixels differently, and both take your tree's states, so a screen differs only where the app does. the base builds with nix, so a released revision comes from the cache. look at every changed screen, including the ones you meant to change. run it with nothing else on the machine: a long task is wall time, and three matrices built side by side counted long tasks in cells that have none on their own.

the web dashboard's types live in `src/web/view.rs`. `web/src/lib/wire/types.ts` and `contract/web.json`, an example of every message, are generated from them, and the tests fail until both are rewritten with `COEUS_BLESS=1 nix develop -c cargo test web::`.

when every serving host is down, cloudflare answers the dashboard's address with its own error 1033 page, and the free plan can't swap it for yours. `worker/` is a cloudflare worker for the dashboard's route that can. it passes every request through untouched, and when the tunnel answers 530 or the origin can't be reached, a page load gets coeus's own offline page (a 503 that checks again every 15 s and reloads once a host is back) and anything else gets `503 {"offline":true}`. the page splices in the app's `web/src/lib/ui/tokens.css`, so it can't drift from the dashboard's colors. `lib.offlineWorker { hosts = [ ... ]; }` builds it into one es module with `builtins.toFile`, which gives it the same store path on every system, as norn's `cloudflare.fleet.workers.<name>.module` requires of every peer. `nix build .#offline-worker` builds it for the fleet's servers, and `nix flake check` runs `worker/worker.test.ts` against that build.

every pull request checks the flake on every system the fleet runs: `nix flake check` on x86_64-linux, the vm tests included, and on aarch64-darwin, where a nix-darwin system serving the dashboard evaluates, and every check but the vm tests on aarch64-linux. its commits must follow conventional commits. the version lives in `Cargo.toml`, with `Cargo.lock` agreeing, and a pull request must raise it unless labeled `no-release`. a push to `main` that brings a version with no release yet builds coeus and its dashboard's web app for x86_64-linux, aarch64-linux and aarch64-darwin, pushes them to `https://cache.r3dlust.com` (key `cache.r3dlust.com-1:Wdkf9mes2ued0P7C7CL3Jax1b4KPuJwQpM3h4G/Z+yI=`) pinned as `coeus-<system>` and `coeus-web-<system>`, then tags it `v<version>` and releases it. a push that releases nothing builds nothing. keep the input's own `nixpkgs` (no `follows`) and a machine gets that exact build from the cache.
