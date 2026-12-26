# hacking on coeus

```sh
nix develop               # the toolchains, the browsers and the commands below
cargo test --workspace    # unit and end-to-end tests, over the real protocol
nix flake check           # what ci runs, for the system you are on
```

the rust tests start real daemons on loopback and talk to them with the real
client. some of them run git and nix, which the dev shell brings along. on linux
`nix flake check` also boots two nixos vms, one that runs `coeusd` and one that
serves the dashboard.

## the dashboard

it lives in `web/`, a svelte 5 app that vite builds into static files, and
`coeus web` in `src/web/` serves it.

```sh
cargo run -- web --fixture instrument   # a simulated fleet to talk to
cd web && bun run dev                   # the app with hot reload, talking to it
bun run test                            # the unit tests
nix build .#coeus-web                   # what ships
lock-web                                # after changing web/bun.lock, so nix fetches the same packages
```

**data flows one way.** the app reads `/api/stream` with `fetch`, checks every
message against the generated types as it comes in (`src/lib/wire/parse.ts`), and
keeps one copy of the fleet that every screen reads. `src/lib/derive/` turns that
into what a person is told, as plain functions, so a machine reads the same in the
dial, the list and the finder. a screen is one file in `src/lib/screens/`, and the
code of all but the fleet loads once the first one is up.

**the types come from rust.** they live in `src/web/view.rs`.
`web/src/lib/wire/types.ts` and `contract/web.json`, an example of every message,
are generated from them, and the tests fail until both are rewritten:

```sh
COEUS_BLESS=1 cargo test web::
```

**the page itself scrolls**, on every screen, so ios treats it as any other page,
with its bars, its bounce, and a tap on the clock to go up. history is the
browser's own, one entry a screen, and each entry remembers how far it was
scrolled. ios reads how the status bar should look when the icon is added to the
home screen, so an icon added before 0.23 has to be added again.

**a log knows its height without drawing it.** the font is one column wide, so the
height of 20,000 wrapped lines is arithmetic, and only the lines within a window's
height of the screen are in the page. at its end a running log follows, and moving
up lets go.

**it opens without a network.** the fleet the stream last sent stays in indexeddb,
and a launch draws it at once, until the stream's own snapshot replaces it. a
service worker precaches each build and answers every navigation with the cached
shell. a new build waits for the next launch. a page that misses a file, as while
a deployment has reached only some of the serving hosts, reloads until one that
has it answers.

## what the dashboard may cost

`nix flake check` holds each route's cold path, what loads before it renders, to
its line in `web/perf-budget.json`, and the built css to animating only
`transform`, `opacity` and `clip-path`. nothing in ci opens a browser. these do,
and they are yours to run when a change can alter what a screen shows or costs:

```sh
e2e                                   # the end-to-end tests, on a webkit phone and a chromium desktop
matrix-diff                           # every screen before and after, against origin/main
matrix-diff v0.21.0 --only screen=fleet
matrix --only state=following         # the measurements alone
pictures                              # the readme's pictures and docs/social.png again, once the dashboard looks different
```

`web/tests/matrix/states.ts` lists every state the dashboard can be in: a moment
on the simulated fleet's clock, a page to open, and what the network answers or a
person does before the screenshot. states the simulation never reaches, like a
host that refuses the read key, rewrite the stream on its way into the page.

**`matrix`** opens every state in light and dark, on a 390x844 phone and a
1440x900 desktop, with full and reduced motion. chromium opens every cell and
webkit the phone ones. each cell gets a screenshot, 2 seconds at rest and, where
the state moves, 10 seconds of live updates. chromium reports long tasks, dropped
frames, layouts, style recalcs, paints, main-thread and raster time, layers, dom
nodes, the heap and the page's gpu memory. the run writes
`web/test-results/matrix/` and fails on anything over `web/matrix-budget.json`.

two of its numbers need explaining. a stream message may cost the style recalcs
and layouts that chromium spends on one digit rolling in by itself, plus two
recalcs and half a layout, and every run measures that digit first, on a page of
its own. dom growth counts what the page gains while a state holds still, so it
finds leaks rather than what the updates added.

**`matrix-diff`** photographs every state at `origin/main`, or at a revision named
first, then runs the whole matrix on your tree. it lists each screen that changed,
with a picture of the pixels that moved in
`web/test-results/matrix-diff/head/against/`, and each state that is new, gone or
no longer reached. both runs draw on your machine, since an amd and an intel cpu
draw some pixels differently. look at every changed screen, including the ones you
meant to change.

run either with nothing else on the machine, since a long task is wall time.
`--only` narrows a run by `screen=`, `state=`, `theme=`, `viewport=`, `motion=` or
`engine=`, `--trace` keeps the traces for perfetto, and `--repeat 5` runs each
live window five times and keeps the median, since a laptop drops a frame now and
then all by itself. on a machine without a gpu, add `--no-timings`.

## ci

a pull request runs five jobs:

- **version** wants conventional commits, and a version in `Cargo.toml` higher
  than the one on `main`, unless the pull request is labeled `no-release`.
- **nix x86_64-linux** evaluates the whole flake, then runs the tests, clippy, the
  dashboard's checks and the lints.
- **vms x86_64-linux** builds the released package and boots both vms with it. the
  other runners have no kvm.
- **nix aarch64-linux** and **nix aarch64-darwin** run what can differ there. the
  mac's also evaluates a nix-darwin system that serves the dashboard.

`.github/actions/nix` sets nix up for all of them and restores the compiled
dependencies `main` saved last, so a run compiles coeus and not its 400 crates.
the tests compile coeus itself without optimisation and with overflow checks,
over those same dependencies.

a push to `main` that brings a version without a release builds and publishes it.
when the pull request's checks ran on the very same tree, the release reuses them
instead of running them again. only `release.yml` on `main` may write to the
cache.

every action is pinned to a commit, and dependabot proposes newer ones once a
month.
