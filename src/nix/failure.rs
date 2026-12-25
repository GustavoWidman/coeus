//! nix's error messages, read for what went wrong. nix reports a broken build
//! once, then once more for every derivation that needed it, so its last error
//! names what the cause blocked. it also pads each message with what a reader
//! has seen or has no use for: the builder's last lines, the output paths, the
//! trace of an evaluation.

use super::strip_ansi;

/// an error message of nix's
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct NixError {
    /// what it says went wrong, without its `error:`; of an error with a
    /// trace, what the innermost one says
    pub headline: String,
    pub fault: Fault,
    /// the message without its escapes and blank lines
    pub lines: Vec<ErrorLine>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Fault {
    /// a derivation did not build, for a reason of its own
    Build(BuildFault),
    /// derivations, by path, that lack something that did not build
    Blocked(Vec<String>),
    /// evaluating, fetching, or the store itself
    Other,
}

/// why one derivation did not build
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct BuildFault {
    /// the derivation's path
    pub drv: String,
    pub exit_code: Option<i32>,
    /// what stopped it when its builder did not end on its own, in nix's
    /// words: `timed out after 3600 seconds`
    pub reason: Option<String>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ErrorLine {
    pub part: Part,
    pub text: String,
}

/// what a line of an error message is there for
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Part {
    /// the line the [NixError::headline] comes from
    Headline,
    /// more of what went wrong
    Message,
    /// where in the source, and the source around it
    Position,
    /// how evaluation got there
    Trace,
    /// a line the failed builder printed, repeated
    Quote,
    /// paths, advice, and what [BuildFault] holds already
    Aside,
}

impl NixError {
    pub fn parse(text: &str) -> Self {
        let text = strip_ansi(text);
        let raw: Vec<&str> = text
            .lines()
            .map(str::trim_end)
            .filter(|line| !line.is_empty())
            .collect();

        let innermost = raw.iter().rposition(|line| error_text(line).is_some());
        let at = innermost.unwrap_or(0);
        let first = raw.get(at).copied().unwrap_or_default();
        let indent = first.len() - first.trim_start().len();
        let own = error_text(first).unwrap_or(first.trim());

        let after = raw.get(at + 1..).unwrap_or_default();
        let fault = fault(own, after);
        let mut lines: Vec<ErrorLine> = raw[..at.min(raw.len())]
            .iter()
            .map(|line| ErrorLine::new(Part::Trace, line))
            .collect();
        if !first.is_empty() {
            lines.push(ErrorLine::new(Part::Headline, first.trim_start()));
        }
        let mut traced = false;
        for line in after {
            traced |= line.trim_start().starts_with('…');
            let part = match traced {
                true => Part::Trace,
                false => part(line, &fault),
            };
            lines.push(match part {
                Part::Quote => ErrorLine::new(part, quoted(line).unwrap_or_default()),
                _ => ErrorLine::new(part, dedent(line, indent.max(INDENT))),
            });
        }

        Self {
            headline: match own {
                "" => spelled_out(&lines),
                own => own.to_owned(),
            },
            fault,
            lines,
        }
    }

    /// what went wrong in one line, derivations by name:
    /// `ripgrep-14.1.0 failed to build`
    pub fn title(&self) -> String {
        match &self.fault {
            Fault::Build(fault) => format!("{} failed to build", drv_name(&fault.drv)),
            Fault::Blocked(drvs) => {
                let drv = drvs.last().map_or("the system", |drv| drv_name(drv));
                format!("something {drv} needs failed to build")
            }
            Fault::Other => self.headline.clone(),
        }
    }

    /// the builder's last lines, as nix repeats them
    pub fn quotes(&self) -> impl DoubleEndedIterator<Item = &str> {
        self.parts(Part::Quote)
    }

    pub fn parts(&self, part: Part) -> impl DoubleEndedIterator<Item = &str> {
        self.lines
            .iter()
            .filter(move |line| line.part == part)
            .map(|line| line.text.as_str())
    }
}

impl ErrorLine {
    fn new(part: Part, text: &str) -> Self {
        Self {
            part,
            text: text.to_owned(),
        }
    }
}

/// how far nix indents what follows `error:`
const INDENT: usize = "error: ".len();

/// what follows `error:` when the line opens with it
fn error_text(line: &str) -> Option<&str> {
    line.trim_start().strip_prefix("error:").map(str::trim)
}

/// a builder's line without the `> ` nix puts before it
fn quoted(line: &str) -> Option<&str> {
    let rest = line.trim_start().strip_prefix('>')?;
    Some(rest.strip_prefix(' ').unwrap_or(rest))
}

fn dedent(line: &str, most: usize) -> &str {
    let spaces = line.bytes().take(most).take_while(|byte| *byte == b' ');
    &line[spaces.count()..]
}

fn part(line: &str, fault: &Fault) -> Part {
    let line = line.trim();
    let padding = [
        "Reason:",
        "Output paths:",
        "For full logs, run",
        "nix log /nix/store/",
        "/nix/store/",
    ];
    let quotes = |line: &str| {
        line.starts_with(['L', 'l'])
            && line[1..].starts_with("ast ")
            && line.ends_with("log lines:")
    };
    match fault {
        Fault::Build(_) | Fault::Blocked(_) => {
            if quoted(line).is_some() {
                Part::Quote
            } else if quotes(line) || padding.iter().any(|start| line.starts_with(start)) {
                Part::Aside
            } else {
                Part::Message
            }
        }
        Fault::Other => match is_position(line) {
            true => Part::Position,
            false => Part::Message,
        },
    }
}

/// `at /etc/nixos/flake.nix:12:5:`, or a line of the source nix shows below:
/// `12|   boot = …`, `  |   ^`
fn is_position(line: &str) -> bool {
    let place = line.strip_prefix("at ").is_some_and(|place| {
        place.starts_with(['/', '«'])
            || place
                .trim_end_matches(':')
                .ends_with(|c: char| c.is_ascii_digit())
    });
    let source = line
        .split_once('|')
        .is_some_and(|(number, _)| number.trim().bytes().all(|byte| byte.is_ascii_digit()));
    place || source
}

/// the headline of a message that starts on the line after `error:`, with
/// what it announces: `Failed assertions: <the first one>`
fn spelled_out(lines: &[ErrorLine]) -> String {
    let mut message = lines
        .iter()
        .filter(|line| line.part == Part::Message)
        .map(|line| line.text.trim());
    let first = message.next().unwrap_or_default();
    match message.next().filter(|_| first.ends_with(':')) {
        Some(next) => format!("{first} {}", next.trim_start_matches("- ")),
        None => first.to_owned(),
    }
}

/// what the innermost error, `own` and the lines `after` it, says of a build
fn fault(own: &str, after: &[&str]) -> Fault {
    let reason = || {
        after
            .iter()
            .find_map(|line| line.trim().strip_prefix("Reason:"))
            .map(|reason| reason.trim().trim_end_matches('.'))
    };

    if let Some((drv, _)) = own.strip_prefix("Cannot build '").and_then(split_quote) {
        let reason = reason().unwrap_or_default();
        return match dependencies(reason) {
            true => Fault::Blocked(vec![drv.to_owned()]),
            false => Fault::Build(BuildFault::new(drv, reason)),
        };
    }
    if let Some((drv, rest)) = own.strip_prefix("builder for '").and_then(split_quote) {
        return Fault::Build(BuildFault::new(drv, &format!("builder {}", rest.trim())));
    }
    if let Some((_, rest)) = own.split_once(" dependencies of derivation '")
        && let Some((drv, _)) = split_quote(rest)
    {
        return Fault::Blocked(vec![drv.to_owned()]);
    }
    if let Some(rest) = own.strip_prefix("build of '") {
        let drvs = rest
            .split('\'')
            .filter(|drv| drv.starts_with("/nix/store/"))
            .map(str::to_owned);
        return Fault::Blocked(drvs.collect());
    }
    if let Some((drv, _)) = own
        .strip_prefix("hash mismatch in fixed-output derivation '")
        .and_then(split_quote)
    {
        return Fault::Build(BuildFault::new(drv, "its hash is not the one specified"));
    }
    if let Some((what, rest)) = own.split_once("' timed out after ")
        && let Some((_, drv)) = what.split_once('\'')
    {
        return Fault::Build(BuildFault::new(drv, &format!("timed out after {rest}")));
    }
    Fault::Other
}

fn split_quote(text: &str) -> Option<(&str, &str)> {
    text.split_once('\'')
}

/// `1 dependency failed`, `3 dependencies failed`
fn dependencies(reason: &str) -> bool {
    reason.split_once(' ').is_some_and(|(count, rest)| {
        count.bytes().all(|byte| byte.is_ascii_digit())
            && matches!(rest, "dependency failed" | "dependencies failed")
    })
}

impl BuildFault {
    fn new(drv: &str, reason: &str) -> Self {
        let reason = reason.trim_end_matches([';', '.', ':']);
        let exit_code = reason
            .strip_prefix("builder failed with exit code ")
            .and_then(|code| code.parse().ok());
        Self {
            drv: drv.to_owned(),
            exit_code,
            reason: (exit_code.is_none() && !reason.is_empty()).then(|| reason.to_owned()),
        }
    }
}

/// `/nix/store/<hash>-hello-2.12.drv` is `hello-2.12`
pub fn drv_name(path: &str) -> &str {
    let file = path.rsplit('/').next().unwrap_or(path);
    let file = file.split_once('^').map_or(file, |(file, _)| file);
    let file = file.strip_suffix(".drv").unwrap_or(file);
    match path.starts_with("/nix/store/") {
        true => file.split_once('-').map_or(file, |(_, name)| name),
        false => file,
    }
}

/// how much a line reads as the reason a program failed, from the least
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum Telling {
    Nothing,
    /// what follows from a failure: `make: *** [all] Error 2`
    Aftermath,
    /// something did not go well: `could not find libfoo`
    Complaint,
    /// `error: …`
    Error,
}

impl Telling {
    /// longer lines are read this far
    const READ: usize = 512;

    pub fn of(line: &str) -> Self {
        let line = line[..line.floor_char_boundary(Self::READ)].to_ascii_lowercase();
        let has = |words: &[&str]| words.iter().any(|word| line.contains(word));

        if has(&[
            "make: ***",
            "]: ***",
            "build stopped",
            "could not compile",
            "returned 1 exit status",
            "returned non-zero exit status",
            "aborting due to",
            "to rerun pass",
            "for more information",
        ]) {
            return Self::Aftermath;
        }
        if has(&[
            "error:",
            "error[",
            "fatal:",
            "exception:",
            "panicked at",
            "undefined reference",
            "no such file or directory",
            "no space left on device",
            "command not found",
            "out of memory",
        ]) {
            return Self::Error;
        }
        let missing = line.starts_with("no ") && has(&["found"]);
        let counted = has(&["0 failed", "failed: 0", "failed=0", "0 failures"]);
        if missing
            || !counted
                && has(&[
                    "failed",
                    "failure",
                    "not found",
                    "cannot ",
                    "can't ",
                    "could not ",
                    "unable to ",
                    "denied",
                    "mismatch",
                    "missing ",
                    "is required",
                ])
        {
            return Self::Complaint;
        }
        Self::Nothing
    }
}
