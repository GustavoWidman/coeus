# the dashboard

`coeus web` serves it, on as many machines of the fleet as you like. this is how
to run it, and what it does while it runs. how the app itself is built is in
[hacking.md](hacking.md).

- [serving it](#serving-it)
- [signing in](#signing-in)
- [orders](#orders)
- [how it knows](#how-it-knows)
- [what it sends](#what-it-sends)
- [when every host is down](#when-every-host-is-down)
- [the simulated fleet](#the-simulated-fleet)

## serving it

on every serving host, beside `readKeyFile` and the `hosts` it should show:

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

the public site goes out through a cloudflare tunnel. coeus web listens on a unix
socket only its own user can open, runs `cloudflared` as its child with that
socket as the only ingress, and answers with the app and `/api`. anyone gets the
app and `/api/hello`, which says where to sign in. everything else under `/api`
is an empty 401 without a session.

a host connects to the tunnel only while it can serve. every 2 seconds it checks
two things:

- tailscale runs, holds its long poll to the coordination server, and warns
  about neither that server nor its relays.
- its own `coeusd` shows its view to the read-only key on 127.0.0.1.

three passes in a row bring the tunnel up and five fails in a row take it down,
so a `coeusd` restarting into a new version never bounces it. no other machine is
asked, so the last host standing keeps serving. a cloudflared that dies while the
host is ready comes back after 1, 2, 5, then 10 seconds, and one that has to go
gets SIGTERM and, 15 seconds later, SIGKILL. it stays in coeus web's process
group, so it goes down with coeus web however that dies.

what cloudflared logs goes to coeus web's own log, minus what it calls an error
and isn't: a request whose browser went away, which is how every live stream ends,
and its connections closing once it's told to leave. a connection lost for any
other reason stays in.

**on nixos** it is `coeus-web.service`, running as the `coeus-web` user in a tight
sandbox. the read key, the session key and the tunnel's credentials reach it as
systemd credentials, so they can stay root's. a secret that isn't there yet never
fails the switch. coeus web names the missing file in the journal and tries again
a minute later. `coeus-web-cert` asks tailscaled for the machine's `*.ts.net`
certificate at start and every hour after, which needs https certificates enabled
for the tailnet, and coeus web picks a renewed one up without restarting.
`signin.certFile` and `signin.keyFile` point it at one you already have instead.

**on macos** it is a launchd daemon running as `_coeusweb` (uid 471,
`services.coeus.web.uid`), which must be able to read the files it is given,
agenix's `owner`. it keeps everything in `/var/lib/coeus-web`, since `/var/run`
empties at boot, and logs to `/var/log/coeus-web.log`.

## signing in

signing in is a separate site, served over tls with the machine's own `*.ts.net`
certificate on its tailnet addresses alone. nothing that comes through cloudflare
can reach it, whatever it carries.

1. the app, loaded from the public origin, makes a p-256 key pair the browser
   won't export, and posts its public half to `/auth/session`, signed.
2. wireguard vouches for the address the call came from, and `tailscale whois`
   names the login and the node behind it.
3. the node gets a session when the tailnet policy grants it the app capability
   `r3dlust.com/cap/coeus` toward the serving host (`signin.capability` names
   another), or when its login is in `signin.logins`. a tagged node has no login,
   so only a grant lets it in.

a session is a token every serving host checks on its own: an hmac, under the
fleet's session key, over the login, the node, the browser's public key and when
it ends, a week after signing in. the session key file holds one or more keys, a
line each. the first signs and all of them check, so rotating means putting a new
key first and dropping the old one a week later, or right away to end every
session.

every request also carries `Coeus-Proof: <ms>.<signature>`, the private key's
signature over the method, path and query, that moment and the token's hash. a
copied token is useless without the browser that holds the key, and a captured
proof replays only within two minutes, on the same request, which needs no nonces
shared between hosts. a session past a day old renews itself whenever the app
comes to the screen on the tailnet, so off it a session lasts a week from the
last time the device was on.

chrome counts a tailnet address as the local network, and asks before it lets a
public page reach one. the sign-in page says when that was refused, and signs in
the moment it is allowed.

## orders

the app can deploy, cancel, catch up, roll back, reboot and freeze, once you let
it:

```nix
services.coeus.web.control.enable = true; # on every serving host, or on none
```

it is off by default because it gives coeus web the fleet key (`control.keyFile`,
which is `keyFile` unless you say otherwise). watching stays on the read-only
one.

orders go to `POST /control` on the sign-in site, so only the tailnet can place
one. the app finds a serving host that answers and signs the order with the
session's key, over a digest of the exact body. the host asks tailscale who is
calling, and checks that the policy still grants them access, that the session
belongs to that login on that device, and that this signature has not been used
before. then it orders each machine and answers with what each one said. who
ordered what, from which device, and every refusal, lands in the journal.

a deployment gets its id on the phone, and a machine never runs the same id
twice, so sending one again, even through another host, does nothing. a rollback,
a reboot, a cancel and a thaw want the button held down for most of a second,
since a pocket can tap but it rarely holds.

a [frozen machine](../readme.md#keeping-a-machine-still) says until when, who
froze it and why. the app offers it no deployment, rollback or reboot, only to
thaw it, whoever placed the freeze. putting the deadline off is for the command
line.

before you turn it on:

- **whoever controls the public hostname decides what code your signed-in browser
  runs**, and that code can sign an order. the cloudflared that coeus web starts
  runs as the same user, so it can read the fleet key too. turn control on only if
  you trust your cloudflare account as much as that key.
- **tailscale vouches for a device, not for the person holding it.** grant access
  to phones and laptops that are yours alone, not to a box other people or
  containers use.
- **revoking takes a minute.** a device you take out of the tailnet policy can
  still order for as long as an answer from tailscale is remembered.

## how it knows

coeus web watches every machine of its inventory with the read-only key and keeps
one copy of the fleet, built by a single task from each machine's views. a
machine's view holds only its newest jobs, so coeus web asks each machine once
for the 500 behind them, and keeps them while the machine is out of reach. every
5 seconds, and only while a browser watches, it asks each connected machine how
loaded it is. it looks up the subject of every commit the fleet names, once, on
whichever machine has it. a `coeusd` older than 0.23 knows neither question, so
its row has no numbers and its commits stay hashes.

a job's log is read from its machine once, by one task, however many browsers
ask. coeus web turns nix's json, coeus's own events and whatever the builders
printed into typed lines, each under the name of the derivation that printed it,
and works out the report on the way: phases, builds, downloads, the closure diff,
and the cause when it failed. the same log always gives the same lines, so line
3008 is line 3008 on every serving host. up to 64 MiB of logs stay in memory, the
least recently read going first.

## what it sends

`/api/stream` is server-sent events: a snapshot, then each thing again, whole,
whenever it changes, with `<epoch>.<number>` as the id. come back with the last
id as `Last-Event-ID` and you get only what changed since. you get a fresh
snapshot when the process restarted, or when you were gone so long it forgot a
removal.

a browser is nothing but that id to the server, so one that stops reading costs
no memory. when it reads again it gets the latest of each thing once, not
everything it missed. a build's numbers go out at most every 250 ms, the rest
within 50 ms. with nothing to say, the stream still sends an empty comment every
15 seconds, and a browser that hears nothing for 20 takes the connection for dead
and asks again, so a phone that wanders off the wifi doesn't sit on old numbers.
until it is back the clocks on the page stand still, and after 5 seconds the page
says how old it is.

| route | what it answers |
| --- | --- |
| `/api/hello` | where to sign in, the build, the schema, and whether orders are taken |
| `/api/stream` | the fleet, live |
| `/api/machines/<host>/jobs/<id>` | a job's report |
| `…/log?from=<line>` | its lines so far |
| `…/log/live?from=<line>` | the ones after them, as they come |
| `…/diff` | the packages it changed |
| `/api/push` | the public key and which devices are listed, see [notifications.md](notifications.md) |

## when every host is down

cloudflare then answers the dashboard's address with its own error page, and the
free plan can't swap it for yours. a worker on the dashboard's route can.
`worker/` passes every request through untouched. when the tunnel answers 530 or
the origin can't be reached, a page load gets coeus's own offline page, which
checks again every 15 seconds and reloads once a host is back, and anything else
gets `503 {"offline":true}`.

`lib.offlineWorker { hosts = [ ... ]; }` builds it into one es module with
`builtins.toFile`, which gives it the same store path on every system, as norn's
`cloudflare.fleet.workers.<name>.module` requires of every peer. the page takes
its colors from the app's own `web/src/lib/ui/tokens.css`.

## the simulated fleet

`coeus web --fixture instrument` runs the same site over a simulated fleet on
`127.0.0.1:7979`, and never dials a `coeusd`. six machines are in the middle of a
rollout, with a failed build and a laptop that wakes to catch up. after 108
seconds the story starts over. sign-in runs on that same address and takes
anyone, or skip it with `--open`.

one seeded generator draws every number, so a moment looks the same however the
clock got there. `POST /fixture/seek?t=<seconds>` moves the clock there and holds
it, and `&speed=1` runs it from there. the answer comes once the site shows that
moment, and says what time it is in the simulated fleet, for a test to pin the
browser's clock to.

the machines take orders like real ones, under the same queueing and follow
rules. a deploy takes 20 to 60 simulated seconds, a rollback 5 to 10, and a
commit that breaks a machine in the story breaks it again. an order is forgotten
once the clock moves back or the story starts over.
