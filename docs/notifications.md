# notifications

coeus sends web push notifications, through
[gjallar](https://crates.io/crates/gjallar), to the devices you subscribed: the
dashboard on your phone's home screen, or a browser on a desktop.

## setting it up

make a key. the private half goes to stdout and the public half to stderr, so the
secret goes straight into agenix without landing on the screen:

```sh
coeus push keygen 2> vapid.pub | agenix -e secrets/coeus-push-vapid.age
```

tell the machines that send where the key and the devices are:

```nix
services.coeus.push = {
  origin = "https://coeus.example.com"; # where a tap leads, and the vapid subject
  vapidKeyFile = config.age.secrets.coeus-push-vapid.path;
  subscriptionsFile = config.age.secrets.coeus-push-subscriptions.path;
};
```

and give the dashboard the public key and a copy of the same list. it never sends
anything, and reads the list as its own user, `coeus-web` (`_coeusweb` on macos):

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

the list is a json array of what each browser's `PushSubscription.toJSON()` gave,
with a name beside it. the endpoint and its keys are enough to push to that
browser, which makes the file a secret, and the name is all coeus ever prints:

```json
[{ "name": "iphone", "endpoint": "https://web.push.apple.com/…", "keys": { "p256dh": "B…", "auth": "…" } }]
```

both files are read at every send, so a deployment that changes them needs no
restart. where they are still age files, as in a ci checkout, `identityFile`
names an age identity or an ssh private key that opens them in memory. nothing is
written in clear.

`coeus push test` sends one to every device and says how each went:

```text
[✓] iphone: delivered
[⚠] old-laptop: gone (410): the device dropped this subscription, remove it from the list
[✗] desktop: refused (403): VapidPkHashMismatch
[•] ipad: retry later: the push service answered 429
```

a gone subscription stays in the file until you take it out. a
`VapidPkHashMismatch` is one made under another vapid key, which the browser has
to make again. what a push service answers never changes an exit status.
`coeus push test` fails only when the settings or their files can't be used.

## subscribing a device

the dashboard's settings have a notifications section. a tap subscribes, and the
app shows the entry to add to the list, name and all, with a copy button and the
`edit` command. on an iphone only the home screen app gets notifications, so a
safari tab says to add it there first.

`/api/push` answers the public key and, for each subscription in the list, the
first 16 hex digits of its endpoint's sha-256. the app hashes its own the same
way, which is how it tells "subscribed, not in the list yet" from "on" while the
server learns nothing it didn't have. a subscription the browser replaced, or one
made under a key the server no longer serves, shows as changed, with the new
entry to put in place of the old one.

safari shows the fleet's declarative messages by itself. elsewhere the service
worker does, and anything it can't read shows as a plain "coeus", because a site
whose push shows nothing loses the permission. a tap opens the screen the message
names, in the window that is already open or in a new one.

## what gets sent

**a deployment you follow to its end sends one**, never one per machine, and so
does a rollback. it names the commit and its subject, counts the machines that
got there, and lists the ones that failed, were held back or are still pending:

```text
Deployed 3f2a9c1 · 4 of 6
chore(flake): bump nixpkgs
4 switched in 6m40s
pending: laptop-mac, desktop-nixos (asleep)
```

a machine that is asleep or out of reach is pending, not failed, since it catches
up once it's back. only a failure or a refusal makes the notification urgent. a
retried ci run replaces the notification of the run it retries instead of
stacking a second one. a detached deploy doesn't know how things ended, so it
sends nothing. sending waits at most ten seconds, and never changes the exit
status.

**a machine that catches up on its own sends its own.** one that worked always
says so. one that failed says so once the machine stops trying that commit, which
is at once for a failure while building or activating, and after the third try for
one before that, usually a network that wasn't up yet:

```text
laptop-mac caught up to 3f2a9c1
switched in 4m10s

laptop-mac stopped catching up to 3f2a9c1
failed fetching 3 times: could not resolve github.com
tries again when deployed moves
```

every notice of one machine replaces the one before it on the lock screen, and a
tap opens the job's log. the tries are counted in the machine's history, so a
restart never repeats a notice. a cancelled or superseded catch-up says nothing.
