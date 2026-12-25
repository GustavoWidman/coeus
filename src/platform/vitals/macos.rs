//! the mach host's statistics and sysctl

use std::{ffi::CStr, io, mem, sync::LazyLock};

use eyre::{Result, WrapErr, eyre};

use super::{Space, Ticks};
use crate::common::model::Timestamp;

/// the port that stands for this machine. each call for it takes another
/// reference that nothing gives back, so it is asked for once.
#[allow(deprecated, reason = "the one call the mach2 crate would add")]
static HOST: LazyLock<libc::mach_port_t> = LazyLock::new(|| {
    // SAFETY: takes nothing and always answers
    unsafe { libc::mach_host_self() }
});

pub(super) fn ticks() -> Result<Ticks> {
    // SAFETY: four counters, for which every bit pattern is valid
    let load: libc::host_cpu_load_info = unsafe { statistics(libc::HOST_CPU_LOAD_INFO)? };
    let sum = load
        .cpu_ticks
        .iter()
        .fold(0_u32, |sum, ticks| sum.wrapping_add(*ticks));

    Ok(Ticks {
        busy: sum.wrapping_sub(load.cpu_ticks[libc::CPU_STATE_IDLE as usize]),
        total: sum,
    })
}

pub(super) fn cores() -> Result<u16> {
    // SAFETY: the kernel keeps an int under this name
    let cores: libc::c_int = unsafe { sysctl(c"hw.logicalcpu")? };
    Ok(cores.try_into()?)
}

/// what Activity Monitor calls used: the memory of apps, what is wired down
/// and what the compressor holds. files cached in memory are not in it.
pub(super) fn memory() -> Result<Space> {
    // SAFETY: counters alone, for which every bit pattern is valid
    let pages: libc::vm_statistics64 = unsafe { statistics(libc::HOST_VM_INFO64)? };
    let app = pages
        .internal_page_count
        .saturating_sub(pages.purgeable_count);
    let used =
        u64::from(app) + u64::from(pages.wire_count) + u64::from(pages.compressor_page_count);

    // SAFETY: the kernel keeps 64 bits under both names
    let (page, total): (u64, u64) = unsafe { (sysctl(c"hw.pagesize")?, sysctl(c"hw.memsize")?) };
    Ok(Space {
        used: used * page,
        total,
    })
}

/// the APFS container's space: a volume has no size of its own, and its free
/// blocks are the container's. `statvfs` would count blocks in 32 bits.
pub(super) fn disk(path: &str) -> Result<Space> {
    let disk = rustix::fs::statfs(path)?;
    let block = u64::from(disk.f_bsize);
    Ok(Space {
        used: disk.f_blocks.saturating_sub(disk.f_bfree) * block,
        total: disk.f_blocks * block,
    })
}

pub(super) fn booted_at() -> Result<Timestamp> {
    // SAFETY: the kernel keeps a timeval under this name
    let booted: libc::timeval = unsafe { sysctl(c"kern.boottime")? };
    Ok(Timestamp(
        booted.tv_sec * 1000 + i64::from(booted.tv_usec) / 1000,
    ))
}

/// one flavor of the host's statistics, zero where an older kernel knows less
/// of it than `T` has room for
///
/// # Safety
///
/// `T` is the plain struct of integers the kernel fills for `flavor`
unsafe fn statistics<T>(flavor: libc::host_flavor_t) -> Result<T> {
    // SAFETY: the caller promises that zeroes are a `T`
    let mut answer: T = unsafe { mem::zeroed() };
    let mut count = (size_of::<T>() / size_of::<libc::integer_t>()) as libc::mach_msg_type_number_t;

    // SAFETY: the kernel writes at most `count` integers, all within `answer`
    let status =
        unsafe { libc::host_statistics64(*HOST, flavor, (&raw mut answer).cast(), &raw mut count) };
    match status {
        libc::KERN_SUCCESS => Ok(answer),
        status => Err(eyre!("host_statistics64 failed with {status}")),
    }
}

/// the value the kernel keeps under `name`
///
/// # Safety
///
/// `T` is the plain type of integers the kernel keeps there
unsafe fn sysctl<T>(name: &CStr) -> Result<T> {
    // SAFETY: the caller promises that zeroes are a `T`
    let mut value: T = unsafe { mem::zeroed() };
    let mut size = size_of::<T>();

    // SAFETY: the kernel writes at most `size` bytes, all within `value`
    let status = unsafe {
        libc::sysctlbyname(
            name.as_ptr(),
            (&raw mut value).cast(),
            &raw mut size,
            std::ptr::null_mut(),
            0,
        )
    };
    if status != 0 {
        return Err(io::Error::last_os_error())
            .wrap_err_with(|| format!("cannot read {}", name.to_string_lossy()));
    }
    match size == size_of::<T>() {
        true => Ok(value),
        false => Err(eyre!("{} has {size} bytes", name.to_string_lossy())),
    }
}
