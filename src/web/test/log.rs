//! job logs as a runner writes them: coeus's events beside nix's JSON, the
//! JSON in the order and shape nix gives it

use serde_json::{Value, json};

use super::ORDERED;
use crate::{
    common::model::{
        AttachFrame, Failure, JobEvent, Outcome, Phase, Progress, Stamped, Tally, Timestamp,
    },
    web::transcript::Transcript,
};

/// a log under construction, its clock moved by hand
#[derive(Default)]
pub struct Log {
    pub frames: Vec<AttachFrame>,
    /// seconds since [ORDERED]
    pub clock: i64,
    activity: u64,
    /// the aggregate that counts builds, once nix started
    builds: Option<u64>,
    counts: [u64; 4],
}

pub fn drv(name: &str) -> String {
    format!("{}.drv", path(name))
}

/// a store path of `name`, whose hash no real one has
pub fn path(name: &str) -> String {
    let sum = name
        .bytes()
        .fold(7u64, |sum, byte| sum.wrapping_mul(31) + u64::from(byte));
    format!("/nix/store/{sum:032}-{name}")
}

impl Log {
    /// a log whose runner started `attempt`
    pub fn started() -> Self {
        let mut log = Self::default();
        log.attempt(1);
        log
    }

    pub fn attempt(&mut self, attempt: u8) {
        self.event(JobEvent::Started {
            attempt,
            pid: 4242,
            version: "0.23.0".into(),
        });
    }

    /// what the lines of a log read whole say
    pub fn texts(frames: &[AttachFrame]) -> Vec<String> {
        let lines = Transcript::default().lines(frames);
        lines.into_iter().map(|line| line.text).collect()
    }

    pub fn at(&self) -> Timestamp {
        Timestamp(ORDERED.0 + self.clock * 1_000)
    }

    pub fn event(&mut self, event: JobEvent) {
        self.frames.push(AttachFrame::Event(Stamped {
            at: self.at(),
            event,
        }));
    }

    pub fn phase(&mut self, phase: Phase) {
        self.builds = None;
        self.counts = [0; 4];
        self.event(JobEvent::Phase(phase));
    }

    pub fn finish(&mut self, outcome: Outcome) {
        self.event(JobEvent::Finished(outcome));
    }

    pub fn fail(&mut self, phase: Phase, message: &str) {
        self.finish(Outcome::Failed(Failure::new(phase, message)));
    }

    /// `seconds` pass, and coeus records progress as it does several times a
    /// second
    pub fn wait(&mut self, seconds: i64) {
        self.downloads(seconds, 0, 0);
    }

    pub fn downloads(&mut self, seconds: i64, paths: u32, bytes: u64) {
        self.clock += seconds;
        self.event(JobEvent::Progress(Progress {
            downloads: Tally {
                done: paths,
                expected: paths,
                ..Tally::default()
            },
            downloaded_bytes: bytes,
            ..Progress::default()
        }));
    }

    pub fn nix(&mut self, event: &Value) {
        self.frames
            .push(AttachFrame::Nix(format!("@nix {event}\n").into_bytes()));
    }

    pub fn message(&mut self, level: u8, text: &str) {
        self.nix(&json!({ "action": "msg", "level": level, "msg": text }));
    }

    /// a program's line, which the runner writes as a message of nix's
    pub fn prints(&mut self, text: &str) {
        self.message(3, text);
    }

    pub fn start(&mut self, kind: u64, level: u8, text: &str, fields: Value) -> u64 {
        self.activity += 1;
        self.nix(&json!({
            "action": "start", "id": self.activity, "level": level, "parent": 0,
            "type": kind, "text": text, "fields": fields,
        }));
        self.activity
    }

    pub fn stop(&mut self, id: u64) {
        self.nix(&json!({ "action": "stop", "id": id }));
    }

    pub fn copies(&mut self, name: &str) {
        let text = format!(
            "copying path '{}' from 'https://cache.example.org'",
            path(name)
        );
        let id = self.start(100, 3, &text, json!([path(name)]));
        self.stop(id);
    }

    /// the plan nix prints, at level 0 in a dry run and at 3 before it builds
    pub fn plans(&mut self, level: u8, builds: &[&str], downloads: &[&str], size: &str) {
        match builds {
            [] => {}
            [_] => self.message(level, "this derivation will be built:"),
            more => self.message(
                level,
                &format!("these {} derivations will be built:", more.len()),
            ),
        }
        for name in builds {
            self.message(level, &format!("  {}", drv(name)));
        }
        if !downloads.is_empty() {
            let count = downloads.len();
            self.message(
                level,
                &format!(
                    "these {count} paths will be fetched ({size} download, 9.9 GiB unpacked):"
                ),
            );
        }
        for name in downloads {
            self.message(level, &format!("  {}", path(name)));
        }
    }

    pub fn builds(&mut self, name: &str) -> u64 {
        if self.builds.is_none() {
            self.start(102, 0, "", json!([]));
            self.builds = Some(self.start(104, 0, "", json!([])));
        }
        let text = format!("building '{}'", drv(name));
        let id = self.start(105, 3, &text, json!([drv(name), "", 1, 1]));
        self.count(0, 1, 0);
        id
    }

    pub fn output(&mut self, id: u64, text: &str) {
        self.nix(&json!({ "action": "result", "id": id, "type": 101, "fields": [text] }));
    }

    /// nix counts a build before it stops following it
    fn count(&mut self, done: i64, running: i64, failed: i64) {
        let [d, _, r, f] = self.counts;
        let moved = |count: u64, by: i64| count.saturating_add_signed(by);
        self.counts = [moved(d, done), 9, moved(r, running), moved(f, failed)];
        self.nix(&json!({
            "action": "result", "id": self.builds.unwrap(), "type": 105, "fields": self.counts,
        }));
    }

    pub fn built(&mut self, id: u64) {
        self.count(1, -1, 0);
        self.stop(id);
    }

    /// the builder's exit, without what nix says of it
    pub fn broke(&mut self, id: u64) {
        self.count(0, -1, 1);
        self.stop(id);
    }

    /// the newer of nix's messages for a builder that failed, the older one
    /// if not `newer`
    pub fn tells(&mut self, newer: bool, name: &str, code: i32, last: &[&str]) {
        let quotes: String = last
            .iter()
            .map(|line| format!("       > {line}\n"))
            .collect();
        let (drv, count) = (drv(name), last.len());
        self.message(0, &match newer {
            true => format!(
                "\u{1b}[31;1merror:\u{1b}[0m Cannot build '\u{1b}[35;1m{drv}\u{1b}[0m'.\n       Reason: \u{1b}[31;1mbuilder failed with exit code {code}\u{1b}[0m.\n       Output paths:\n         {}\n       Last {count} log lines:\n{quotes}       For full logs, run:\n         nix log {drv}",
                path(name)
            ),
            false => format!(
                "error: builder for '{drv}' failed with exit code {code};\n       last {count} log lines:\n{quotes}       For full logs, run 'nix log {drv}'."
            ),
        });
    }

    /// `name` lacks something that did not build
    pub fn tells_blocked(&mut self, newer: bool, name: &str) {
        let drv = drv(name);
        self.message(0, &match newer {
            true => format!(
                "error: Cannot build '{drv}'.\n       Reason: 1 dependency failed.\n       Output paths:\n         {}",
                path(name)
            ),
            false => format!("error: 1 dependencies of derivation '{drv}' failed to build"),
        });
    }
}

/// what nix's last error of a build of `name` told coeusd before it looked
/// for the first
pub fn cannot_build(name: &str) -> String {
    format!("Cannot build '{}'.", drv(name))
}

/// sprocket fails, gearbox and the system of harbor need it, and wrench
/// builds beside it
pub fn broken_build(newer: bool) -> Log {
    let mut log = Log::started();
    log.phase(Phase::Fetching);
    log.prints("remote: Counting objects:  50% (1/2)\rremote: Counting objects: 100% (2/2), done.");
    log.clock = 2;
    log.phase(Phase::Evaluating);
    let builds = [
        "sprocket-1.2",
        "wrench-3.0",
        "gearbox-0.4",
        "nixos-system-harbor-27.05",
    ];
    let downloads = ["washer-1.0", "bolt-2.1"];
    log.plans(0, &builds, &downloads, "402.5 MiB");
    log.clock = 40;
    log.event(JobEvent::Evaluated {
        drv: drv("nixos-system-harbor-27.05").parse().unwrap(),
        toplevel: path("nixos-system-harbor-27.05").parse().unwrap(),
    });
    log.phase(Phase::Building);
    log.plans(3, &builds, &downloads, "402.5 MiB");
    let sprocket = log.builds("sprocket-1.2");
    let wrench = log.builds("wrench-3.0");
    for path in downloads {
        log.copies(path);
    }
    log.output(sprocket, "Running phase: buildPhase");
    log.output(wrench, "forging");
    log.downloads(20, 1, 200 << 20);
    log.output(sprocket, "cc -c main.c");
    log.downloads(10, 2, 402 << 20);
    log.output(
        sprocket,
        "src/main.c:3:1: error: expected ';' before 'return'",
    );
    log.output(wrench, "polishing");
    log.output(sprocket, "make: *** [Makefile:12: main.o] Error 1");
    log.wait(8);
    log.broke(sprocket);
    log.tells(
        newer,
        "sprocket-1.2",
        2,
        &[
            "cc -c main.c",
            "src/main.c:3:1: error: expected ';' before 'return'",
            "make: *** [Makefile:12: main.o] Error 1",
        ],
    );
    log.tells_blocked(newer, "gearbox-0.4");
    log.message(
        1,
        "warning: killing stray builder process 991 (bash -e builder.sh)...",
    );
    log.stop(wrench);
    log.message(0, "❌ \u{1b}[31;1m\u{1b}[0m");
    log.tells_blocked(newer, "nixos-system-harbor-27.05");
    log.clock += 1;
    log.fail(Phase::Building, &cannot_build("nixos-system-harbor-27.05"));
    log
}
