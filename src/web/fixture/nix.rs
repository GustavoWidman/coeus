//! nix realising a system: it lists what is to build and to fetch, builds up
//! to four derivations side by side with their output interleaved, copies
//! paths from the cache, and explains the build that failed

use std::collections::VecDeque;

use serde_json::json;

use super::{
    log::{Counts, Kind, Log},
    rng::Rng,
};
use crate::common::model::{Progress, Tally};

const CACHE: &str = "https://cache.nixos.org";
/// how many derivations build at a time
const JOBS: usize = 4;
/// how many paths are copied at a time
const COPIES: usize = 6;

/// something nix builds
#[derive(Clone, Debug)]
pub struct Derivation {
    pub name: String,
    pub drv: String,
    pub output: String,
    /// what its builder prints; one that writes a file or two prints nothing
    pub lines: Vec<String>,
}

impl Derivation {
    pub fn new(rng: &mut Rng, name: impl Into<String>, lines: Vec<String>) -> Self {
        let name = name.into();
        Self {
            drv: format!("/nix/store/{}-{name}.drv", rng.hash()),
            output: format!("/nix/store/{}-{name}", rng.hash()),
            name,
            lines,
        }
    }
}

/// what a system takes that the machine does not have
#[derive(Clone, Debug, Default)]
pub struct Todo {
    /// packages, whose builders have something to say
    pub packages: Vec<Derivation>,
    /// files, units and scripts, each written in an instant
    pub files: Vec<Derivation>,
    /// what joins the rest into a system, each needing the one before
    pub joining: Vec<Derivation>,
    /// paths in the cache, with their compressed size
    pub paths: Vec<(String, u64)>,
}

impl Todo {
    pub fn builds(&self) -> usize {
        self.packages.len() + self.files.len() + self.joining.len()
    }

    fn bytes(&self) -> u64 {
        self.paths.iter().map(|(_, size)| size).sum()
    }

    /// the plan as `nix build --dry-run` prints it, at the level of errors
    pub fn dry_run(&self, log: &mut Log) {
        self.tell(log, Log::error);
    }

    /// nix lists what it will build and fetch
    fn tell(&self, log: &mut Log, say: fn(&mut Log, &str)) {
        match self.builds() {
            0 => {}
            1 => say(log, "this derivation will be built:"),
            builds => say(log, &format!("these {builds} derivations will be built:")),
        }
        for built in [&self.packages, &self.files, &self.joining]
            .into_iter()
            .flatten()
        {
            say(log, &format!("  {}", built.drv));
        }

        if self.paths.is_empty() {
            return;
        }
        let mib = self.bytes() as f64 / 1_048_576.0;
        let paths = match self.paths.len() {
            1 => "this path".to_owned(),
            paths => format!("these {paths} paths"),
        };
        say(
            log,
            &format!(
                "{paths} will be fetched ({mib:.1} MiB download, {:.1} MiB unpacked):",
                mib * 3.6
            ),
        );
        for (path, _) in &self.paths {
            say(log, &format!("  {path}"));
        }
    }
}

#[derive(Debug)]
struct Building {
    id: u64,
    name: String,
    lines: VecDeque<String>,
}

#[derive(Debug)]
struct Copying {
    copy: u64,
    transfer: u64,
    size: u64,
    /// the bytes reported so far
    done: u64,
}

/// `nix build` on its way through a [Todo]
#[derive(Debug)]
pub struct Realise {
    rng: Rng,
    realise: u64,
    builds: u64,
    copies: u64,
    packages: VecDeque<Derivation>,
    files: VecDeque<Derivation>,
    joining: VecDeque<Derivation>,
    paths: VecDeque<(String, u64)>,
    building: Vec<Building>,
    copying: VecDeque<Copying>,
    /// lines all builders print together, and those printed so far
    lines: usize,
    printed: usize,
    progress: Progress,
}

impl Realise {
    /// nix says what it will build and fetch, and gets to work
    pub fn start(log: &mut Log, todo: Todo, rng: Rng) -> Self {
        let (builds, bytes) = (todo.builds(), todo.bytes());
        todo.tell(log, Log::info);

        let realise = log.start(0, Kind::Realise, 0, "", json!([]));
        let counting = log.start(realise, Kind::Builds, 0, "", json!([]));
        let copies = log.start(realise, Kind::CopyPaths, 0, "", json!([]));
        log.expect(realise, Kind::FileTransfer, bytes);
        let packages = todo.packages.iter();
        let mut nix = Self {
            rng,
            realise,
            builds: counting,
            copies,
            lines: packages.map(|package| package.lines.len()).sum(),
            printed: 0,
            progress: Progress {
                builds: expected(builds),
                downloads: expected(todo.paths.len()),
                expected_bytes: bytes,
                ..Progress::default()
            },
            packages: todo.packages.into(),
            files: todo.files.into(),
            joining: todo.joining.into(),
            paths: todo.paths.into(),
            building: Vec::new(),
            copying: VecDeque::new(),
        };
        nix.open(log);
        nix.count_builds(log);
        nix.count_copies(log);
        nix
    }

    /// what the log so far adds up to
    pub fn progress(&self) -> &Progress {
        &self.progress
    }

    pub fn is_done(&self) -> bool {
        let Progress {
            builds, downloads, ..
        } = &self.progress;
        builds.done == builds.expected && downloads.done == downloads.expected
    }

    /// `finished` more derivations are built, and the builders running print
    /// as much as that share of the work is of all they print
    pub fn build(&mut self, log: &mut Log, finished: u32) {
        let Tally { done, expected, .. } = self.progress.builds;
        let finished = finished.min(expected - done);
        let due = match expected {
            0 => 0,
            expected => self.lines * (done + finished) as usize / expected as usize,
        };
        self.print(log, due.saturating_sub(self.printed));

        for _ in 0..finished {
            self.complete(log);
            self.progress.builds.done += 1;
            self.open(log);
        }
        if finished > 0 {
            self.count_builds(log);
        }
    }

    /// one derivation is built: a package whose builder has said it all, or
    /// a file, or else the package with the least left to say
    fn complete(&mut self, log: &mut Log) {
        let spent = |building: &Building| building.lines.is_empty();
        if let Some(at) = self.building.iter().position(spent) {
            return self.close(log, at);
        }
        if let Some(file) = self.files.pop_front() {
            let id = begin(log, self.builds, &file);
            return log.stop(id);
        }
        let left = |at: &usize| self.building[*at].lines.len();
        if let Some(at) = (0..self.building.len()).min_by_key(left) {
            self.close(log, at);
        }
    }

    /// `finished` more paths arrive from the cache
    pub fn copy(&mut self, log: &mut Log, finished: u32) {
        let Tally { done, expected, .. } = self.progress.downloads;
        for _ in 0..finished.min(expected - done) {
            self.request(log);
            let Some(mut path) = self.copying.pop_front() else {
                break;
            };
            self.transfer(log, &mut path, 1.0);
            log.stop(path.transfer);
            log.stop(path.copy);
            self.progress.downloads.done += 1;
            self.count_copies(log);
        }
        if finished > 0 && !self.copying.is_empty() {
            let at = self.rng.between(0, self.copying.len() as u32 - 1) as usize;
            let mut path = self.copying.remove(at).expect("one of the paths copied");
            let share = self.rng.within(0.2, 0.9);
            self.transfer(log, &mut path, share);
            self.copying.insert(at, path);
        }
    }

    /// everything left is built and copied
    pub fn finish(mut self, log: &mut Log) -> Progress {
        self.build(log, u32::MAX);
        self.copy(log, u32::MAX);
        self.end(log);
        self.progress
    }

    /// nix has nothing more to do
    pub fn end(&mut self, log: &mut Log) {
        for building in std::mem::take(&mut self.building) {
            log.stop(building.id);
        }
        for path in std::mem::take(&mut self.copying) {
            log.stop(path.transfer);
            log.stop(path.copy);
        }
        self.progress.active.clear();
        self.progress.builds.running = 0;
        self.progress.downloads.running = 0;
        self.count_builds(log);
        self.count_copies(log);
        for id in [self.copies, self.builds, self.realise] {
            log.stop(id);
        }
    }

    /// `broken`'s builder prints its lines and fails, so nix gives up on
    /// everything else and names what `needed` it, each needing the one
    /// before, down to the system
    pub fn fail(mut self, log: &mut Log, broken: &Derivation, needed: &[Derivation]) -> Progress {
        if self.building.len() == JOBS {
            self.close(log, 0);
            self.progress.builds.done += 1;
        }
        let id = begin(log, self.builds, broken);
        self.progress.builds.running = self.building.len() as u32 + 1;
        self.count_builds(log);
        for (at, line) in broken.lines.iter().enumerate() {
            if at % 9 == 4 {
                self.print(log, 1);
            }
            log.builder(id, line);
        }
        // nix counts a failure, stops following the build, then says why
        self.progress.builds.running -= 1;
        self.progress.builds.failed = 1;
        self.count_builds(log);
        log.stop(id);
        log.error(&cannot_build(broken, None));
        for (at, dependent) in needed.iter().enumerate() {
            if at + 1 == needed.len() {
                log.error(&format!("❌ \u{1b}[31;1m{}^*\u{1b}[0m", dependent.drv));
            }
            log.error(&cannot_build(dependent, Some("1 dependency failed")));
        }
        self.end(log);
        self.progress
    }

    /// starts builds until [JOBS] run. what joins the system waits for all
    /// the rest, and is built one by one
    fn open(&mut self, log: &mut Log) {
        while self.building.len() < JOBS {
            let next = match self.packages.pop_front().or_else(|| self.files.pop_front()) {
                Some(next) => next,
                None if self.building.is_empty() => match self.joining.pop_front() {
                    Some(next) => next,
                    None => break,
                },
                None => break,
            };
            self.building.push(Building {
                id: begin(log, self.builds, &next),
                name: next.name,
                lines: next.lines.into(),
            });
        }
        let names = self.building.iter().map(|building| building.name.clone());
        self.progress.active = names.take(Progress::ACTIVE).collect();
        self.progress.builds.running = self.building.len() as u32;
    }

    /// a builder prints what it has left, and is done
    fn close(&mut self, log: &mut Log, at: usize) {
        let building = self.building.remove(at);
        for line in &building.lines {
            log.builder(building.id, line);
        }
        self.printed += building.lines.len();
        log.stop(building.id);
    }

    /// `lines` lines of the builders running, a few of one at a time
    fn print(&mut self, log: &mut Log, lines: usize) {
        let mut left = lines;
        while left > 0 {
            let busy: Vec<usize> = (0..self.building.len())
                .filter(|at| !self.building[*at].lines.is_empty())
                .collect();
            if busy.is_empty() {
                return;
            }
            let at = *self.rng.pick(&busy);
            let burst = left.min(self.rng.between(1, 3) as usize);
            let building = &mut self.building[at];
            for line in building.lines.drain(..burst.min(building.lines.len())) {
                log.builder(building.id, &line);
                self.printed += 1;
                left -= 1;
            }
        }
    }

    /// asks the cache for more paths, a few at a time
    fn request(&mut self, log: &mut Log) {
        while self.copying.len() < COPIES {
            let Some((path, size)) = self.paths.pop_front() else {
                break;
            };
            let copy = log.start(
                self.copies,
                Kind::CopyPath,
                3,
                &format!("copying path '{path}' from '{CACHE}'"),
                json!([path, CACHE, "local"]),
            );
            let nar = format!("{CACHE}/nar/{}.nar.zst", self.rng.hash());
            let transfer = log.start(
                copy,
                Kind::FileTransfer,
                4,
                &format!("downloading '{nar}'"),
                json!([nar]),
            );
            self.copying.push_back(Copying {
                copy,
                transfer,
                size,
                done: 0,
            });
        }
    }

    /// `path` is downloaded up to `share` of its size
    fn transfer(&mut self, log: &mut Log, path: &mut Copying, share: f64) {
        let done = match share >= 1.0 {
            true => path.size,
            false => (path.size as f64 * share) as u64,
        };
        if done <= path.done && share < 1.0 {
            return;
        }
        let counts = Counts {
            done,
            expected: path.size,
            ..Counts::default()
        };
        log.progress(path.transfer, counts);
        self.progress.downloaded_bytes += done - path.done;
        path.done = done;
    }

    fn count_builds(&mut self, log: &mut Log) {
        log.progress(self.builds, counts(self.progress.builds));
    }

    fn count_copies(&mut self, log: &mut Log) {
        self.progress.downloads.running = self.copying.len() as u32;
        log.progress(self.copies, counts(self.progress.downloads));
    }
}

fn expected(count: usize) -> Tally {
    Tally {
        expected: count as u32,
        ..Tally::default()
    }
}

fn counts(tally: Tally) -> Counts {
    Counts {
        done: tally.done.into(),
        expected: tally.expected.into(),
        running: tally.running.into(),
        failed: tally.failed.into(),
    }
}

/// nix starts building `built`
fn begin(log: &mut Log, builds: u64, built: &Derivation) -> u64 {
    let drv = &built.drv;
    let text = format!("building '{drv}'");
    log.start(builds, Kind::Build, 3, &text, json!([drv, "", 1, 1]))
}

/// nix's words for a build that failed: by itself, with the end of its log,
/// or for the `reason` given
fn cannot_build(built: &Derivation, reason: Option<&str>) -> String {
    let drv = &built.drv;
    let mut text = format!(
        "\u{1b}[31;1merror:\u{1b}[0m Cannot build '\u{1b}[35;1m{drv}\u{1b}[0m'.\n       \
         Reason: \u{1b}[31;1m{}\u{1b}[0m.\n       \
         Output paths:\n         \u{1b}[35;1m{}\u{1b}[0m",
        reason.unwrap_or("builder failed with exit code 1"),
        built.output,
    );
    if reason.is_none() {
        let last = &built.lines[built.lines.len().saturating_sub(25)..];
        text.push_str(&format!("\n       Last {} log lines:", last.len()));
        for line in last {
            text.push_str(&format!("\n       > {line}"));
        }
        text.push_str(&format!(
            "\n       For full logs, run:\n         \u{1b}[1mnix log {drv}\u{1b}[0m"
        ));
    }
    text
}
