//! what a job's log told: the phases it went through, what nix built and
//! downloaded, and why it failed. [super::transcript] reads the log and tells
//! a [Report] each fact as it finds it.

use std::collections::VecDeque;

use super::view::{
    BuildSpan, BuildStateView, CauseView, DiffSummary, DownloadsView, JobCard, JobReport,
    JobStateView, OutcomeView, PhaseSpan, PhaseView,
};
use crate::{
    common::model::{ClosureDiff, JobView, Progress, Timestamp},
    nix::Telling,
};

/// a job so far, or whole once it ended
#[derive(Clone, Debug, Default)]
pub struct Report {
    phases: Vec<PhaseSpan>,
    phase_lines: Vec<u64>,
    builds: Vec<BuildSpan>,
    /// what the nix calls that ended downloaded
    downloaded: DownloadsView,
    /// what the one under way did
    downloading: Downloading,
    cause: Option<CauseView>,
    diff: Option<ClosureDiff>,
    revision: u64,
}

#[derive(Clone, Copy, Debug, Default)]
struct Downloading {
    /// as nix counts, which coeus records several times a second
    counted: Option<DownloadsView>,
    /// how many paths nix said it copies, for a log that holds no counts
    announced: u32,
}

/// what a job's card shows of its log
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Facts {
    /// the phases entered so far, in order
    pub phases: Vec<PhaseSpan>,
    pub diff: Option<DiffSummary>,
    /// why it failed, in one line
    pub cause: Option<String>,
}

impl Report {
    /// raised by every change
    pub const fn revision(&self) -> u64 {
        self.revision
    }

    pub const fn diff(&self) -> Option<&ClosureDiff> {
        self.diff.as_ref()
    }

    pub const fn cause(&self) -> Option<&CauseView> {
        self.cause.as_ref()
    }

    pub fn facts(&self) -> Facts {
        Facts {
            phases: self.phases.clone(),
            diff: self.diff.as_ref().map(DiffSummary::from),
            cause: self.cause.as_ref().map(|cause| cause.title.clone()),
        }
    }

    /// the report of `job`, whose log has `lines` lines so far
    pub fn view(&self, job: &JobView, lines: u64) -> JobReport {
        let mut card = JobCard::from(job);
        let facts = self.facts();
        card.phases = facts.phases;
        card.diff = facts.diff;
        if let JobStateView::Finished { outcome } = &mut card.state {
            card.phase_started_at = None;
            if let OutcomeView::Failed { message, .. } | OutcomeView::RolledBack { message, .. } =
                outcome
                && let Some(cause) = facts.cause
            {
                *message = cause;
            }
        }

        let now = self.downloading.so_far();
        JobReport {
            job: card,
            builds: self.builds.clone(),
            downloads: DownloadsView {
                paths: self.downloaded.paths + now.paths,
                bytes: self.downloaded.bytes + now.bytes,
            },
            cause: self.cause.clone(),
            phase_lines: self.phase_lines.clone(),
            lines,
        }
    }

    pub(super) fn entered(&mut self, phase: PhaseView, at: Timestamp, line: u64) {
        self.left(at);
        self.phases.push(PhaseSpan {
            phase,
            started_at: at,
            ended_at: None,
        });
        self.phase_lines.push(line);
        self.cause = None;
    }

    /// the phase under way ended, if one was
    pub(super) fn left(&mut self, at: Timestamp) {
        self.revision += 1;
        if let Some(last) = self.phases.last_mut() {
            last.ended_at.get_or_insert(at);
        }
    }

    /// a derivation started building; the answer names it to [Report::ended]
    pub(super) fn building(&mut self, name: &str, at: Timestamp, line: u64) -> usize {
        self.revision += 1;
        self.builds.push(BuildSpan {
            name: name.to_owned(),
            state: BuildStateView::Running,
            started_at: at,
            ended_at: None,
            line,
        });
        self.builds.len() - 1
    }

    pub(super) fn ended(&mut self, build: usize, state: BuildStateView, at: Timestamp) {
        self.revision += 1;
        let build = &mut self.builds[build];
        build.state = state;
        build.ended_at = Some(at);
    }

    pub(super) fn copying(&mut self) {
        self.revision += 1;
        self.downloading.announced += 1;
    }

    pub(super) fn progressed(&mut self, progress: &Progress) {
        if progress.downloads.is_empty() {
            return;
        }
        let counted = DownloadsView {
            paths: progress.downloads.done,
            bytes: progress.downloaded_bytes,
        };
        let known = self.downloading.counted.unwrap_or_default();
        if known == counted {
            return;
        }
        // every nix call counts from zero
        if counted.paths < known.paths || counted.bytes < known.bytes {
            self.downloads_ended();
        }
        self.revision += 1;
        self.downloading.counted = Some(counted);
    }

    /// what the nix calls that just ended downloaded
    pub(super) fn downloads_ended(&mut self) -> DownloadsView {
        let ended = std::mem::take(&mut self.downloading).so_far();
        self.downloaded.paths += ended.paths;
        self.downloaded.bytes += ended.bytes;
        ended
    }

    pub(super) fn changes(&mut self, diff: &ClosureDiff) {
        self.revision += 1;
        self.diff = Some(diff.clone());
    }

    pub(super) fn failed(&mut self, cause: CauseView) {
        self.revision += 1;
        self.cause = Some(cause);
    }

    /// a derivation could not be built for want of the one that failed
    pub(super) fn blocked(&mut self, name: &str) {
        if let Some(cause) = &mut self.cause {
            self.revision += 1;
            cause.blocked.push(name.to_owned());
        }
    }

    /// a runner took the job up again, so whatever went wrong before did not
    /// end it
    pub(super) fn resumed(&mut self, at: Timestamp) {
        self.left(at);
        self.cause = None;
    }
}

impl Downloading {
    fn so_far(self) -> DownloadsView {
        self.counted.unwrap_or(DownloadsView {
            paths: self.announced,
            bytes: 0,
        })
    }
}

/// what one program printed, as far as it may explain why it failed: its last
/// lines, and the last ones that read like a reason
#[derive(Clone, Debug, Default)]
pub(super) struct Words {
    printed: u64,
    last: VecDeque<Said>,
    /// by [Telling], from [Telling::Aftermath]
    telling: [Option<Said>; 3],
}

#[derive(Clone, Debug)]
struct Said {
    /// how many lines the program printed before
    nth: u64,
    /// its line in the log
    line: u64,
    text: String,
}

impl Words {
    /// how many of the last lines are shown
    const EXCERPT: usize = 12;
    /// how far from the end a reason may be: a program that went on for
    /// longer did not fail of it
    const WINDOW: u64 = 200;

    pub fn of<'a>(lines: impl IntoIterator<Item = (u64, &'a str)>) -> Self {
        let mut words = Self::default();
        for (line, text) in lines {
            words.push(line, text);
        }
        words
    }

    pub const fn is_empty(&self) -> bool {
        self.printed == 0
    }

    pub fn push(&mut self, line: u64, text: &str) {
        // autoconf ends a complaint in a colon and says what it is about in
        // the line after
        for said in self.telling.iter_mut().flatten() {
            let rest = text.trim().trim_start_matches("*** ");
            let told = said.text.trim_end();
            if said.nth + 1 == self.printed && told.ends_with(':') && !rest.is_empty() {
                said.text = format!("{told} {rest}");
            }
        }
        let said = Said {
            nth: self.printed,
            line,
            text: text.to_owned(),
        };
        self.printed += 1;
        let slot = match Telling::of(text) {
            Telling::Nothing => None,
            Telling::Aftermath => Some(0),
            Telling::Complaint => Some(1),
            Telling::Error => Some(2),
        };
        if let Some(slot) = slot {
            self.telling[slot] = Some(said.clone());
        }
        if self.last.len() == Self::EXCERPT {
            self.last.pop_front();
        }
        self.last.push_back(said);
    }

    /// the line that explains the failure best, and its line in the log
    pub fn why(&self) -> Option<(u64, String)> {
        self.reason().or_else(|| {
            self.last
                .back()
                .map(|said| (said.line, said.text.trim().to_owned()))
        })
    }

    /// [Words::why], unless no line reads like a reason
    pub fn reason(&self) -> Option<(u64, String)> {
        let near = |said: &&Said| self.printed - said.nth <= Self::WINDOW;
        let said = self.telling.iter().rev().flatten().find(near)?;
        Some((said.line, without_place(said.text.trim()).to_owned()))
    }

    pub fn excerpt(&self) -> Vec<String> {
        self.last.iter().map(|said| said.text.clone()).collect()
    }
}

/// `src/main.c:3:1: error: expected ';'` without where it is
fn without_place(text: &str) -> &str {
    let Some((place, rest)) = text.split_once(": ") else {
        return text;
    };
    let mut parts = place.rsplit(':');
    let number = |part: Option<&str>| {
        part.is_some_and(|part| !part.is_empty() && part.bytes().all(|byte| byte.is_ascii_digit()))
    };
    let placed = !place.contains(' ') && number(parts.next()) && parts.next().is_some();
    if placed { rest } else { text }
}
