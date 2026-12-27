use std::{
    fs,
    io::ErrorKind,
    path::{Path, PathBuf},
    time::Duration,
};

use eyre::{Result, WrapErr};
use log::warn;

use crate::{
    common::model::{Freeze, FreezeId, FreezeReport, Origin, Timestamp},
    utils::{
        json::{optional, read_json, write_json},
        text::clip,
    },
};

/// the one freeze a machine can be under, and the file that carries it over
/// restarts. every change is on disk before it counts, and a freeze past its
/// deadline is over whether or not [Freezer::expire] cleared it yet.
pub(super) struct Freezer {
    path: PathBuf,
    freeze: Option<Freeze>,
}

impl Freezer {
    /// the most bytes of a reason a machine keeps
    const REASON: usize = 200;

    /// the freeze left in `state_dir`; one that cannot be read is none
    pub fn load(state_dir: &Path) -> Self {
        let path = state_dir.join("freeze.json");
        let freeze = optional(read_json(&path)).unwrap_or_else(|error| {
            warn!("ignoring unreadable {}: {error}", path.display());
            None
        });
        Self { path, freeze }
    }

    /// the freeze in place at `now`
    pub fn current(&self, now: Timestamp) -> Option<&Freeze> {
        self.freeze.as_ref().filter(|freeze| now < freeze.until)
    }

    /// freezes the machine unless someone else's freeze is in place. the same
    /// freeze again changes nothing, so a request can be repeated.
    pub fn place(
        &mut self,
        id: FreezeId,
        by: Origin,
        reason: Option<String>,
        lasts: Duration,
        now: Timestamp,
    ) -> Result<FreezeReport> {
        if let Some(freeze) = self.current(now) {
            return Ok(match freeze.id == id {
                true => FreezeReport::Frozen(freeze.clone()),
                false => FreezeReport::Taken(freeze.clone()),
            });
        }

        self.put(Freeze {
            id,
            by,
            reason: reason.as_deref().and_then(one_line),
            since: now,
            until: now.after(lasts),
        })
    }

    /// has the freeze in place, if it is `id` or any will do, last at least
    /// `lasts` from `now`. it never ends sooner than it would have.
    pub fn extend(
        &mut self,
        id: Option<FreezeId>,
        lasts: Duration,
        now: Timestamp,
    ) -> Result<FreezeReport> {
        match self.matching(id, now).cloned() {
            Some(freeze) => self.put(Freeze {
                until: freeze.until.max(now.after(lasts)),
                ..freeze
            }),
            None => Ok(FreezeReport::Gone),
        }
    }

    /// ends the freeze in place, if it is `id` or any will do
    pub fn lift(&mut self, id: Option<FreezeId>, now: Timestamp) -> Result<Option<Freeze>> {
        if self.matching(id, now).is_none() {
            return Ok(None);
        }
        self.remove()?;
        Ok(self.freeze.take())
    }

    /// forgets a freeze whose deadline passed, returning it once
    pub fn expire(&mut self, now: Timestamp) -> Option<Freeze> {
        let over = self.freeze.take_if(|freeze| now >= freeze.until)?;
        if let Err(error) = self.remove() {
            warn!("{error:#}");
        }
        Some(over)
    }

    fn matching(&self, id: Option<FreezeId>, now: Timestamp) -> Option<&Freeze> {
        self.current(now)
            .filter(|freeze| id.is_none_or(|id| freeze.id == id))
    }

    fn put(&mut self, freeze: Freeze) -> Result<FreezeReport> {
        write_json(&self.path, &freeze)
            .wrap_err_with(|| format!("cannot write {}", self.path.display()))?;
        self.freeze = Some(freeze.clone());
        Ok(FreezeReport::Frozen(freeze))
    }

    fn remove(&self) -> Result<()> {
        match fs::remove_file(&self.path) {
            Err(error) if error.kind() != ErrorKind::NotFound => {
                Err(error).wrap_err_with(|| format!("cannot remove {}", self.path.display()))
            }
            _ => Ok(()),
        }
    }
}

/// a reason as one line that fits every view, or `None` when it says nothing
fn one_line(reason: &str) -> Option<String> {
    let mut line = reason.split_whitespace().collect::<Vec<_>>().join(" ");
    clip(&mut line, Freezer::REASON);
    (!line.is_empty()).then_some(line)
}
