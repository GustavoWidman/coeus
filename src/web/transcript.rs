//! a job's log as the dashboard shows it. a log holds coeus's events, nix's
//! own JSON and whatever programs printed; a [Transcript] reads it from the
//! start and decides what a person sees of it: typed lines, a builder's under
//! its derivation's name, with what only repeats or fills marked as detail.
//! nothing but blank lines is left out. what the lines add up to is the
//! [Report].
//!
//! the same frames give the same lines however they were batched, so a line's
//! number means the same on every host that serves the log.

use std::{borrow::Cow, collections::HashMap, time::Duration};

use super::{
    report::{Report, Words},
    view::{BuildStateView, CauseView, LineKind, LogLine},
};
use crate::{
    common::model::{AttachFrame, Failure, JobEvent, Outcome, Phase, Stamped, Timestamp},
    nix::{
        Activity, ActivityId, BuildFault, Counts, Event, Fault, Level, Line, Msg, NixError, Part,
        ResultKind, Start, drv_name, strip_ansi,
    },
    ui::{diff, format},
};

/// reads one job's log, from its start
#[derive(Debug)]
pub struct Transcript {
    /// when the last event before the current line was recorded
    at: Timestamp,
    /// the number of the next line
    next: u64,
    /// the lines read since they were last taken
    lines: Vec<LogLine>,
    started: bool,
    finished: bool,
    phase: Option<Phase>,
    /// the builds under way
    building: HashMap<ActivityId, Builder>,
    /// builds nix stopped following without having said how they ended
    unsettled: Vec<Unsettled>,
    tally: Option<BuildTally>,
    /// the derivation each running post-build hook runs for
    hooks: HashMap<ActivityId, String>,
    plan: Plan,
    /// what programs outside of a build printed in this phase
    words: Words,
    /// [Transcript::words] when activation failed, before going back added
    /// its own
    last_words: Option<Words>,
    /// this phase's errors that name no build, with the line each is at
    errors: Vec<(u64, NixError)>,
    /// the derivations that failed by themselves, by path
    broken: Vec<String>,
    /// the ones that needed them, by path
    blocked: Vec<String>,
    report: Report,
}

/// a derivation's build, from its first line to its last
#[derive(Debug)]
struct Builder {
    drv: String,
    name: String,
    /// its place in the [Report]
    span: usize,
    started_at: Timestamp,
    words: Words,
}

#[derive(Debug)]
struct Unsettled {
    builder: Builder,
    at: Timestamp,
    /// nix counted a failure, and its message is yet to come
    failed: bool,
}

/// how nix's own count of builds moved, beyond the builds it was matched to:
/// nix reports the count first, then stops following the build
#[derive(Debug)]
struct BuildTally {
    id: ActivityId,
    counts: Counts,
    built: u64,
    failed: u64,
}

/// how a build ended
enum End<'a> {
    Built,
    Failed(Option<&'a BuildFault>),
    Stopped,
}

impl Default for Transcript {
    fn default() -> Self {
        Self {
            at: Timestamp(0),
            next: 0,
            lines: Vec::new(),
            started: false,
            finished: false,
            phase: None,
            building: HashMap::new(),
            unsettled: Vec::new(),
            tally: None,
            hooks: HashMap::new(),
            plan: Plan::default(),
            words: Words::default(),
            last_words: None,
            errors: Vec::new(),
            broken: Vec::new(),
            blocked: Vec::new(),
            report: Report::default(),
        }
    }
}

impl Transcript {
    /// the lines `frames` add
    pub fn lines(&mut self, frames: &[AttachFrame]) -> Vec<LogLine> {
        for frame in frames {
            match frame {
                AttachFrame::Event(stamped) => self.event(stamped),
                AttachFrame::Nix(bytes) => {
                    for raw in String::from_utf8_lossy(bytes).lines() {
                        self.nix(raw);
                    }
                }
            }
        }
        std::mem::take(&mut self.lines)
    }

    pub const fn report(&self) -> &Report {
        &self.report
    }

    /// whether the job ended, so nothing follows
    pub const fn is_finished(&self) -> bool {
        self.finished
    }

    /// adds a line unless it is blank, and says where it went
    fn put(&mut self, kind: LineKind, text: &str, from: Option<&str>, detail: bool) -> Option<u64> {
        let text = clean(text)?;
        let line = self.next;
        self.next += 1;
        self.lines.push(LogLine {
            at: self.at,
            kind,
            text: text.into_owned(),
            from: from.map(str::to_owned),
            detail,
        });
        Some(line)
    }

    fn note(&mut self, text: &str) {
        for line in text.lines() {
            self.put(LineKind::Note, line, None, false);
        }
    }

    fn event(&mut self, stamped: &Stamped<JobEvent>) {
        if let JobEvent::Progress(progress) = &stamped.event {
            self.at = stamped.at;
            self.report.progressed(progress);
            return;
        }
        self.plan_ends();
        if matches!(stamped.event, JobEvent::Started { .. }) && self.started {
            // the runner before died, no later than the last thing it wrote
            self.close(false);
            self.report.resumed(self.at);
            self.forget_phase();
        }
        self.at = stamped.at;

        match &stamped.event {
            JobEvent::Started {
                attempt, version, ..
            } => {
                self.started = true;
                let again = match attempt {
                    0 | 1 => String::new(),
                    attempt => format!(", attempt {attempt}"),
                };
                self.note(&format!("coeus {version} took the job{again}"));
            }
            JobEvent::Phase(phase) => {
                self.close(true);
                self.forget_phase();
                self.phase = Some(*phase);
                let line = self.next;
                self.put(LineKind::Phase, phase.as_str(), None, false);
                self.report.entered((*phase).into(), self.at, line);
            }
            JobEvent::Evaluated { toplevel, .. } => {
                self.note(&format!("evaluated {}", toplevel.name()));
            }
            JobEvent::Progress(_) => {}
            JobEvent::Diff(changes) => {
                self.close(true);
                self.report.changes(changes);
                match changes.is_empty() {
                    true => self.note("no package changes"),
                    false => self.note(&diff::totals(changes)),
                }
            }
            JobEvent::Note(note) => {
                // the output that follows is of going back, not of what failed
                if self.activates() && note.contains(": going back to ") {
                    self.last_words = Some(std::mem::take(&mut self.words));
                }
                self.note(note);
            }
            JobEvent::Finished(outcome) => self.finish(outcome),
        }
    }

    fn finish(&mut self, outcome: &Outcome) {
        self.close(matches!(outcome, Outcome::Succeeded | Outcome::UpToDate));
        self.report.left(self.at);
        self.finished = true;

        let Some(failure) = outcome.failure() else {
            let kind = match outcome.is_success() {
                true => LineKind::Done,
                false => LineKind::Failed,
            };
            self.put(kind, &outcome.to_string(), None, false);
            return;
        };

        let cause = self.cause(failure);
        let told = Failure::new(failure.phase, cause.title.clone());
        let outcome = match outcome {
            Outcome::RolledBack(_) => Outcome::RolledBack(told),
            _ => Outcome::Failed(told),
        };
        self.report.failed(cause);
        self.put(LineKind::Failed, &outcome.to_string(), None, false);
    }

    /// everything nix was doing is over: with the call that did it, which
    /// went well if `done`, or with the job
    fn close(&mut self, done: bool) {
        self.plan_ends();
        let mut rest = std::mem::take(&mut self.unsettled);
        rest.extend(self.building.drain().map(|(_, builder)| Unsettled {
            builder,
            at: self.at,
            failed: false,
        }));
        rest.sort_by_key(|build| build.builder.span);
        for build in rest {
            let end = match (build.failed, done) {
                (true, _) => End::Failed(None),
                (false, true) => End::Built,
                (false, false) => End::Stopped,
            };
            self.end(&build.builder, &end, build.at);
        }

        let downloads = self.report.downloads_ended();
        if downloads.paths > 0 {
            let mut text = format!("downloaded {}", counted(downloads.paths, "path"));
            if downloads.bytes > 0 {
                text += &format!(", {}", size(downloads.bytes));
            }
            self.note(&text);
        }

        if !done && !self.blocked.is_empty() {
            let text = blocked(self.blocked.len(), &self.broken);
            self.put(LineKind::Error, &text, None, false);
            self.blocked.clear();
        }
    }

    fn forget_phase(&mut self) {
        self.tally = None;
        self.hooks.clear();
        self.words = Words::default();
        self.last_words = None;
        self.errors.clear();
        self.broken.clear();
        self.blocked.clear();
    }

    fn activates(&self) -> bool {
        self.phase >= Some(Phase::Activating)
    }

    fn nix(&mut self, raw: &str) {
        let event = match Line::parse(raw) {
            Line::Nix(event) => event,
            Line::Output(text) => return self.printed(text),
        };

        // a log without nix's counts still tells a failure, right after the
        // build stops
        let error = matches!(&event, Event::Msg(msg) if msg.level == Level::Error);
        if self.tally.is_none() && !error {
            for build in std::mem::take(&mut self.unsettled) {
                self.end(&build.builder, &End::Built, build.at);
            }
        }

        match event {
            Event::Start(start) => self.start(&start),
            Event::Stop(id) => {
                self.hooks.remove(&id);
                if let Some(builder) = self.building.remove(&id) {
                    self.unsettled.push(Unsettled {
                        builder,
                        at: self.at,
                        failed: false,
                    });
                    self.settle();
                }
            }
            Event::Result(report) => {
                if let Some(counts) = report.progress() {
                    self.count(report.id, counts);
                } else if let Some(text) = report.log_line() {
                    self.built(report.id, &text);
                } else if report.kind == ResultKind::PostBuildLogLine
                    && let Some(text) = report.fields.first_str()
                {
                    let from = self.hooks.get(&report.id).cloned();
                    self.put(LineKind::Output, &text, from.as_deref(), true);
                }
            }
            Event::Msg(message) => self.message(&message),
        }
    }

    fn start(&mut self, start: &Start<'_>) {
        self.plan_ends();
        match start.activity {
            Activity::Build => {
                let Some(drv) = start.drv_path() else {
                    return;
                };
                let name = drv_name(&drv).to_owned();
                let text = match start.text.split_once("' on '") {
                    Some((_, machine)) => format!("started on {}", machine.trim_end_matches('\'')),
                    None => "started".to_owned(),
                };
                let line = self.next;
                self.put(LineKind::Build, &text, Some(&name), false);
                let builder = Builder {
                    span: self.report.building(&name, self.at, line),
                    drv: drv.into_owned(),
                    name,
                    started_at: self.at,
                    words: Words::default(),
                };
                self.building.insert(start.id, builder);
            }
            Activity::Builds => {
                self.tally = Some(BuildTally {
                    id: start.id,
                    counts: Counts::default(),
                    built: 0,
                    failed: 0,
                });
            }
            Activity::PostBuildHook => {
                if let Some(drv) = start.fields.first_str() {
                    self.hooks.insert(start.id, drv_name(&drv).to_owned());
                }
            }
            Activity::CopyPath => {
                self.report.copying();
                self.put(LineKind::Fetch, &start.text, None, true);
            }
            _ if start.level > Level::Info => {}
            Activity::CopyPaths
            | Activity::FileTransfer
            | Activity::Substitute
            | Activity::FetchTree => {
                self.put(LineKind::Fetch, &start.text, None, false);
            }
            _ => {
                self.put(LineKind::Note, &start.text, None, false);
            }
        }
    }

    /// a line the builder of activity `id` printed
    fn built(&mut self, id: ActivityId, text: &str) {
        let Some(text) = clean(text) else {
            return;
        };
        let line = self.next;
        let builder = self.building.get_mut(&id);
        let from = builder.map(|builder| {
            builder.words.push(line, &text);
            builder.name.clone()
        });
        self.put(output_kind(&text), &text, from.as_deref(), false);
    }

    fn count(&mut self, id: ActivityId, counts: Counts) {
        let Some(tally) = self.tally.as_mut().filter(|tally| tally.id == id) else {
            return;
        };
        tally.built += counts.done.saturating_sub(tally.counts.done);
        tally.failed += counts.failed.saturating_sub(tally.counts.failed);
        tally.counts = counts;
        self.settle();
    }

    /// matches the builds nix stopped following to how it counted them
    fn settle(&mut self) {
        let Some(tally) = &mut self.tally else {
            return;
        };
        let mut built = Vec::new();
        for mut build in std::mem::take(&mut self.unsettled) {
            if !build.failed && tally.failed > 0 {
                tally.failed -= 1;
                build.failed = true;
            } else if !build.failed && tally.built > 0 {
                tally.built -= 1;
                built.push(build);
                continue;
            }
            self.unsettled.push(build);
        }
        for build in built {
            self.end(&build.builder, &End::Built, build.at);
        }
    }

    /// the build of `drv`, no longer followed, and when it ended
    fn take_build(&mut self, drv: &str) -> Option<(Builder, Timestamp)> {
        let running = self
            .building
            .iter()
            .find_map(|(id, builder)| (builder.drv == drv).then_some(*id));
        if let Some(builder) = running.and_then(|id| self.building.remove(&id)) {
            // nix counts the failure before it tells it
            if let Some(tally) = &mut self.tally {
                tally.failed = tally.failed.saturating_sub(1);
            }
            return Some((builder, self.at));
        }

        let stopped = self
            .unsettled
            .iter()
            .rposition(|build| build.builder.drv == drv || build.builder.name == drv_name(drv))?;
        let build = self.unsettled.remove(stopped);
        Some((build.builder, build.at))
    }

    fn end(&mut self, builder: &Builder, end: &End<'_>, at: Timestamp) -> u64 {
        let took = took(builder.started_at.until(at));
        let (state, text) = match end {
            End::Built => (BuildStateView::Built, format!("built in {took}")),
            End::Failed(fault) => {
                let how = fault.map(how).unwrap_or_default();
                (BuildStateView::Failed, format!("failed after {took}{how}"))
            }
            End::Stopped => (BuildStateView::Stopped, format!("stopped after {took}")),
        };
        let line = self.next;
        let detail = matches!(end, End::Stopped);
        self.put(LineKind::Build, &text, Some(&builder.name), detail);
        self.report.ended(builder.span, state, at);
        line
    }

    fn message(&mut self, message: &Msg<'_>) {
        match message.level {
            Level::Error => {
                self.plan_ends();
                self.error(&message.text);
            }
            Level::Warn => {
                self.plan_ends();
                // what nix does to the other builds once one failed
                let detail = message.text.contains("killing stray builder process");
                for line in message.text.lines() {
                    self.put(LineKind::Warning, line, None, detail);
                }
            }
            Level::Notice | Level::Info => {
                for line in message.text.lines() {
                    if self.plan.reads(line) {
                        self.put(LineKind::Note, line, None, true);
                    } else {
                        self.printed(line);
                    }
                }
            }
            _ => {}
        }
    }

    /// a line of a program that is not a builder, or of nix itself: the log
    /// does not tell them apart
    fn printed(&mut self, text: &str) {
        self.plan_ends();
        let Some(text) = clean(text) else {
            return;
        };
        if self.phase < Some(Phase::Activating) && is_git_transfer(&text) {
            self.put(LineKind::Fetch, &text, None, true);
            return;
        }
        if text.starts_with("copying path '") {
            self.put(LineKind::Fetch, &text, None, true);
            return;
        }
        // an event too long for the log, which holds only its start
        if text.starts_with(r#"{"action":""#) {
            self.put(LineKind::Note, &text, None, true);
            return;
        }

        self.words.push(self.next, &text);
        let kind = match output_kind(&text) {
            LineKind::Output if !self.activates() => LineKind::Note,
            kind => kind,
        };
        // agenix names every secret it decrypts
        let detail = text.starts_with("decrypting '/nix/store/");
        self.put(kind, &text, None, detail);
    }

    fn error(&mut self, text: &str) {
        let error = NixError::parse(text);
        match &error.fault {
            Fault::Build(fault) => self.broke(&error, fault),
            Fault::Blocked(drvs) => {
                for line in &error.lines {
                    self.put(LineKind::Error, &line.text, None, true);
                }
                for drv in drvs {
                    let drv = drv.split_once('^').map_or(drv.as_str(), |(drv, _)| drv);
                    if !self
                        .blocked
                        .iter()
                        .chain(&self.broken)
                        .any(|known| known == drv)
                    {
                        self.blocked.push(drv.to_owned());
                        self.report.blocked(drv_name(drv));
                    }
                }
            }
            Fault::Other => {
                let line = self.next;
                for part in &error.lines {
                    // nix marks what it was asked to build with a cross, and
                    // goes on without a machine it cannot reach
                    let (kind, detail) = match part.part {
                        _ if part.text.starts_with('❌') => (LineKind::Note, true),
                        Part::Trace => (LineKind::Error, true),
                        Part::Headline if part.text.starts_with("cannot build on '") => {
                            (LineKind::Warning, false)
                        }
                        Part::Headline if part.text.starts_with("error (ignored)") => {
                            (LineKind::Warning, false)
                        }
                        _ => (LineKind::Error, false),
                    };
                    self.put(kind, &part.text, None, detail);
                }
                self.errors.push((line, error));
            }
        }
    }

    /// nix says why a derivation did not build
    fn broke(&mut self, error: &NixError, fault: &BuildFault) {
        let name = drv_name(&fault.drv).to_owned();
        let build = self.take_build(&fault.drv);
        let mut words = match &build {
            Some((builder, _)) => builder.words.clone(),
            None => Words::default(),
        };

        // nix repeats what its builder printed last, which the log holds
        // already unless the build ran where nobody followed it
        let repeats = !words.is_empty() || self.broken.contains(&fault.drv);
        for quote in error.quotes() {
            let kind = output_kind(quote);
            if let Some(line) = self.put(kind, quote, Some(&name), repeats)
                && !repeats
            {
                words.push(line, quote);
            }
        }

        let line = match &build {
            Some((builder, at)) => self.end(builder, &End::Failed(Some(fault)), *at),
            None => {
                let line = self.next;
                let again = self.broken.contains(&fault.drv);
                let text = format!("{name} failed to build{}", how(fault));
                self.put(LineKind::Error, &text, None, again);
                line
            }
        };
        for part in &error.lines {
            match part.part {
                Part::Quote => {}
                Part::Message => {
                    self.put(LineKind::Error, &part.text, Some(&name), false);
                }
                _ => {
                    self.put(LineKind::Error, &part.text, None, true);
                }
            }
        }

        if self.broken.is_empty() {
            let said = words.why();
            let mut excerpt = words.excerpt();
            excerpt.extend(
                error
                    .parts(Part::Message)
                    .map(|text| text.trim().to_owned()),
            );
            self.report.failed(CauseView {
                phase: self.phase.unwrap_or(Phase::Building).into(),
                title: error.title(),
                line: Some(said.as_ref().map_or(line, |(line, _)| *line)),
                why: fault.reason.clone().or(said.map(|(_, text)| text)),
                package: Some(name),
                exit_code: fault.exit_code,
                excerpt,
                blocked: Vec::new(),
            });
        }
        if !self.broken.contains(&fault.drv) {
            self.broken.push(fault.drv.clone());
        }
    }

    /// why the job failed, given what its runner said
    fn cause(&mut self, failure: &Failure) -> CauseView {
        let phase = failure.phase.into();
        if let Some(cause) = self.report.cause()
            && cause.phase == phase
        {
            return cause.clone();
        }

        // some daemons word it as nix does, `error: ` and all
        let told = NixError::parse(&failure.message).title();
        let error = self
            .errors
            .iter()
            .rev()
            .find(|(_, error)| error.title() == told || error.headline == told);
        if let Some((line, error)) = error {
            let place = error.parts(Part::Position).next();
            return CauseView {
                phase,
                title: error.title(),
                why: place
                    .map(|place| place.trim_end_matches(':').to_owned())
                    .or_else(|| self.words.reason().map(|(_, text)| text)),
                package: None,
                exit_code: None,
                excerpt: error
                    .lines
                    .iter()
                    .filter(|line| matches!(line.part, Part::Message | Part::Position))
                    .map(|line| line.text.clone())
                    .collect(),
                line: Some(*line),
                blocked: Vec::new(),
            };
        }

        let words = self.last_words.take().unwrap_or_else(|| self.words.clone());
        let logged = !words.is_empty();
        let words = match logged {
            true => words,
            false => Words::of(failure.tail.iter().map(|text| (0, text.as_str()))),
        };
        let why = words.why().filter(|(_, text)| *text != failure.message);
        CauseView {
            phase,
            title: match NixError::parse(&failure.message) {
                error if error.fault != Fault::Other => error.title(),
                _ => match failure.message.strip_prefix("error: ") {
                    Some(message) => message.to_owned(),
                    None => failure.message.clone(),
                },
            },
            line: why.as_ref().filter(|_| logged).map(|(line, _)| *line),
            why: why.map(|(_, text)| text),
            package: None,
            exit_code: None,
            excerpt: words.excerpt(),
            blocked: Vec::new(),
        }
    }

    fn plan_ends(&mut self) {
        if let Some((text, again)) = self.plan.ends() {
            self.put(LineKind::Note, &text, None, again);
        }
    }
}

/// what nix says it will do, before it does it: how many derivations it
/// builds and paths it downloads, each followed by the list of them
#[derive(Debug, Default)]
struct Plan {
    builds: u32,
    downloads: u32,
    /// how much the downloads come to, as nix words it
    size: Option<String>,
    /// the plan told last. evaluating and building both start with it
    told: Option<String>,
}

impl Plan {
    /// whether `line` is part of a plan
    fn reads(&mut self, line: &str) -> bool {
        if let Some(builds) = planned(line, "derivation", " will be built") {
            self.builds = builds;
            return true;
        }
        if let Some(downloads) = planned(line, "path", " will be fetched") {
            self.downloads = downloads;
            self.size = line
                .split_once('(')
                .and_then(|(_, sizes)| sizes.split_once(" download"))
                .map(|(size, _)| size.to_owned());
            return true;
        }
        !self.is_empty() && line.starts_with("  /nix/store/")
    }

    const fn is_empty(&self) -> bool {
        self.builds == 0 && self.downloads == 0
    }

    /// the plan in one line, once it is whole, and whether it was told before
    fn ends(&mut self) -> Option<(String, bool)> {
        if self.is_empty() {
            return None;
        }
        let builds = std::mem::take(&mut self.builds);
        let downloads = std::mem::take(&mut self.downloads);
        let size = self.size.take();

        let mut parts = Vec::new();
        if builds > 0 {
            parts.push(format!("{builds} to build"));
        }
        if downloads > 0 {
            let size = size.map_or_else(String::new, |size| format!(" ({size})"));
            parts.push(format!("{downloads} to download{size}"));
        }
        let text = parts.join(", ");
        let again = self.told.as_ref() == Some(&text);
        self.told = Some(text.clone());
        Some((text, again))
    }
}

/// how many `these 31 derivations will be built:` announces
fn planned(line: &str, thing: &str, happens: &str) -> Option<u32> {
    let (what, rest) = line.split_once(happens)?;
    if !rest.ends_with(':') {
        return None;
    }
    if what.strip_prefix("this ") == Some(thing) {
        return Some(1);
    }
    let (count, things) = what.strip_prefix("these ")?.split_once(' ')?;
    (things.strip_suffix('s') == Some(thing))
        .then(|| count.parse().ok())
        .flatten()
}

/// how a build failed, after `failed after 38s`: `, exit code 1`
fn how(fault: &BuildFault) -> String {
    match (fault.exit_code, &fault.reason) {
        (Some(code), _) => format!(", exit code {code}"),
        (None, Some(reason)) => {
            let reason = reason
                .strip_prefix("builder failed due to ")
                .or_else(|| reason.strip_prefix("builder "))
                .unwrap_or(reason);
            format!(", {reason}")
        }
        (None, None) => String::new(),
    }
}

/// `4 builds needed ripgrep-14.1.0 and were stopped`
fn blocked(count: usize, broken: &[String]) -> String {
    let what = match broken {
        [] => "something that failed".to_owned(),
        [one] => drv_name(one).to_owned(),
        [one, other] => format!("{} or {}", drv_name(one), drv_name(other)),
        more => format!("one of the {} that failed", more.len()),
    };
    match count {
        1 => format!("1 build needed {what} and was stopped"),
        count => format!("{count} builds needed {what} and were stopped"),
    }
}

fn counted(count: u32, thing: &str) -> String {
    match count {
        1 => format!("1 {thing}"),
        count => format!("{count} {thing}s"),
    }
}

/// `402 MiB`, `1.5 GiB`
fn size(bytes: u64) -> String {
    format::bytes(bytes).replace(".0 ", " ")
}

/// `38s`, `1m 4s`, `2h 10m`
fn took(duration: Duration) -> String {
    let seconds = duration.as_secs();
    match seconds {
        0 => "under a second".to_owned(),
        1..60 => format!("{seconds}s"),
        60..3600 => format!("{}m {}s", seconds / 60, seconds % 60),
        _ => format!("{}h {}m", seconds / 3600, seconds % 3600 / 60),
    }
}

/// a line as it is shown, or none if it is blank: without terminal escapes,
/// and of a line redrawn in place what it was drawn as last
fn clean(text: &str) -> Option<Cow<'_, str>> {
    fn last(text: &str) -> &str {
        text.rsplit('\r')
            .map(str::trim_end)
            .find(|drawn| !drawn.is_empty())
            .unwrap_or_default()
    }

    let text = match strip_ansi(text) {
        Cow::Borrowed(text) => Cow::Borrowed(last(text)),
        Cow::Owned(text) => Cow::Owned(last(&text).to_owned()),
    };
    (!text.trim_start().is_empty()).then_some(text)
}

/// whether a program's line is an error or a warning. it has to say so in so
/// many words: `error:`, `warning:`, `FAILED`
fn output_kind(text: &str) -> LineKind {
    let bytes = text.as_bytes();
    let starts = |at: usize| {
        at == 0 || !(bytes[at - 1].is_ascii_alphanumeric() || matches!(bytes[at - 1], b'-' | b'_'))
    };
    let ends_with = |end: usize, word: &str| {
        end >= word.len()
            && bytes[end - word.len()..end].eq_ignore_ascii_case(word.as_bytes())
            && starts(end - word.len())
    };

    let mut kind = LineKind::Output;
    for (at, byte) in bytes.iter().enumerate() {
        if !matches!(byte, b':' | b'[') {
            continue;
        }
        if ends_with(at, "error") || *byte == b':' && ends_with(at, "fatal") {
            return LineKind::Error;
        }
        if *byte == b':' && ends_with(at, "warning") {
            kind = LineKind::Warning;
        }
    }
    match text.match_indices("FAILED").any(|(at, _)| starts(at)) {
        true => LineKind::Error,
        false => kind,
    }
}

/// what git prints while it fetches a flake
fn is_git_transfer(text: &str) -> bool {
    let counts = [
        "Enumerating objects",
        "Counting objects",
        "Compressing objects",
        "Total ",
        "Receiving objects:",
        "Resolving deltas:",
        "Unpacking objects:",
        "Updating files:",
    ];
    let said = text.strip_prefix("remote: ").unwrap_or(text);
    counts.iter().any(|start| said.starts_with(start))
        || text.starts_with("From ") && text.contains("://")
        || text.contains(" -> refs/")
        || text.contains(" -> origin/")
}
