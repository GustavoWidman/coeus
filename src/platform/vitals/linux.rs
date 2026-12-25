//! linux's own accounts, `/proc/stat` and `/proc/meminfo`

#[cfg(target_os = "linux")]
use std::fs::read_to_string;

use eyre::{Result, eyre};

use super::{Space, Ticks};
use crate::common::model::Timestamp;

#[cfg(target_os = "linux")]
pub(super) fn ticks() -> Result<Ticks> {
    parse_ticks(&read_to_string("/proc/stat")?)
}

#[cfg(target_os = "linux")]
pub(super) fn cores() -> Result<u16> {
    Ok(parse_cores(&read_to_string("/proc/stat")?))
}

#[cfg(target_os = "linux")]
pub(super) fn booted_at() -> Result<Timestamp> {
    parse_booted_at(&read_to_string("/proc/stat")?)
}

#[cfg(target_os = "linux")]
pub(super) fn memory() -> Result<Space> {
    parse_memory(&read_to_string("/proc/meminfo")?)
}

/// what `df` calls used, blocks reserved for root left out
#[cfg(target_os = "linux")]
pub(super) fn disk(path: &str) -> Result<Space> {
    let disk = rustix::fs::statvfs(path)?;
    Ok(Space {
        used: disk.f_blocks.saturating_sub(disk.f_bfree) * disk.f_frsize,
        total: disk.f_blocks * disk.f_frsize,
    })
}

/// the first line of `/proc/stat`: user, nice, system, idle, iowait, irq,
/// softirq and steal. the guest times after them are part of user and nice.
pub(super) fn parse_ticks(stat: &str) -> Result<Ticks> {
    let times: Vec<u64> = stat
        .lines()
        .find_map(|line| line.strip_prefix("cpu "))
        .ok_or_else(|| eyre!("/proc/stat has no line for all processors"))?
        .split_ascii_whitespace()
        .take(8)
        .map(str::parse)
        .collect::<Result<_, _>>()?;
    let [_, _, _, idle, ..] = times[..] else {
        return Err(eyre!("/proc/stat has too few times: {times:?}"));
    };
    // a core that waits for a disk is free to run something else
    let idle = idle + times.get(4).copied().unwrap_or_default();
    let total: u64 = times.iter().sum();

    // the low bits are all a difference between two readings needs
    Ok(Ticks {
        busy: total.saturating_sub(idle) as u32,
        total: total as u32,
    })
}

/// processors online, each of which has a `cpuN` line
pub(super) fn parse_cores(stat: &str) -> u16 {
    let cores = stat
        .lines()
        .filter_map(|line| line.strip_prefix("cpu"))
        .filter(|rest| rest.starts_with(|first: char| first.is_ascii_digit()))
        .count();
    cores.try_into().unwrap_or(u16::MAX)
}

pub(super) fn parse_booted_at(stat: &str) -> Result<Timestamp> {
    let seconds: i64 = stat
        .lines()
        .find_map(|line| line.strip_prefix("btime "))
        .ok_or_else(|| eyre!("/proc/stat does not say when the machine booted"))?
        .trim()
        .parse()?;
    Ok(Timestamp(seconds * 1000))
}

pub(super) fn parse_memory(meminfo: &str) -> Result<Space> {
    let bytes = |name: &str| -> Result<u64> {
        let kibibytes: u64 = meminfo
            .lines()
            .find_map(|line| line.strip_prefix(name)?.strip_prefix(':'))
            .and_then(|value| value.trim().strip_suffix(" kB"))
            .ok_or_else(|| eyre!("/proc/meminfo has no {name}"))?
            .parse()?;
        Ok(kibibytes * 1024)
    };

    let total = bytes("MemTotal")?;
    Ok(Space {
        used: total.saturating_sub(bytes("MemAvailable")?),
        total,
    })
}
