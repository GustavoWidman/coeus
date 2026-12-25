use std::time::Instant;

use super::{
    Meter, Space, Ticks,
    linux::{parse_booted_at, parse_cores, parse_memory, parse_ticks},
};
use crate::common::model::Timestamp;

const STAT: &str = "\
cpu  10132153 290696 3084719 46828483 16683 0 25195 0 175628 0
cpu0 1393280 32966 572056 13343292 6130 0 17875 0 23933 0
cpu1 1335498 35124 540276 13441210 3340 0 3142 0 51203 0
cpu10 1401200 31810 498211 13402207 2904 0 1822 0 50211 0
intr 1462898 0 9 0 0 0 0 3 0 1 0 0 0 0 0 0
ctxt 115315180
btime 1794239981
processes 86031
procs_running 6
procs_blocked 2
softirq 5057579 250191 1481983 1647 211099 186066 0 1783454 622196 12499 508444
";

const MEMINFO: &str = "\
MemTotal:       16384256 kB
MemFree:         1024128 kB
MemAvailable:    9216512 kB
Buffers:          204800 kB
Cached:          7340032 kB
SwapCached:            0 kB
HugePages_Total:       0
Hugepagesize:       2048 kB
";

#[test]
fn reads_linuxs_accounts() {
    let total = 10132153 + 290696 + 3084719 + 46828483 + 16683 + 25195;
    assert_eq!(
        parse_ticks(STAT).unwrap(),
        Ticks {
            busy: total - 46828483 - 16683,
            total,
        },
        "guests run within user time and a wait for a disk is idle"
    );
    assert_eq!(parse_cores(STAT), 3);
    assert_eq!(parse_booted_at(STAT).unwrap(), Timestamp(1_794_239_981_000));
    assert_eq!(
        parse_memory(MEMINFO).unwrap(),
        Space {
            used: (16384256 - 9216512) * 1024,
            total: 16384256 * 1024,
        }
    );
}

#[test]
fn accounts_that_lack_a_number_are_errors() {
    assert!(parse_ticks("").is_err());
    assert!(parse_ticks("cpu  1 2 3\n").is_err());
    assert!(parse_ticks("cpu  1 2 3 many\n").is_err());
    assert!(parse_booted_at("cpu  1 2 3 4\n").is_err());
    assert!(parse_memory("MemTotal:       16384256 kB\n").is_err());
}

#[test]
fn the_busy_share_is_of_the_time_between_two_readings() {
    let ticks = |busy, total| Ticks { busy, total };

    let before = ticks(1000, 4000);
    assert_eq!(ticks(1100, 4400).busy_since(before), Some(0.25));
    assert_eq!(before.busy_since(before), None);
    // the time waiting for a disk went back
    assert_eq!(ticks(1000, 3999).busy_since(before), None);
    assert_eq!(ticks(1010, 4005).busy_since(before), Some(1.0));
    // the counters wrapped
    let before = ticks(u32::MAX - 9, u32::MAX - 19);
    assert_eq!(ticks(40, 80).busy_since(before), Some(0.5));
}

#[tokio::test]
async fn reads_this_machine() {
    let meter = Meter::default();
    let vitals = meter.read().await.unwrap();

    assert!((0.0..=1.0).contains(&vitals.cpu), "{vitals:?}");
    let cores = std::thread::available_parallelism().unwrap().get();
    assert!(usize::from(vitals.cores) >= cores, "{vitals:?}");
    assert!(0 < vitals.memory_used && vitals.memory_used < vitals.memory_total);
    assert!(0 < vitals.disk_used && vitals.disk_used <= vitals.disk_total);
    assert!(vitals.booted_at < vitals.at, "{vitals:?}");

    let started = Instant::now();
    let again = meter.clone().read().await.unwrap();
    if started.elapsed().as_millis() < 100 {
        assert_eq!(again, vitals, "a reading is shared while it is fresh");
    }
}
