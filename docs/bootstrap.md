# bringing a machine in

```sh
coeus bootstrap nova --to nixos@192.168.1.40
```

run it from your checkout of the configuration repository, on an admin machine,
meaning one whose identity opens every secret. it takes a machine that already
runs nixos, or a mac, all the way into the fleet:

1. **reach** connects over ssh and shows the host key the machine presents, so
   you can compare it on its console, then pins it. it learns what the machine
   is, and puts a session key of its own in root's `authorized_keys`, so a run
   keeps root after the first switch removes the stock user.
2. **nix** installs determinate nix on a mac that has none, and moves aside the
   shell files in `/etc` that nix-darwin would refuse to replace.
3. **enroll** reads the machine's age recipient, making a new post-quantum
   identity there when it has none. it asks the repository's questions, writes
   the machine's files and makes its own secrets, and commits them on
   `coeus/bootstrap/<host>`. all of that happens in a private clone under
   `~/.local/state/coeus/bootstrap/<host>/repo`, so your checkout is never
   touched.
4. **rekey** moves the branch onto the base branch's head and re-encrypts every
   secret whose recipients changed. it reads the admin's identity once, through
   `sudo`.
5. **push** pushes the branch and opens a draft pull request.
6. **switch** ships the clone, and the inputs only the admin can reach, into the
   machine's store. the machine then switches with the coeus its own
   configuration pins, as an ordinary job under the same guard as any
   deployment, so a switch that fails or cuts the machine off rolls itself back.
7. **answer** waits for its `coeusd` on the tailnet.
8. **reboot** offers one when the machine runs a kernel it did not boot.
9. **review** writes what happened into the pull request and marks it ready.
10. **cleanup** takes the session key out again, over the tailnet when it can,
    since the configuration may have closed ssh everywhere else.

merging the pull request is what tells every other machine about the new one.

two switches need more than that. when nixos refuses to switch live, because a
pre-switch check found something like a new dbus implementation, the run makes
the system the boot default and reboots into it, as nixos asks. and nix-darwin's
first activation writes where only full disk access may, which only a person at
the mac can grant, so the run opens system settings on the mac's screen and
waits.

the coeus the machine's configuration pins must know `coeusd adopt`, which
admits the first switch while no `coeusd` runs yet.

## stopping and starting over

stop it whenever you like, with ctrl-c, a dropped connection or a dead laptop. a
switch keeps going on the machine. running `coeus bootstrap nova` again picks up
from whatever it finds, because it keeps no record of its progress, only what it
can't find out twice: how to reach the machine, your answers, what the machine
was before its first switch, and its age recipient. a second run for a machine
that already has one going is refused, and names the first one's pid.

```sh
# list the bootstraps in progress, and how each last ended
coeus bootstrap

# answer a question ahead of time. without a terminal, every question needs one
coeus bootstrap nova --to nixos@192.168.1.40 --answer role=server

# trust the host key with this fingerprint without asking
coeus bootstrap nova --to nixos@192.168.1.40 --host-key SHA256:…

# order the switch of the same commit again after it failed. without this, a
# failed switch waits for a fix on the branch
coeus bootstrap nova --retry

# drop everything the admin keeps of this bootstrap, and take the session key
# out of the machine if it can. the branch and the pull request stay
coeus bootstrap nova --forget
```

| option | what it sets | saved for later runs |
| --- | --- | --- |
| `--to <destination>` | how ssh reaches the stock machine. an alias of your ssh config works | yes |
| `--repo <dir>` | your checkout, the current directory by default | yes |
| `--base <branch>` | the branch to enroll onto and open the pull request against, origin's default one unless you say otherwise | yes |
| `--answer <id>=<value>` | the answer to one of the repository's questions | yes |
| `--identity <file>` | the identity that opens every secret, the contract's by default | no |

it exits 0 once the machine is in, 1 when a step failed or waits for you, 2 when
the machine could not be reached, and 130 when you detached. it never partitions
or wipes a disk, and never pushes to the base branch.

## the contract

coeus knows no repository layout. what a new machine adds, what to ask about it
and who opens each secret come from a plain nix file at `.coeus/bootstrap.nix`:

```nix
{
  version = 2;
  identity = "/etc/age/host_key"; # where every machine keeps its age identity
  questions = input: [ question ];
  enroll = input: enrollment;
  recipients = path: [ "age1pq1…" ] or null;
}
```

coeus evaluates it with builtins only, so it needs no flake, no fetched input and
no `--impure`:

```sh
nix eval --json --file .coeus/bootstrap.nix --apply '<function>'
```

this is schema version 2. a repository without the file, or with another
version, is refused, saying whether coeus or the contract needs updating.

### identities and recipients

every secret is encrypted to hybrid post-quantum age recipients (ML-KEM-768 and
X25519, what `age-keygen -pq` makes) and to nothing else. an ssh or X25519
recipient opens to whoever one day runs Shor's algorithm on its public key, and a
secret in a repository is kept, and copied, for years.

`identity` is where every machine keeps its own identity, with its recipient
beside it in `<identity>.pub`, readable by anyone. an admin opens every secret
with its own. a new machine without one gets one from the run, made on the admin
and written there as root, the key readable by root alone. a key that is already
there is never replaced, and the machine's configuration keeps it from then on.

### the input

every function gets `{ name, hostKey, recipient, facts, answers }`:

- `name` is the machine's name in the fleet.
- `hostKey` is the pinned ed25519 host key, `"ssh-ed25519 AAAA…"`, with no
  comment.
- `recipient` is the machine's age recipient, `"age1pq1…"`.
- `answers` maps a question's id to its answer, always a string: a choice's
  value, `"true"` or `"false"`, or the text. questions nobody answered yet are
  absent.
- `facts` is the machine as its stock system showed it:

| fact | value |
| --- | --- |
| `platform` | `"nixos"` or `"darwin"` |
| `system` | `"x86_64-linux"`, `"aarch64-linux"`, `"aarch64-darwin"` or `"x86_64-darwin"` |
| `osVersion` | the nixos release (`"26.05"`) or the macos version (`"26.6.2"`) |
| `stateVersion` | the running system's `system.stateVersion`, `null` on a mac |
| `hostname` | what the machine calls itself now |
| `efi` | a bool |
| `bootLoader` | `"systemd-boot"`, `"grub"`, `"limine"` or `null` |
| `bootDevice` | grub's device, or `null` |
| `hardwareConfig` | `nixos-generate-config --show-hardware-config`, `null` on a mac |
| `timeZone` | an iana name, or `null` |
| `loginUser` | the user ssh logged in as |
| `mainUser` | on a mac the console user. on nixos the login user, or `null` when that is root |
| `cpus`, `memoryMib` | integers |
| `nixVersion` | `nix --version`'s version, or `null` |

### `questions input`

returns a list of questions:

```nix
{
  id = "role";
  prompt = "what is this machine for?";
  kind = "choice"; # or "confirm", or "text"
  choices = [ { value = "server"; label = "a server"; help = null; } ];
  default = null; # a confirm's is true, false, "true" or "false"
  pattern = null; # a regular expression a text's answer must match whole
}
```

coeus asks the first question whose id is not in `answers`, then calls
`questions` again with the answer added, so a question may depend on an earlier
one. answers are saved as they come, and never asked for twice.

### `enroll input`

returns what the machine adds to the repository:

```nix
{
  files = { "hosts/nova/flake.nix" = "…"; };     # written when absent, never edited
  secrets = { "hosts/nova/password.age" = { kind = "password"; prompt = "…"; }; };
  firstSwitch.installBootloader = true;          # NIXOS_INSTALL_BOOTLOADER=1 on the first switch
  messages = {
    enroll = "feat(nova): join the fleet";       # the enroll commit's subject
    rekey = "chore(secrets): rekey for nova";    # the rekey commit's subject
    title = "feat(nova): join the fleet";        # the pull request's title
    body = "…\n";                                # its body, above coeus's own section
  };
  notes = [ "what only a person can do" ];       # said when the run ends
}
```

paths are relative to the repository, normalized, and never under `.git`. a file
that is on the base branch already means the machine is enrolled there, and the
run stops.

a secret is made only when its file is absent, in memory, and encrypted straight
to its recipients:

| `kind` | what it makes |
| --- | --- |
| `password` | a password typed twice (`prompt`), kept as the sha512-crypt hash `hashedPasswordFile` takes |
| `ssh-ed25519` | an openssh ed25519 private key (`comment`) |
| `random` | `bytes` random bytes, 32 by default, as lowercase hex |
| `text` | a value typed once (`prompt`), such as a token |

a password or a text needs a terminal to type it in.

### `recipients path`

returns the age recipients that must open a `.age` file, or `null` for one the
repository does not manage. coeus asks about every tracked secret in one
evaluation, after writing the new machine's files, so the rules may read the
machine's own recipient file. agenix's `secrets.nix` can derive its rules from
the same function, so the two never disagree.

it rekeys only the secrets whose age header holds another number of recipients. a
post-quantum stanza names nobody, on purpose, so the count is all there is to
compare. that's enough here, because a bootstrap only ever adds a machine. a
secret still encrypted to an ssh or X25519 recipient, or to a kind coeus does not
know, stops the run instead, and you rekey that one by hand.

### errors

a contract that refuses (`throw "write hosts/nova/boot.nix by hand"`, a missing
answer, a name it does not take) is shown in its own words, and the run stops at
the step that asked. an attribute the schema does not name is refused too, so a
typo fails loudly.
