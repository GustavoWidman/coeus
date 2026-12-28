//! a simulated job's log, written as a runner writes one: coeus's own
//! events beside the internal JSON nix logs with

use serde_json::json;

use crate::{
    common::model::{AttachFrame, JobEvent, Stamped, Timestamp},
    nix::LogFold,
};

/// the log, in the order it was written; a frame's index is its offset
#[derive(Clone, Debug, Default)]
pub struct Log {
    pub frames: Vec<AttachFrame>,
    /// the last nix activity started
    activity: u64,
}

/// what nix says it is doing, numbered as nix numbers it
#[derive(Clone, Copy, Debug)]
pub enum Kind {
    CopyPath = 100,
    FileTransfer = 101,
    Realise = 102,
    CopyPaths = 103,
    Builds = 104,
    Build = 105,
    FetchTree = 112,
}

/// how far an activity is, in what it counts
#[derive(Clone, Copy, Debug, Default)]
pub struct Counts {
    pub done: u64,
    pub expected: u64,
    pub running: u64,
    pub failed: u64,
}

impl Log {
    /// what the newest runner makes of what nix and other programs wrote
    pub fn fold(&self) -> LogFold {
        let took = |frame: &AttachFrame| {
            matches!(
                frame,
                AttachFrame::Event(Stamped {
                    event: JobEvent::Started { .. },
                    ..
                })
            )
        };
        let start = self.frames.iter().rposition(took).unwrap_or(0);
        let mut fold = LogFold::new();
        for frame in &self.frames[start..] {
            if let AttachFrame::Nix(bytes) = frame {
                for line in String::from_utf8_lossy(bytes).lines() {
                    fold.feed(line);
                }
            }
        }
        fold
    }

    pub fn event(&mut self, at: i64, event: JobEvent) {
        self.frames.push(AttachFrame::Event(Stamped {
            at: Timestamp(at),
            event,
        }));
    }

    /// a line a program printed outside nix
    pub fn output(&mut self, text: &str) {
        self.frames
            .push(AttachFrame::Nix(format!("{text}\n").into_bytes()));
    }

    /// what nix prints at the level of errors
    pub fn error(&mut self, text: &str) {
        self.message(0, text);
    }

    pub fn warning(&mut self, text: &str) {
        self.message(1, text);
    }

    /// something nix tells
    pub fn info(&mut self, text: &str) {
        self.message(3, text);
    }

    fn message(&mut self, level: u8, text: &str) {
        self.nix(json!({ "action": "msg", "level": level, "msg": text }));
    }

    /// nix fetches `url`, a flake or one of its inputs
    pub fn fetch(&mut self, url: &str) {
        let text = format!("fetching {url}");
        let id = self.start(0, Kind::FetchTree, 3, &text, json!([]));
        self.stop(id);
    }

    /// nix starts an activity under `parent`, and what it reports next goes
    /// to the id. only levels up to 3 are for people
    pub fn start(
        &mut self,
        parent: u64,
        kind: Kind,
        level: u8,
        text: &str,
        fields: serde_json::Value,
    ) -> u64 {
        self.activity += 1;
        let id = self.activity;
        self.nix(json!({
            "action": "start",
            "id": id,
            "level": level,
            "parent": parent,
            "type": kind as u16,
            "text": text,
            "fields": fields,
        }));
        id
    }

    pub fn stop(&mut self, id: u64) {
        self.nix(json!({ "action": "stop", "id": id }));
    }

    /// a line the builder of activity `id` printed
    pub fn builder(&mut self, id: u64, text: &str) {
        self.result(id, 101, json!([text]));
    }

    pub fn progress(&mut self, id: u64, counts: Counts) {
        let Counts {
            done,
            expected,
            running,
            failed,
        } = counts;
        self.result(id, 105, json!([done, expected, running, failed]));
    }

    /// how much of `kind` is ahead of activity `id` in all
    pub fn expect(&mut self, id: u64, kind: Kind, amount: u64) {
        self.result(id, 106, json!([kind as u16, amount]));
    }

    fn result(&mut self, id: u64, kind: u16, fields: serde_json::Value) {
        self.nix(json!({ "action": "result", "id": id, "type": kind, "fields": fields }));
    }

    fn nix(&mut self, event: serde_json::Value) {
        self.frames
            .push(AttachFrame::Nix(format!("@nix {event}\n").into_bytes()));
    }
}
