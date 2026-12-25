//! how hard the machine works, asked of the kernel alone: every number comes
//! from memory it already keeps, so a reading starts no process and wakes no
//! disk

#[cfg(any(target_os = "linux", test))]
mod linux;
#[cfg(target_os = "macos")]
mod macos;

#[cfg(test)]
mod test;

use std::{
    sync::Arc,
    thread::sleep,
    time::{Duration, Instant},
};

use eyre::{Result, WrapErr};
use tokio::{sync::Mutex, task::spawn_blocking, time::timeout};

use crate::common::model::{Timestamp, Vitals};
#[cfg(target_os = "linux")]
use linux as kernel;
#[cfg(target_os = "macos")]
use macos as kernel;

/// reads the machine's vitals, keeping the last reading's processor time to
/// tell the next one's share from. clones share it.
#[derive(Clone, Debug, Default)]
pub struct Meter {
    last: Arc<Mutex<Option<Reading>>>,
}

#[derive(Clone, Debug)]
struct Reading {
    ticks: Ticks,
    taken: Instant,
    vitals: Vitals,
}

impl Meter {
    /// a reading this young answers again, so any number of clients cost one
    /// reading a second, and none gets a share of too few ticks to mean much
    const FRESH: Duration = Duration::from_secs(1);
    /// past this age the last reading says nothing of how busy the machine is
    /// at the moment, and a short sample takes its place
    const STALE: Duration = Duration::from_secs(60);
    const SAMPLE: Duration = Duration::from_millis(250);
    /// macOS repeats its last answer to processes that ask too often between
    /// them, so a sample may need more than one try to see time pass
    const SAMPLES: usize = 4;
    /// a store on a dead network file system never answers
    const DEADLINE: Duration = Duration::from_secs(5);

    pub async fn read(&self) -> Result<Vitals> {
        let reading = async {
            // the thread keeps the lock until it is done, even once nobody
            // waits for it, so a kernel that hangs holds one thread, not one
            // for each time someone asked
            let mut last = self.last.clone().lock_owned().await;
            if let Some(last) = &*last
                && last.taken.elapsed() < Self::FRESH
            {
                return Ok(last.vitals.clone());
            }

            spawn_blocking(move || {
                let reading = Self::take(last.as_ref())?;
                let vitals = reading.vitals.clone();
                *last = Some(reading);
                Ok(vitals)
            })
            .await?
        };

        timeout(Self::DEADLINE, reading)
            .await
            .wrap_err("the machine did not say how it is doing in time")?
    }

    fn take(last: Option<&Reading>) -> Result<Reading> {
        let before = last
            .filter(|last| last.taken.elapsed() < Self::STALE)
            .map(|last| last.ticks);
        let (ticks, cpu) = match before {
            Some(before) => {
                let ticks = kernel::ticks()?;
                (ticks, ticks.busy_since(before).unwrap_or_default())
            }
            None => Self::sample()?,
        };

        let memory = kernel::memory()?;
        let disk = kernel::disk("/nix/store")?;
        Ok(Reading {
            ticks,
            taken: Instant::now(),
            vitals: Vitals {
                at: Timestamp::now(),
                cpu,
                cores: kernel::cores()?,
                memory_used: memory.used,
                memory_total: memory.total,
                disk_used: disk.used,
                disk_total: disk.total,
                booted_at: kernel::booted_at()?,
            },
        })
    }

    fn sample() -> Result<(Ticks, f32)> {
        let before = kernel::ticks()?;
        for _ in 0..Self::SAMPLES {
            sleep(Self::SAMPLE);
            let ticks = kernel::ticks()?;
            if let Some(cpu) = ticks.busy_since(before) {
                return Ok((ticks, cpu));
            }
        }
        Ok((before, 0.0))
    }
}

/// time all cores together spent since boot, in the kernel's ticks. macOS
/// counts in 32 bits, which wrap within weeks, so only the difference of two
/// readings means anything.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Ticks {
    busy: u32,
    total: u32,
}

impl Ticks {
    /// the share of the time since `before` that was busy, or `None` if none
    /// passed
    fn busy_since(self, before: Self) -> Option<f32> {
        // linux's time waiting for a disk can go back a little
        let since = |later: u32, earlier: u32| later.wrapping_sub(earlier).cast_signed().max(0);

        let total = since(self.total, before.total);
        let busy = since(self.busy, before.busy);
        (total > 0).then(|| (busy as f32 / total as f32).min(1.0))
    }
}

/// bytes in use, out of all there are
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Space {
    used: u64,
    total: u64,
}
