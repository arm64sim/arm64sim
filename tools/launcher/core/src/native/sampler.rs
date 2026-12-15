//! arm64sim: the profiler `x86sim profile` reads on an arm64 host. libarm64jit samples from inside each process on
//! x86-64 (linux/arm64jit/prof.cpp); natively the code runs as a Linux process, so the samples come from perf events
//! on each of its threads, from outside: the task clock every `period_us` of a thread's CPU time, user code only, with
//! the user call chain the kernel walks along the frame pointers (Apple's arm64 code always keeps them) and the link
//! register (a leaf function that has not saved it yet). Written in prof.cpp's raw text format (profile.rs
//! `parse_raw`), so profile.rs reads, symbolicates and converts it as it does libarm64jit's:
//!
//!   X86SIMPROF 1 / P <pid> <executable> / M perf <period_us> / U <udid>
//!   S <ns> <tid> 0 -1 <pc> <lr> <return addresses...>   (ip 0, thunk -1: the leaf is the program's own code, at pc)
//!   T <tid> <name> / I <mach header> <path> / E <samples> <lost>
//!
//! pid and tids are Darling's (the process's own); the images are Darling's dyld's list (super::images). The file is
//! `<raw>.part` until it is complete, then renamed to `<raw>` (profile.rs waits for that). It ends on SIGTERM (profile
//! stop), after `max_s`, when the process ends, or at 512 MB.

use super::{images, main_image, thread_name, threads, Target};
use anyhow::{bail, Context, Result};
use std::collections::{BTreeMap, HashMap};
use std::io::Write;
use std::os::fd::{AsRawFd, FromRawFd, OwnedFd};
use std::path::Path;
use std::time::{Duration, Instant};

/// struct perf_event_attr (PERF_ATTR_SIZE_VER5)
#[repr(C)]
#[derive(Default)]
struct Attr {
    type_: u32,
    size: u32,
    config: u64,
    sample_period: u64,
    sample_type: u64,
    read_format: u64,
    flags: u64,
    wakeup_events: u32,
    bp_type: u32,
    config1: u64,
    config2: u64,
    branch_sample_type: u64,
    sample_regs_user: u64,
    sample_stack_user: u32,
    clockid: i32,
    sample_regs_intr: u64,
    aux_watermark: u32,
    sample_max_stack: u16,
    reserved: u16,
}

const PERF_TYPE_SOFTWARE: u32 = 1;
const PERF_COUNT_SW_TASK_CLOCK: u64 = 1;
const SAMPLE_IP: u64 = 1;
const SAMPLE_TID: u64 = 1 << 1;
const SAMPLE_TIME: u64 = 1 << 2;
const SAMPLE_CALLCHAIN: u64 = 1 << 5;
const SAMPLE_REGS_USER: u64 = 1 << 12;
const EXCLUDE_KERNEL: u64 = 1 << 5;
const EXCLUDE_HV: u64 = 1 << 6;
const EXCLUDE_CALLCHAIN_KERNEL: u64 = 1 << 21;
const USE_CLOCKID: u64 = 1 << 25;
const REG_LR: u64 = 1 << 30;
const RECORD_LOST: u32 = 2;
const RECORD_SAMPLE: u32 = 9;
const DATA_BYTES: usize = 64 * 1024;

/// One thread's event and its ring
struct Ring {
    _fd: OwnedFd,
    base: *mut u8,
    len: usize,
    page: usize,
}

impl Drop for Ring {
    fn drop(&mut self) {
        unsafe { libc::munmap(self.base as *mut libc::c_void, self.len) };
    }
}

fn page_size() -> usize {
    unsafe { libc::sysconf(libc::_SC_PAGESIZE) as usize }
}

fn open(tid: i32, period_us: u32) -> std::io::Result<Ring> {
    let attr = Attr {
        type_: PERF_TYPE_SOFTWARE,
        size: std::mem::size_of::<Attr>() as u32,
        config: PERF_COUNT_SW_TASK_CLOCK,
        sample_period: period_us as u64 * 1000,
        sample_type: SAMPLE_IP | SAMPLE_TID | SAMPLE_TIME | SAMPLE_CALLCHAIN | SAMPLE_REGS_USER,
        flags: EXCLUDE_KERNEL | EXCLUDE_HV | EXCLUDE_CALLCHAIN_KERNEL | USE_CLOCKID,
        sample_regs_user: REG_LR,
        clockid: libc::CLOCK_MONOTONIC,
        sample_max_stack: 127,
        ..Default::default()
    };
    let fd = unsafe { libc::syscall(libc::SYS_perf_event_open, &attr as *const Attr, tid, -1, -1, 8 /* PERF_FLAG_FD_CLOEXEC */) };
    if fd < 0 {
        return Err(std::io::Error::last_os_error());
    }
    let fd = unsafe { OwnedFd::from_raw_fd(fd as i32) };
    let page = page_size();
    let len = page + DATA_BYTES.max(page);
    let base = unsafe { libc::mmap(std::ptr::null_mut(), len, libc::PROT_READ | libc::PROT_WRITE, libc::MAP_SHARED, fd.as_raw_fd(), 0) };
    if base == libc::MAP_FAILED {
        return Err(std::io::Error::last_os_error());
    }
    Ok(Ring { _fd: fd, base: base as *mut u8, len, page })
}

/// One sample: (time ns, Linux tid, call chain from the leaf, lr)
type Sample = (u64, u32, Vec<u64>, u64);

impl Ring {
    /// The records written since the last read: samples, and the count of lost ones
    fn drain(&self, out: &mut Vec<Sample>, lost: &mut u64) {
        let data = unsafe { self.base.add(self.page) };
        let size = (self.len - self.page) as u64;
        let head_p = unsafe { self.base.add(1024) as *const u64 };
        let tail_p = unsafe { self.base.add(1032) as *mut u64 };
        let head = unsafe { std::ptr::read_volatile(head_p) };
        std::sync::atomic::fence(std::sync::atomic::Ordering::Acquire);
        let mut tail = unsafe { std::ptr::read_volatile(tail_p) };
        let byte = |off: u64| unsafe { *data.add((off % size) as usize) };
        let read = |off: u64, n: usize| -> Vec<u8> { (0..n as u64).map(|i| byte(off + i)).collect() };
        while tail + 8 <= head {
            let h = read(tail, 8);
            let ty = u32::from_le_bytes(h[0..4].try_into().unwrap());
            let len = u16::from_le_bytes(h[6..8].try_into().unwrap()) as u64;
            if len < 8 || tail + len > head {
                break;
            }
            let r = read(tail + 8, (len - 8) as usize);
            let q = |i: usize| r.get(i..i + 8).map_or(0, |b| u64::from_le_bytes(b.try_into().unwrap()));
            match ty {
                RECORD_SAMPLE => {
                    // ip, pid/tid, time, callchain (nr, ips), regs_user (abi, lr)
                    let tid = r.get(12..16).map_or(0, |b| u32::from_le_bytes(b.try_into().unwrap()));
                    let time = q(16);
                    let nr = q(24) as usize;
                    let chain: Vec<u64> = (0..nr.min(512)).map(|i| q(32 + 8 * i)).filter(|&a| a < 0xffff_ffff_ffff_f001).collect();
                    let off = 32 + 8 * nr;
                    let lr = if q(off) != 0 { q(off + 8) } else { 0 };
                    let chain = if chain.is_empty() { vec![q(0)] } else { chain };
                    out.push((time, tid, chain, lr));
                }
                RECORD_LOST => *lost += q(8),
                _ => {}
            }
            tail += len;
        }
        std::sync::atomic::fence(std::sync::atomic::Ordering::Release);
        unsafe { std::ptr::write_volatile(tail_p, tail) };
    }
}

/// SIGTERM / SIGINT as an fd (profile stop sends SIGTERM)
fn term_fd() -> Result<OwnedFd> {
    unsafe {
        let mut set: libc::sigset_t = std::mem::zeroed();
        libc::sigemptyset(&mut set);
        libc::sigaddset(&mut set, libc::SIGTERM);
        libc::sigaddset(&mut set, libc::SIGINT);
        libc::sigprocmask(libc::SIG_BLOCK, &set, std::ptr::null_mut());
        let fd = libc::signalfd(-1, &set, libc::SFD_CLOEXEC | libc::SFD_NONBLOCK);
        if fd < 0 {
            bail!("signalfd: {}", std::io::Error::last_os_error());
        }
        Ok(OwnedFd::from_raw_fd(fd))
    }
}

/// `x86sim ctl sampler PID RAW PERIOD_US MAX_S UDID`: samples the process into RAW (profile.rs starts it)
pub fn run(pid: i32, raw: &Path, period_us: u32, max_s: u32, udid: &str) -> Result<()> {
    let period_us = period_us.max(100);
    let t = Target::open(pid).with_context(|| format!("process {pid}"))?;
    let nspid = crate::simctl::nspid(pid as u32).map_or(pid, |n| n as i32);
    let dyld = super::dyld(pid);
    let exe = dyld.as_ref().and_then(|d| main_image(&t, &images(&t, d.all_image_infos)).map(|i| i.path.clone())).unwrap_or_else(|| "?".into());
    let term = term_fd()?;
    let pidfd = crate::boot::proc::pidfd(pid as u32)?;
    let end = Instant::now() + Duration::from_secs(max_s.max(1) as u64);
    let mut rings: HashMap<i32, Ring> = HashMap::new();
    let mut ns_of: HashMap<u32, i32> = HashMap::new();
    let mut names: BTreeMap<i32, String> = BTreeMap::new();
    let mut failed: HashMap<i32, std::io::Error> = HashMap::new();
    let (mut samples, mut lost, mut written) = (0u64, 0u64, 0u64);
    let mut batch = vec![];
    let mut f: Option<std::io::BufWriter<std::fs::File>> = None;
    let part = std::path::PathBuf::from(format!("{}.part", raw.display()));
    loop {
        for (tid, ns) in threads(pid) {
            if rings.contains_key(&tid) || failed.contains_key(&tid) {
                continue;
            }
            ns_of.insert(tid as u32, ns);
            names.entry(ns).or_insert_with(|| if ns == nspid { "main".into() } else { thread_name(pid, tid) });
            match open(tid, period_us) {
                Ok(r) => {
                    rings.insert(tid, r);
                }
                Err(e) => {
                    failed.insert(tid, e);
                }
            }
        }
        if rings.is_empty() && !failed.is_empty() {
            let e = failed.values().next().unwrap();
            let paranoid = std::fs::read_to_string("/proc/sys/kernel/perf_event_paranoid").unwrap_or_default();
            bail!("perf_event_open: {e} (kernel.perf_event_paranoid {}: profiling another process needs 2 or less)", paranoid.trim());
        }
        // the file once sampling runs: profile.rs takes it for started
        let f = match &mut f {
            Some(f) => f,
            None => {
                let mut w = std::io::BufWriter::new(std::fs::File::create(&part).with_context(|| format!("create {}", part.display()))?);
                writeln!(w, "X86SIMPROF 1\nP {nspid} {exe}\nM perf {period_us}\nU {}", if udid.is_empty() { "-" } else { udid })?;
                w.flush()?;
                f.insert(w)
            }
        };
        for r in rings.values() {
            r.drain(&mut batch, &mut lost);
        }
        for (time, tid, chain, lr) in batch.drain(..) {
            let ns = ns_of.get(&tid).copied().unwrap_or(tid as i32);
            let mut line = format!("S {time} {ns} 0 -1 {:x} {lr:x}", chain[0]);
            for a in &chain[1..] {
                line += &format!(" {a:x}");
            }
            line.push('\n');
            written += line.len() as u64;
            f.write_all(line.as_bytes())?;
            samples += 1;
        }
        let (stop, gone) = {
            let mut p = [libc::pollfd { fd: term.as_raw_fd(), events: libc::POLLIN, revents: 0 }, libc::pollfd { fd: pidfd.as_raw_fd(), events: libc::POLLIN, revents: 0 }];
            unsafe { libc::poll(p.as_mut_ptr(), 2, 20) };
            (p[0].revents != 0, p[1].revents != 0)
        };
        if stop || gone || Instant::now() > end || written > 512 << 20 {
            for r in rings.values() {
                r.drain(&mut batch, &mut lost);
            }
            for (time, tid, chain, lr) in batch.drain(..) {
                let ns = ns_of.get(&tid).copied().unwrap_or(tid as i32);
                let rest: String = chain[1..].iter().map(|a| format!(" {a:x}")).collect();
                writeln!(f, "S {time} {ns} 0 -1 {:x} {lr:x}{rest}", chain[0])?;
                samples += 1;
            }
            break;
        }
    }
    drop(rings);
    let Some(mut f) = f else { bail!("process {pid} ended before sampling started") };
    for (ns, name) in &names {
        writeln!(f, "T {ns} {}", if name.is_empty() { "-" } else { name })?;
    }
    if let Some(d) = &dyld {
        let imgs = images(&t, d.all_image_infos);
        let main = main_image(&t, &imgs).map(|m| m.header);
        for i in imgs.iter().filter(|i| Some(i.header) == main).chain(imgs.iter().filter(|i| Some(i.header) != main)) {
            writeln!(f, "I {:x} {}", i.header, i.path)?;
        }
    }
    writeln!(f, "E {samples} {lost}")?;
    f.into_inner().map_err(|e| e.into_error())?.sync_all()?;
    std::fs::rename(&part, raw)?;
    Ok(())
}
