//! what the simulated machines read of themselves: numbers that drift with
//! the clock, the same whenever a moment is reached

use std::f64::consts::TAU;

use super::{rng::Rng, story::MACHINES};
use crate::{common::model::Timestamp, web::view::VitalsView};

/// how often a machine reads its vitals, in milliseconds
pub const EVERY: i64 = 5_000;
const GIB: f64 = 1_073_741_824.0;

/// a machine's cores, memory and disk in GiB, and how much of each it uses
/// at rest
struct Body {
    cores: u16,
    cpu: f64,
    memory: (f64, f64),
    disk: (f64, f64),
}

const BODIES: [Body; 6] = [
    body(16, 0.09, (41.0, 64.0), (612.0, 926.0)),
    body(32, 0.05, (18.5, 62.7), (1_104.0, 1_832.0)),
    body(16, 0.14, (21.8, 31.2), (742.0, 915.0)),
    body(10, 0.11, (15.6, 24.0), (301.0, 460.0)),
    body(4, 0.06, (3.9, 23.4), (38.0, 96.7)),
    body(4, 0.04, (3.1, 23.4), (31.0, 96.7)),
];

const fn body(cores: u16, cpu: f64, memory: (f64, f64), disk: (f64, f64)) -> Body {
    Body {
        cores,
        cpu,
        memory,
        disk,
    }
}

/// `host`'s vitals `at` milliseconds after the timeline started at `base`. a
/// machine that builds is `busy`, and `booted_at` counts like `at`
pub fn read(host: usize, base: i64, at: i64, booted_at: i64, busy: bool) -> VitalsView {
    let body = &BODIES[host];
    let minutes = at as f64 / 60_000.0;
    // slow waves of lengths that never line up, and a little noise
    let wave = |minutes_long: f64| (minutes / minutes_long * TAU + host as f64).sin();
    let mut noise = Rng::of(&format!("{} vitals {at}", MACHINES[host].name));
    let noise = noise.within(-1.0, 1.0);

    let rest = body.cpu * (1.0 + 0.35 * wave(3.7) + 0.2 * wave(1.3) + 0.12 * noise);
    let cpu = match busy {
        true => 0.86 + 0.07 * wave(1.1) + 0.03 * noise,
        false => rest,
    };
    let (memory, memory_total) = body.memory;
    let building = if busy { 0.14 * memory_total } else { 0.0 };
    let memory = memory * (1.0 + 0.03 * wave(7.9) + 0.004 * noise) + building;
    let (disk, disk_total) = body.disk;
    let disk = disk + 0.004 * minutes + 0.03 * wave(11.3);

    let bytes = |gib: f64| (gib * GIB) as u64;
    VitalsView {
        host: MACHINES[host].name.parse().expect("a hostname"),
        at: Timestamp(base + at),
        cpu: ((cpu * 1_000.0).round() / 1_000.0) as f32,
        cores: body.cores,
        memory_used: bytes(memory.min(memory_total * 0.96)),
        memory_total: bytes(memory_total),
        disk_used: bytes(disk),
        disk_total: bytes(disk_total),
        booted_at: Timestamp(base + booted_at),
    }
}
