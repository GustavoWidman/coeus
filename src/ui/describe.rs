use super::format;
use crate::common::model::{Failure, Freeze, Rejection, Timestamp};

/// the fix macOS asks for before coeus may manage users there
pub fn full_disk_access_fix(launcher: &str) -> String {
    format!("grant {launcher} in System Settings > Privacy & Security > Full Disk Access")
}

/// a rejection as a sentence
pub fn rejection(rejection: &Rejection) -> String {
    match rejection {
        Rejection::Unsupported { action, platform } => {
            format!("{action} is not available on {platform}")
        }
        Rejection::UnknownSnapshot => "the uploaded snapshot is no longer on the machine".into(),
        Rejection::UnknownGeneration(number) => format!("generation {number} does not exist"),
        Rejection::Restarting => {
            "the daemon is restarting into a newer version, retry in a moment".into()
        }
        Rejection::InvalidRef(git_ref) => format!("{git_ref:?} is not a branch or tag name"),
        Rejection::Frozen(freeze) => self::freeze(freeze, Timestamp::now()),
    }
}

/// `frozen for another 11h20m by r3dlust@altar: upstreamer benchmarks`
pub fn freeze(freeze: &Freeze, now: Timestamp) -> String {
    format!("frozen {}", freeze_term(freeze, now))
}

/// [freeze] without its first word, for after a label that says it
pub fn freeze_term(freeze: &Freeze, now: Timestamp) -> String {
    let left = format::duration(now.until(freeze.until));
    let reason = freeze
        .reason
        .as_ref()
        .map(|reason| format!(": {reason}"))
        .unwrap_or_default();
    format!("for another {left} by {}{reason}", freeze.by)
}

/// `in building: builder for 'foo.drv' failed`
pub fn failure(failure: &Failure) -> String {
    format!("in {}: {}", failure.phase, failure.message)
}
