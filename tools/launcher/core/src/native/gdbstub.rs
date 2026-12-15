//! arm64sim: the debug stub `x86sim debug` connects lldb to on an arm64 host. It speaks gdb-remote in debugserver's
//! dialect on debug.rs's socket and gives the answers libarm64jit's stub gives on x86-64 (linux/arm64jit/gdbstub.cpp:
//! the same packets, registers, stop replies and Darwin signal and exception numbers), from outside the process with
//! ptrace, as lldb-server does for a Linux process.
//!
//! One stub per process, started by debug.rs when its socket is missing. It binds the socket when ready and keeps it
//! across sessions (jetsam reads its mtime) until the process ends. Each connection is a debugger session: the stub
//! seizes every thread (PTRACE_SEIZE, new threads with PTRACE_O_TRACECLONE), stops them, and on detach lets them go
//! again with their breakpoints removed, so between sessions the process runs untraced.
//!
//! What only exists natively:
//! - Darling's own signals pass through without a stop: SIGSYS (a trapped svc), the udf and mrs traps Darling
//!   emulates (SIGILL), the TSD rewrite at a site's first fault (SIGSEGV/SIGBUS), and every asynchronous signal but
//!   SIGABRT. A fault the program itself raises is reported as debugserver reports the Mach exception (EXC_BAD_ACCESS,
//!   EXC_BAD_INSTRUCTION, EXC_ARITHMETIC, EXC_BREAKPOINT), and continuing delivers the signal.
//! - The image list is Darling's dyld's `dyld_all_image_infos` (super::dyld), with dyld's own notifier.
//! - `--launch`: mldr waits for a tracer before dyld runs (X86SIM_A64_DEBUG=wait). The stub then runs the process to
//!   dyld_sim's first instruction with breakpoints of its own (dyld's notifier, which dyld calls with dyld_sim just
//!   mapped; then dyld_sim's entry) and holds it there for lldb, where libarm64jit holds it too.
//! - Single-stepping onto an instruction Darling handles with a signal (a trapped svc, a TSD fault) runs the handler
//!   untraced and stops after it, not in Darling's handler.

use super::{dyld, entry, images, main_image, platform, thread_name, threads, Dyld, Target, MH_DYLINKER};
use anyhow::{bail, Context, Result};
use std::collections::{BTreeMap, HashMap};
use std::io::{Read, Write};
use std::os::fd::{AsRawFd, FromRawFd, OwnedFd};
use std::os::unix::net::{UnixListener, UnixStream};
use std::path::Path;
use std::time::{Duration, Instant};
use tracing::{info, warn};

// ---- registers: x0-x28, fp, lr, sp, pc, cpsr, v0-v31, fpsr, fpcr (debugserver's arm64 names, as gdbstub.cpp) ----------
const NREGS: usize = 68;
const REG_BYTES: usize = 8 * 33 + 4 + 16 * 32 + 8;

fn reg_size(n: usize) -> usize {
    if n <= 32 {
        8
    } else if n == 33 || n >= 66 {
        4
    } else {
        16
    }
}

fn reg_off(n: usize) -> usize {
    if n <= 32 {
        8 * n
    } else if n == 33 {
        264
    } else if n < 66 {
        268 + 16 * (n - 34)
    } else {
        780 + 4 * (n - 66)
    }
}

fn reg_info(n: usize) -> String {
    if n >= NREGS {
        return "E45".into();
    }
    let set = if n <= 33 { "General Purpose Registers" } else { "Floating Point Registers" };
    let (name, extra, dwarf, mut generic): (String, String, Option<usize>, Option<&str>) = match n {
        0..=28 => (format!("x{n}"), if n < 8 { format!("alt-name:arg{};", n + 1) } else { String::new() }, Some(n), None),
        29 => ("fp".into(), "alt-name:x29;".into(), Some(29), Some("fp")),
        30 => ("lr".into(), "alt-name:x30;".into(), Some(30), Some("ra")),
        31 => ("sp".into(), "alt-name:x31;".into(), Some(31), Some("sp")),
        32 => ("pc".into(), String::new(), Some(32), Some("pc")),
        33 => ("cpsr".into(), String::new(), None, Some("flags")),
        34..=65 => (format!("v{}", n - 34), String::new(), Some(64 + n - 34), None),
        _ => ((if n == 66 { "fpsr" } else { "fpcr" }).into(), String::new(), None, None),
    };
    const ARGS: [&str; 8] = ["arg1", "arg2", "arg3", "arg4", "arg5", "arg6", "arg7", "arg8"];
    if n < 8 {
        generic = Some(ARGS[n]);
    }
    let mut r = format!("name:{name};{extra}bitsize:{};offset:{};", reg_size(n) * 8, reg_off(n));
    r += if (34..66).contains(&n) { "encoding:vector;format:vector-uint8;" } else { "encoding:uint;format:hex;" };
    r += &format!("set:{set};");
    if let Some(d) = dwarf {
        r += &format!("ehframe:{d};dwarf:{d};");
    }
    if let Some(g) = generic {
        r += &format!("generic:{g};");
    }
    r
}

/// struct user_pt_regs (NT_PRSTATUS)
#[repr(C)]
#[derive(Clone, Copy, Default)]
struct Gpr {
    x: [u64; 31],
    sp: u64,
    pc: u64,
    pstate: u64,
}

/// struct user_fpsimd_state (NT_PRFPREG)
#[repr(C)]
#[derive(Clone, Copy, Default)]
struct Fpr {
    v: [u128; 32],
    fpsr: u32,
    fpcr: u32,
    reserved: [u32; 2],
}

fn pt(req: libc::c_uint, tid: i32, addr: usize, data: usize) -> i64 {
    unsafe { libc::ptrace(req, tid, addr as *mut libc::c_void, data as *mut libc::c_void) as i64 }
}

fn regset<T: Copy + Default>(tid: i32, kind: i32) -> Option<T> {
    let mut v = T::default();
    let mut iov = libc::iovec { iov_base: &mut v as *mut T as *mut libc::c_void, iov_len: std::mem::size_of::<T>() };
    (pt(libc::PTRACE_GETREGSET, tid, kind as usize, &mut iov as *mut _ as usize) == 0).then_some(v)
}

fn set_regset<T: Copy>(tid: i32, kind: i32, v: &T) -> bool {
    let mut iov = libc::iovec { iov_base: v as *const T as *mut libc::c_void, iov_len: std::mem::size_of::<T>() };
    pt(libc::PTRACE_SETREGSET, tid, kind as usize, &mut iov as *mut _ as usize) == 0
}

const NT_PRSTATUS: i32 = 1;
const NT_PRFPREG: i32 = 2;
/// the system call a thread stopped in (-1: none); the kernel restarts it when the thread runs again, from pc - 4
const NT_ARM_SYSTEM_CALL: i32 = 0x404;

fn syscallno(tid: i32) -> i32 {
    regset::<i32>(tid, NT_ARM_SYSTEM_CALL).unwrap_or(-1)
}

fn set_syscallno(tid: i32, n: i32) {
    set_regset(tid, NT_ARM_SYSTEM_CALL, &n);
}

fn gpr(tid: i32) -> Option<Gpr> {
    regset(tid, NT_PRSTATUS)
}

fn block(tid: i32) -> Option<[u8; REG_BYTES]> {
    let g = gpr(tid)?;
    let f: Fpr = regset(tid, NT_PRFPREG)?;
    let mut b = [0u8; REG_BYTES];
    for i in 0..31 {
        b[8 * i..8 * i + 8].copy_from_slice(&g.x[i].to_le_bytes());
    }
    b[248..256].copy_from_slice(&g.sp.to_le_bytes());
    b[256..264].copy_from_slice(&g.pc.to_le_bytes());
    b[264..268].copy_from_slice(&(g.pstate as u32).to_le_bytes());
    for i in 0..32 {
        b[268 + 16 * i..284 + 16 * i].copy_from_slice(&f.v[i].to_le_bytes());
    }
    b[780..784].copy_from_slice(&f.fpsr.to_le_bytes());
    b[784..788].copy_from_slice(&f.fpcr.to_le_bytes());
    Some(b)
}

fn set_block(tid: i32, b: &[u8; REG_BYTES], vectors: bool) -> bool {
    let Some(mut g) = gpr(tid) else { return false };
    let q = |o: usize| u64::from_le_bytes(b[o..o + 8].try_into().unwrap());
    for (i, x) in g.x.iter_mut().enumerate() {
        *x = q(8 * i);
    }
    g.sp = q(248);
    if g.pc != q(256) {
        // a new pc (lldb runs a function, or moves the thread): no restart of the system call it stopped in
        set_syscallno(tid, -1);
    }
    g.pc = q(256);
    g.pstate = (g.pstate & !0xffff_ffff) | u32::from_le_bytes(b[264..268].try_into().unwrap()) as u64;
    if !set_regset(tid, NT_PRSTATUS, &g) {
        return false;
    }
    if !vectors {
        return true;
    }
    let Some(mut f) = regset::<Fpr>(tid, NT_PRFPREG) else { return false };
    for i in 0..32 {
        f.v[i] = u128::from_le_bytes(b[268 + 16 * i..284 + 16 * i].try_into().unwrap());
    }
    f.fpsr = u32::from_le_bytes(b[780..784].try_into().unwrap());
    f.fpcr = u32::from_le_bytes(b[784..788].try_into().unwrap());
    set_regset(tid, NT_PRFPREG, &f)
}

// ---- signals ---------------------------------------------------------------------------------------------------------

/// A Linux signal's Darwin number (lldb shows Darwin's names)
fn darwin_sig(s: i32) -> u8 {
    (match s {
        7 => 10,   // SIGBUS
        10 => 30,  // SIGUSR1
        12 => 31,  // SIGUSR2
        17 => 20,  // SIGCHLD
        18 => 19,  // SIGCONT
        19 => 17,  // SIGSTOP
        20 => 18,  // SIGTSTP
        23 => 16,  // SIGURG
        29 => 23,  // SIGIO
        31 => 12,  // SIGSYS
        s if (1..32).contains(&s) => s,
        _ => 0,
    }) as u8
}

const BRK: [u8; 4] = 0xd420_0000u32.to_le_bytes();
const SIGSTOP_DARWIN: u8 = 0x11;
const TRAP_BRKPT: i32 = 1;
/// Darling's own signals (sigexc.h, from LINUX_SIGRTMIN = glibc's SIGRTMIN, 34): thread_suspend
/// (SIGNAL_SIGEXC_SUSPEND), darlingserver's calls into a thread (SIGNAL_S2C) and task_restartable_ranges_synchronize
/// (SIGNAL_RESTARTABLE_SYNC). darlingserver waits for the thread's handler, so a thread the stub keeps stopped still
/// runs it (park): else ending, suspending or reinstalling the app waits forever. libarm64jit's stub, inside the
/// process, never stands between them
const DARLING_SIGS: [i32; 3] = [34, 35, 36];

#[derive(Clone, PartialEq, Debug)]
enum Reason {
    None,
    Signal(u8),
    Breakpoint,
    Trace,
    /// (Darwin signal, [exception type, code, subcode])
    Exception(u8, [u64; 3]),
}

impl Reason {
    fn sig(&self) -> u8 {
        match self {
            Reason::None => 0,
            Reason::Signal(s) | Reason::Exception(s, _) => *s,
            Reason::Breakpoint | Reason::Trace => 5,
        }
    }
}

/// What a breakpoint of the stub's own is for
#[derive(Clone, Copy, PartialEq, Debug)]
enum Internal {
    /// --launch: dyld's notifier, first called with dyld_sim mapped
    DyldNotifier,
    /// --launch: dyld_sim's entry, where the process is held for lldb
    SimEntry,
    /// a step that went into one of Darling's signal handlers: where the handler returns (thread, the step's pc)
    AfterHandler(i32, u64),
    /// where a stopped thread comes back from one of Darling's signal handlers (Thr::park)
    Park,
}

/// A thread the stub keeps stopped, running one of Darling's signal handlers meanwhile
#[derive(Debug)]
struct Park {
    /// where it comes back: its pc, and the svc before it when the system call it stopped in restarts
    at: Vec<u64>,
    /// its registers as lldb is shown them meanwhile
    regs: Option<[u8; REG_BYTES]>,
}

#[derive(Debug)]
struct Thr {
    ns: i32,
    stopped: bool,
    reason: Reason,
    reported: bool,
    /// the signal it stopped with, delivered when it runs again (0: none)
    pending: i32,
    stepping: bool,
    /// stepping past one of the stub's breakpoints (the address, put back after the step)
    past: Option<u64>,
    /// running one of Darling's signal handlers while stopped as far as lldb knows
    park: Option<Park>,
}

impl Thr {
    fn new(ns: i32) -> Thr {
        Thr { ns, stopped: false, reason: Reason::None, reported: false, pending: 0, stepping: false, past: None, park: None }
    }
}

#[derive(Clone, Copy, PartialEq)]
enum Act {
    Hold,
    Cont,
    Step,
}

enum Ran {
    Stopped(u8),
    Exited,
    Closed,
}

pub struct Stub {
    t: Target,
    pid: i32,
    nspid: i32,
    thr: BTreeMap<i32, Thr>,
    /// lldb's breakpoints: the bytes under each
    bps: BTreeMap<u64, [u8; 4]>,
    /// the stub's own breakpoints: what for, the bytes under each
    internal: BTreeMap<u64, (Internal, [u8; 4])>,
    sel: i32,
    saved: HashMap<u64, ([u8; REG_BYTES], i32)>,
    save_id: u64,
    allocs: HashMap<u64, u64>,
    exited: Option<String>,
    attached: bool,
    running: bool,
    stop_wanted: bool,
    sigfd: OwnedFd,
    dyld: Option<Dyld>,
}

fn sigchld_fd() -> Result<OwnedFd> {
    unsafe {
        let mut set: libc::sigset_t = std::mem::zeroed();
        libc::sigemptyset(&mut set);
        libc::sigaddset(&mut set, libc::SIGCHLD);
        libc::sigprocmask(libc::SIG_BLOCK, &set, std::ptr::null_mut());
        let fd = libc::signalfd(-1, &set, libc::SFD_CLOEXEC | libc::SFD_NONBLOCK);
        if fd < 0 {
            bail!("signalfd: {}", std::io::Error::last_os_error());
        }
        Ok(OwnedFd::from_raw_fd(fd))
    }
}

fn poll2(a: i32, b: i32, timeout_ms: i32) -> (bool, bool) {
    let mut p = [libc::pollfd { fd: a, events: libc::POLLIN, revents: 0 }, libc::pollfd { fd: b, events: libc::POLLIN, revents: 0 }];
    let n = if b < 0 { 1 } else { 2 };
    if unsafe { libc::poll(p.as_mut_ptr(), n, timeout_ms) } <= 0 {
        return (false, false);
    }
    (p[0].revents != 0, n == 2 && p[1].revents != 0)
}

impl Stub {
    fn new(pid: i32) -> Result<Stub> {
        let t = Target::open(pid).with_context(|| format!("process {pid}"))?;
        let nspid = crate::simctl::nspid(pid as u32).map_or(pid, |n| n as i32);
        Ok(Stub {
            t,
            pid,
            nspid,
            thr: BTreeMap::new(),
            bps: BTreeMap::new(),
            internal: BTreeMap::new(),
            sel: pid,
            saved: HashMap::new(),
            save_id: 0,
            allocs: HashMap::new(),
            exited: None,
            attached: false,
            running: false,
            stop_wanted: false,
            sigfd: sigchld_fd()?,
            dyld: dyld(pid),
        })
    }

    fn by_ns(&self, ns: i32) -> Option<i32> {
        self.thr.iter().find(|(_, t)| t.ns == ns).map(|(&tid, _)| tid)
    }

    // ---- attaching ------------------------------------------------------------------------------------------------

    fn attach_all(&mut self) -> Result<()> {
        // threads the ones already seized make are seized with them (TRACECLONE); others are looked for again
        for _ in 0..50 {
            let mut new = 0;
            for (tid, ns) in threads(self.pid) {
                if self.thr.contains_key(&tid) {
                    continue;
                }
                if pt(libc::PTRACE_SEIZE, tid, 0, libc::PTRACE_O_TRACECLONE as usize) == 0 {
                    self.thr.insert(tid, Thr::new(ns));
                    new += 1;
                }
            }
            if new == 0 {
                break;
            }
        }
        if self.thr.is_empty() {
            bail!("cannot trace process {}: {}", self.pid, std::io::Error::last_os_error());
        }
        self.attached = true;
        self.running = true;
        Ok(())
    }

    /// Lets the process go: the breakpoints out, every thread detached with the signal it stopped with
    fn detach_all(&mut self) {
        if !self.attached {
            return;
        }
        // threads in Darling's handlers: stopped where they are, as the others, to be detached
        let parks: Vec<Park> = self.thr.values_mut().filter_map(|t| t.park.take()).collect();
        for p in parks {
            self.drop_park(&p.at);
        }
        self.stop_all();
        for (a, o) in std::mem::take(&mut self.bps) {
            if !self.internal.contains_key(&a) {
                self.t.write(a, &o);
            }
        }
        for (a, (_, o)) in std::mem::take(&mut self.internal) {
            self.t.write(a, &o);
        }
        for (tid, th) in std::mem::take(&mut self.thr) {
            pt(libc::PTRACE_DETACH, tid, 0, th.pending as usize);
        }
        self.attached = false;
        self.running = false;
    }

    // ---- events ---------------------------------------------------------------------------------------------------

    /// Handles every ptrace event there is; waits up to `timeout_ms` for the first
    fn events(&mut self, timeout_ms: i32) -> bool {
        let (_, got) = poll2(-1, self.sigfd.as_raw_fd(), timeout_ms);
        let mut buf = [0u8; 128 * 8];
        while unsafe { libc::read(self.sigfd.as_raw_fd(), buf.as_mut_ptr() as *mut libc::c_void, buf.len()) } > 0 {}
        let mut any = false;
        loop {
            let mut st = 0;
            let tid = unsafe { libc::waitpid(-1, &mut st, libc::__WALL | libc::WNOHANG) };
            if tid <= 0 {
                break;
            }
            any = true;
            self.on_status(tid, st);
        }
        got || any
    }

    fn on_status(&mut self, tid: i32, st: i32) {
        if libc::WIFEXITED(st) || libc::WIFSIGNALED(st) {
            if let Some(p) = self.thr.remove(&tid).and_then(|t| t.park) {
                self.drop_park(&p.at);
            }
            if tid == self.pid {
                self.exited = Some(if libc::WIFEXITED(st) { format!("W{:02x}", libc::WEXITSTATUS(st) & 0xff) } else { format!("X{:02x}", darwin_sig(libc::WTERMSIG(st))) });
            }
            return;
        }
        if !libc::WIFSTOPPED(st) {
            return;
        }
        let sig = libc::WSTOPSIG(st);
        let ev = st >> 16;
        // a new thread's first stop can come before its creator's clone event
        self.thr.entry(tid).or_insert_with(|| Thr::new(crate::simctl::nspid(tid as u32).map_or(tid, |n| n as i32)));
        if self.thr[&tid].park.is_some() {
            return self.on_parked(tid, sig, ev);
        }
        self.thr.get_mut(&tid).unwrap().stopped = true;
        match ev {
            libc::PTRACE_EVENT_CLONE => {
                self.on_clone(tid);
                self.settle(tid);
            }
            // PTRACE_EVENT_STOP: an interrupt, a new thread's first stop, or a group-stop
            libc::PTRACE_EVENT_STOP => self.settle(tid),
            0 if sig == libc::SIGTRAP => self.on_trap(tid),
            // one of Darling's signals while the process is (being) stopped: its handler runs now
            0 if DARLING_SIGS.contains(&sig) && !(self.running && !self.stop_wanted) => self.park(tid, sig),
            0 => {
                let why = self.classify(tid, sig);
                let th = self.thr.get_mut(&tid).unwrap();
                th.pending = sig;
                match why {
                    Some(r) => {
                        th.reason = r;
                        th.reported = false;
                        self.stop_wanted = true;
                    }
                    None => self.settle(tid),
                }
            }
            _ => self.settle(tid),
        }
    }

    fn on_clone(&mut self, tid: i32) {
        let mut new: libc::c_ulong = 0;
        if pt(libc::PTRACE_GETEVENTMSG, tid, 0, &mut new as *mut _ as usize) == 0 && !self.thr.contains_key(&(new as i32)) {
            let n = new as i32;
            let ns = crate::simctl::nspid(n as u32).map_or(n, |x| x as i32);
            self.thr.insert(n, Thr::new(ns));
        }
    }

    // ---- Darling's signals for stopped threads ----------------------------------------------------------------------

    /// Lets a thread the stub keeps stopped run one of Darling's signal handlers (`sig`; 0: one waiting in the kernel,
    /// which it takes as soon as it runs). It stops again where it comes back (unpark): its pc, or the svc before it
    /// when the system call it stopped in restarts. Meanwhile lldb is shown it as it was
    fn park(&mut self, tid: i32, sig: i32) {
        let Some(g) = gpr(tid) else { return };
        // stepping past one of the stub's breakpoints (not yet): it goes back, and the step starts again from there
        if let Some(a) = self.thr.get_mut(&tid).unwrap().past.take() {
            if self.internal.contains_key(&a) || self.bps.contains_key(&a) {
                self.t.write(a, &BRK);
            }
        }
        let regs = block(tid);
        let mut at = vec![g.pc];
        if syscallno(tid) != -1 && self.t.u32(g.pc.wrapping_sub(4)).is_some_and(|w| w & 0xffe0_001f == 0xd400_0001) {
            at.push(g.pc - 4);
        }
        for &a in &at {
            if !self.internal.contains_key(&a) {
                self.add_internal(a, Internal::Park);
            }
        }
        let th = self.thr.get_mut(&tid).unwrap();
        th.park = Some(Park { at, regs });
        th.stopped = false;
        pt(libc::PTRACE_CONT, tid, 0, sig as usize);
    }

    /// A parked thread's stops: everything on its way through Darling's handler runs on, as the process would have it
    fn on_parked(&mut self, tid: i32, sig: i32, ev: i32) {
        match ev {
            libc::PTRACE_EVENT_CLONE => self.on_clone(tid),
            0 if sig == libc::SIGTRAP => {
                let pc = gpr(tid).map_or(0, |g| g.pc);
                if let Some(a) = self.thr.get_mut(&tid).unwrap().past.take() {
                    if self.internal.contains_key(&a) || self.bps.contains_key(&a) {
                        self.t.write(a, &BRK);
                    }
                } else if self.thr[&tid].park.as_ref().is_some_and(|p| p.at.contains(&pc)) {
                    return self.unpark(tid);
                } else if self.internal.contains_key(&pc) || self.bps.contains_key(&pc) {
                    // lldb's breakpoints are not for Darling's handler
                    return self.step_past(tid, pc);
                } else {
                    pt(libc::PTRACE_CONT, tid, 0, sig as usize);
                    return;
                }
            }
            0 => {
                pt(libc::PTRACE_CONT, tid, 0, sig as usize);
                return;
            }
            _ => {}
        }
        pt(libc::PTRACE_CONT, tid, 0, 0);
    }

    /// Back from Darling's handler: stopped as before (its reason and signal stand). If lldb has stepped it meanwhile
    /// (resume), the step starts here
    fn unpark(&mut self, tid: i32) {
        let Some(p) = self.thr.get_mut(&tid).unwrap().park.take() else { return };
        self.drop_park(&p.at);
        let go = self.running && !self.stop_wanted;
        let th = self.thr.get_mut(&tid).unwrap();
        if go && th.stepping {
            th.stopped = false;
            pt(libc::PTRACE_SINGLESTEP, tid, 0, 0);
        } else {
            th.stopped = true;
        }
    }

    /// A parked thread lldb lets run: it goes on from Darling's handler
    fn release(&mut self, tid: i32) {
        let th = self.thr.get_mut(&tid).unwrap();
        let Some(p) = th.park.take() else { return };
        th.reason = Reason::None;
        th.reported = false;
        th.stepping = false;
        let sig = std::mem::take(&mut th.pending);
        self.drop_park(&p.at);
        // the signal it stopped with, which can no longer go with a resume (a fault comes again from its instruction)
        if sig != 0 && !matches!(sig, libc::SIGSEGV | libc::SIGBUS | libc::SIGILL | libc::SIGFPE | libc::SIGTRAP | libc::SIGSYS) {
            unsafe { libc::syscall(libc::SYS_tgkill, self.pid, tid, sig) };
        }
    }

    /// The park breakpoints at `at` that no other parked thread comes back to
    fn drop_park(&mut self, at: &[u64]) {
        for &a in at {
            let used = self.thr.values().any(|t| t.park.as_ref().is_some_and(|p| p.at.contains(&a)));
            if !used && matches!(self.internal.get(&a), Some((Internal::Park, _))) {
                self.remove_internal(a);
            }
        }
    }

    /// Darling's signals for a thread that is stopped wait in the kernel until it runs: lets it take them (park). Called
    /// while the process is held or lldb has it stopped
    fn darling_pending(&mut self) {
        let mask: u64 = DARLING_SIGS.iter().map(|s| 1u64 << (s - 1)).sum();
        let tids: Vec<i32> = self.thr.iter().filter(|(_, t)| t.stopped && t.park.is_none() && t.past.is_none()).map(|(&k, _)| k).collect();
        for tid in tids {
            let pnd = crate::boot::proc::Proc(tid as u32).status("SigPnd").and_then(|v| u64::from_str_radix(&v, 16).ok()).unwrap_or(0);
            if pnd & mask != 0 {
                self.park(tid, 0);
            }
        }
    }

    /// What lldb is shown of a thread's registers: while it runs Darling's handler, as it was
    fn regs(&self, tid: i32) -> Option<[u8; REG_BYTES]> {
        match self.thr.get(&tid).and_then(|t| t.park.as_ref()) {
            Some(p) => p.regs,
            None => block(tid),
        }
    }

    fn pc_of(&self, tid: i32) -> u64 {
        match self.thr.get(&tid).and_then(|t| t.park.as_ref()) {
            Some(p) => p.regs.map_or(0, |b| u64::from_le_bytes(b[256..264].try_into().unwrap())),
            None => gpr(tid).map_or(0, |g| g.pc),
        }
    }

    /// A thread that stopped with nothing to report runs again while the process runs
    fn settle(&mut self, tid: i32) {
        if self.running && !self.stop_wanted {
            let th = self.thr.get_mut(&tid).unwrap();
            if th.reason == Reason::None && th.past.is_none() {
                let sig = std::mem::take(&mut th.pending);
                th.stopped = false;
                let req = if th.stepping { libc::PTRACE_SINGLESTEP } else { libc::PTRACE_CONT };
                pt(req, tid, 0, sig as usize);
            }
        }
    }

    fn on_trap(&mut self, tid: i32) {
        let mut si: libc::siginfo_t = unsafe { std::mem::zeroed() };
        pt(libc::PTRACE_GETSIGINFO, tid, 0, &mut si as *mut _ as usize);
        let pc = gpr(tid).map_or(0, |g| g.pc);
        // a step past one of the stub's breakpoints: put it back
        if let Some(a) = self.thr.get_mut(&tid).unwrap().past.take() {
            if self.internal.contains_key(&a) || self.bps.contains_key(&a) {
                self.t.write(a, &BRK);
            }
            if !self.thr[&tid].stepping {
                return self.settle(tid);
            }
        }
        if let Some(&(kind, _)) = self.internal.get(&pc) {
            return self.on_internal(tid, pc, kind);
        }
        let th = self.thr.get_mut(&tid).unwrap();
        if self.bps.contains_key(&pc) && si.si_code == TRAP_BRKPT {
            th.reason = Reason::Breakpoint;
        } else if th.stepping {
            th.reason = Reason::Trace;
        } else if si.si_code == TRAP_BRKPT && self.t.u32(pc).is_some_and(|w| w & 0xffe0_001f != 0xd420_0000) {
            // one of the stub's breakpoints, taken out while its trap was on the way (release): run the instruction
            return self.settle(tid);
        } else if si.si_code == TRAP_BRKPT {
            // the program's own brk (__builtin_trap, Swift's runtime checks): EXC_BREAKPOINT, then SIGTRAP as on a Mac
            let insn = self.t.u32(pc).unwrap_or(0) as u64;
            th.reason = Reason::Exception(5, [6, 1, insn]);
            th.pending = libc::SIGTRAP;
        } else {
            th.pending = libc::SIGTRAP;
            return self.settle(tid);
        }
        th.stepping = false;
        th.reported = false;
        self.stop_wanted = true;
    }

    fn remove_internal(&mut self, a: u64) {
        if let Some((_, o)) = self.internal.remove(&a) {
            if !self.bps.contains_key(&a) {
                self.t.write(a, &o);
            }
        }
    }

    fn add_internal(&mut self, a: u64, kind: Internal) {
        let orig = match (self.bps.get(&a), self.internal.get(&a)) {
            (Some(o), _) | (None, Some((_, o))) => *o,
            _ => {
                let mut o = [0u8; 4];
                if self.t.read(a, &mut o) != 4 {
                    return;
                }
                o
            }
        };
        if self.t.write(a, &BRK) {
            self.internal.insert(a, (kind, orig));
        }
    }

    /// A thread at one of the stub's breakpoints that isn't for it steps past it
    fn step_past(&mut self, tid: i32, a: u64) {
        let orig = self.internal.get(&a).map(|x| x.1).or_else(|| self.bps.get(&a).copied());
        if let Some(o) = orig {
            self.t.write(a, &o);
        }
        let th = self.thr.get_mut(&tid).unwrap();
        th.past = Some(a);
        th.stopped = false;
        pt(libc::PTRACE_SINGLESTEP, tid, 0, 0);
    }

    fn on_internal(&mut self, tid: i32, pc: u64, kind: Internal) {
        match kind {
            Internal::DyldNotifier if tid == self.pid => {
                // notification(dyld_image_adding, count, info[]): the main executable and dyld_sim (Darling's
                // dyld2.cpp useSimulatorDyld), mapped and not run yet; dyld_sim is the one of type MH_DYLINKER
                self.remove_internal(pc);
                let sim = gpr(tid).and_then(|g| {
                    (0..g.x[1].min(16)).filter_map(|i| self.t.u64(g.x[2] + 24 * i)).find(|&mh| self.t.u32(mh + 12) == Some(MH_DYLINKER))
                });
                match sim.and_then(|mh| entry(&self.t, mh)) {
                    Some(e) => self.add_internal(e, Internal::SimEntry),
                    None => warn!("debug: --launch: no dyld_sim entry; the process runs on"),
                }
                self.settle(tid);
            }
            Internal::SimEntry if tid == self.pid => {
                self.remove_internal(pc);
                let th = self.thr.get_mut(&tid).unwrap();
                th.reason = Reason::Signal(SIGSTOP_DARWIN);
                th.reported = false;
                self.stop_wanted = true;
                info!("debug: --launch: held at dyld_sim's entry {pc:#x}");
            }
            Internal::AfterHandler(owner, step_pc) if tid == owner => {
                for (a, (k, _)) in self.internal.clone() {
                    if k == kind {
                        self.remove_internal(a);
                    }
                }
                let th = self.thr.get_mut(&tid).unwrap();
                if pc == step_pc {
                    // back at the instruction (a TSD site, rewritten now): step it again
                    th.stepping = true;
                    th.stopped = false;
                    pt(libc::PTRACE_SINGLESTEP, tid, 0, 0);
                } else {
                    th.reason = Reason::Trace;
                    th.reported = false;
                    th.stepping = false;
                    self.stop_wanted = true;
                }
            }
            _ => self.step_past(tid, pc),
        }
    }

    /// None: one of Darling's own signals, or asynchronous (it is passed on); else what to report
    fn classify(&self, tid: i32, sig: i32) -> Option<Reason> {
        let mut si: libc::siginfo_t = unsafe { std::mem::zeroed() };
        pt(libc::PTRACE_GETSIGINFO, tid, 0, &mut si as *mut _ as usize);
        let kernel = si.si_code > 0;
        let addr = unsafe { si.si_addr() } as u64;
        let pc = gpr(tid).map_or(0, |g| g.pc);
        let word = |a: u64| self.t.u32(a).unwrap_or(0);
        match sig {
            libc::SIGSYS => None,
            libc::SIGABRT => Some(Reason::Signal(6)),
            libc::SIGILL if kernel => {
                let insn = word(pc);
                // Darling emulates these (sigexc emulate_arm64_sigill): udf TSD traps, trapped mrs
                if si.si_code == 1 && addr == pc && (insn & 0xffff_0000 == 0 || insn & 0xfff0_0000 == 0xd530_0000) {
                    None
                } else {
                    Some(Reason::Exception(4, [2, 1, insn as u64]))
                }
            }
            libc::SIGSEGV | libc::SIGBUS if kernel => {
                // the TSD rewrite at a site's first fault (sigexc rewrite_arm64_tsd_fault): mrs TPIDRRO_EL0 / TPIDR_EL0
                // one or two words before the faulting load or store
                const MRS: u32 = 0xffff_ffe0;
                let (a, b) = (word(pc.wrapping_sub(8)) & MRS, word(pc.wrapping_sub(4)) & MRS);
                if b == 0xd53b_d060 || a == 0xd53b_d060 || a == 0xd53b_d040 {
                    return None;
                }
                let code = if si.si_code == 2 { 2 } else { 1 };
                Some(Reason::Exception(darwin_sig(sig), [1, code, addr]))
            }
            libc::SIGFPE if kernel => Some(Reason::Exception(8, [3, 1, 0])),
            _ => None,
        }
    }

    // ---- stopping and resuming --------------------------------------------------------------------------------------

    fn stop_all(&mut self) {
        self.stop_wanted = true;
        // a parked thread is stopped as far as lldb knows (it stops by itself where it comes back)
        for (&tid, th) in &self.thr {
            if !th.stopped && th.park.is_none() {
                pt(libc::PTRACE_INTERRUPT, tid, 0, 0);
            }
        }
        let end = Instant::now() + Duration::from_secs(3);
        while self.thr.values().any(|t| t.park.is_none() && (!t.stopped || t.past.is_some())) && self.exited.is_none() && Instant::now() < end {
            self.events(100);
            // a step past a breakpoint that ended: keep it stopped now
            for th in self.thr.values_mut() {
                if th.past.is_some() && th.stopped {
                    th.past = None;
                }
            }
        }
        self.running = false;
        self.stop_wanted = false;
    }

    fn resume(&mut self, acts: &HashMap<i32, Act>, dflt: Act) {
        self.running = true;
        self.stop_wanted = false;
        let tids: Vec<i32> = self.thr.keys().copied().collect();
        for tid in tids {
            let ns = self.thr[&tid].ns;
            let act = acts.get(&ns).copied().unwrap_or(dflt);
            if self.thr[&tid].park.is_some() {
                match act {
                    Act::Hold => {}
                    // from where it comes back (unpark)
                    Act::Step => {
                        let th = self.thr.get_mut(&tid).unwrap();
                        th.stepping = true;
                        th.reason = Reason::None;
                        th.reported = false;
                    }
                    _ => self.release(tid),
                }
                continue;
            }
            if act == Act::Hold || !self.thr[&tid].stopped {
                continue;
            }
            let pc = gpr(tid).map_or(0, |g| g.pc);
            let unreported = self.thr[&tid].reason == Reason::None;
            let sig = std::mem::take(&mut self.thr.get_mut(&tid).unwrap().pending);
            // a signal Darling handles itself for this instruction (it was not reported)
            let darlings = sig != 0 && unreported && matches!(sig, libc::SIGSYS | libc::SIGSEGV | libc::SIGBUS | libc::SIGILL) && self.classify(tid, sig).is_none();
            let th = self.thr.get_mut(&tid).unwrap();
            th.reason = Reason::None;
            th.reported = false;
            th.stopped = false;
            if act == Act::Step && darlings {
                // Darling's handler for this instruction runs untraced; the step ends where it returns
                th.stepping = false;
                let kind = Internal::AfterHandler(tid, pc);
                self.add_internal(pc, kind);
                self.add_internal(pc + 4, kind);
                pt(libc::PTRACE_CONT, tid, 0, sig as usize);
                continue;
            }
            th.stepping = act == Act::Step;
            if self.internal.contains_key(&pc) && !matches!(self.internal[&pc].0, Internal::AfterHandler(..)) {
                // at one of the stub's breakpoints: past it first
                let th = self.thr.get_mut(&tid).unwrap();
                th.pending = sig;
                self.step_past(tid, pc);
                continue;
            }
            pt(if act == Act::Step { libc::PTRACE_SINGLESTEP } else { libc::PTRACE_CONT }, tid, 0, sig as usize);
        }
    }

    /// Runs until a thread has something to report, lldb interrupts, the process ends or the connection closes
    fn run(&mut self, io: &mut Io) -> Ran {
        loop {
            if self.exited.is_some() {
                return Ran::Exited;
            }
            if self.stop_wanted {
                self.stop_all();
                return if self.exited.is_some() { Ran::Exited } else { Ran::Stopped(0) };
            }
            let (conn, _) = poll2(io.s.as_raw_fd(), self.sigfd.as_raw_fd(), 200);
            if conn {
                match io.interrupt() {
                    Some(true) => {
                        self.stop_all();
                        return Ran::Stopped(SIGSTOP_DARWIN);
                    }
                    Some(false) => {}
                    None => return Ran::Closed,
                }
            }
            self.events(0);
        }
    }

    // ---- replies ----------------------------------------------------------------------------------------------------

    fn stop_packet(&self, tid: i32) -> String {
        let th = &self.thr[&tid];
        let mut r = format!("T{:02x}thread:{:x};", th.reason.sig(), th.ns);
        let nm = thread_name(self.pid, tid);
        if !nm.is_empty() {
            r += &format!("hexname:{};", hex(nm.as_bytes()));
        }
        let all: Vec<(i32, &Thr)> = self.sorted();
        r += "threads:";
        r += &all.iter().map(|(_, t)| format!("{:x}", t.ns)).collect::<Vec<_>>().join(",");
        r += ";thread-pcs:";
        r += &all.iter().map(|(tid, _)| format!("{:x}", self.pc_of(*tid))).collect::<Vec<_>>().join(",");
        r += ";";
        if let Some(b) = self.regs(tid) {
            for n in [29, 30, 31, 32] {
                r += &format!("{n:02x}:{};", hex(&b[reg_off(n)..reg_off(n) + 8]));
            }
        }
        match &th.reason {
            Reason::Breakpoint => r += "reason:breakpoint;",
            Reason::Trace => r += "reason:trace;",
            Reason::Exception(_, d) => r += &format!("metype:{:x};mecount:2;medata:{:x};medata:{:x};reason:exception;", d[0], d[1], d[2]),
            Reason::Signal(_) => r += "reason:signal;",
            Reason::None => {}
        }
        r
    }

    fn sorted(&self) -> Vec<(i32, &Thr)> {
        let mut v: Vec<(i32, &Thr)> = self.thr.iter().map(|(&k, t)| (k, t)).collect();
        v.sort_by_key(|(_, t)| t.ns);
        v
    }

    /// The thread a stop is reported for: a new reason first, then any reason, then the main thread
    fn report_stop(&mut self, interrupt_sig: u8) -> String {
        if let Some(x) = &self.exited {
            return x.clone();
        }
        if self.thr.is_empty() {
            return "W00".into();
        }
        let pick = {
            let all = self.sorted();
            all.iter().find(|(_, t)| t.reason != Reason::None && !t.reported).or_else(|| all.iter().find(|(_, t)| t.reason != Reason::None)).map(|(k, _)| *k)
        };
        let pick = match pick {
            Some(p) => p,
            None => {
                let p = if self.thr.contains_key(&self.pid) { self.pid } else { *self.thr.keys().next().unwrap() };
                if interrupt_sig != 0 {
                    self.thr.get_mut(&p).unwrap().reason = Reason::Signal(interrupt_sig);
                }
                p
            }
        };
        self.thr.get_mut(&pick).unwrap().reported = true;
        self.sel = pick;
        self.stop_packet(pick)
    }

    fn platform(&self) -> u32 {
        self.dyld.as_ref().and_then(|d| main_image(&self.t, &images(&self.t, d.all_image_infos)).and_then(|m| platform(&self.t, m.header))).unwrap_or(7)
    }

    fn process_info(&self) -> String {
        let os = match self.platform() {
            8 => "tvossimulator",
            9 => "watchossimulator",
            12 => "xrossimulator",
            _ => "iossimulator",
        };
        let st = std::fs::read_to_string(format!("/proc/{}/status", self.pid)).unwrap_or_default();
        let field = |k: &str, i: usize| -> u32 { st.lines().find_map(|l| l.strip_prefix(k)).and_then(|v| v.split_whitespace().nth(i)?.parse().ok()).unwrap_or(0) };
        let ppid = crate::simctl::nspid(field("PPid:", 0)).unwrap_or(0);
        format!(
            "pid:{:x};parent-pid:{ppid:x};real-uid:{:x};real-gid:{:x};effective-uid:{:x};effective-gid:{:x};cputype:100000c;cpusubtype:0;ptrsize:8;ostype:{os};vendor:apple;endian:little;",
            self.nspid,
            field("Uid:", 0),
            field("Gid:", 0),
            field("Uid:", 1),
            field("Gid:", 1)
        )
    }

    fn host_info(&self) -> String {
        let mut hn = [0u8; 256];
        unsafe { libc::gethostname(hn.as_mut_ptr() as *mut libc::c_char, hn.len()) };
        let end = hn.iter().position(|&c| c == 0).unwrap_or(0);
        let mut r = format!("cputype:16777228;cpusubtype:0;ostype:macosx;vendor:apple;endian:little;ptrsize:8;hostname:{};", hex(&hn[..end]));
        // as gdbstub.cpp: an os_version that keeps lldb on the all_image_infos loader (not the libdyld SPI one), and
        // that parses in the Swift lldb's @available(...)
        match self.platform() {
            9 => r += "os_version:2.0;",
            12 => {}
            _ => r += "os_version:9.0;",
        }
        r
    }

    fn region_info(&self, a: u64) -> String {
        let mut next = u64::MAX;
        for m in super::maps(self.pid) {
            if a >= m.lo && a < m.hi {
                let p: String = [('r', 0), ('w', 1), ('x', 2)].iter().filter(|(c, i)| m.perms.as_bytes()[*i] as char == *c).map(|(c, _)| *c).collect();
                return format!("start:{:x};size:{:x};permissions:{p};", m.lo, m.hi - m.lo);
            }
            if m.lo > a && m.lo < next {
                next = m.lo;
            }
        }
        format!("start:{a:x};size:{:x};", (if next == u64::MAX { 0x8000_0000_0000 } else { next }) - a)
    }

    /// Memory as the program has it: the breakpoints' bytes put back
    fn read_mem(&self, a: u64, n: usize) -> Vec<u8> {
        let mut b = self.t.read_vec(a, n);
        for (&bp, o) in self.bps.iter().chain(self.internal.iter().map(|(k, (_, o))| (k, o))) {
            for i in 0..4u64 {
                if bp + i >= a && bp + i < a + b.len() as u64 {
                    b[(bp + i - a) as usize] = o[i as usize];
                }
            }
        }
        b
    }

    fn write_mem(&mut self, a: u64, data: &[u8]) -> bool {
        if !self.t.write(a, data) {
            return false;
        }
        // breakpoints in the range stay: their saved bytes take the new ones
        let end = a + data.len() as u64;
        let mut redo = vec![];
        for (&bp, o) in self.bps.iter_mut().chain(self.internal.iter_mut().map(|(k, (_, o))| (k, o))) {
            if bp + 4 > a && bp < end {
                for i in 0..4u64 {
                    if bp + i >= a && bp + i < end {
                        o[i as usize] = data[(bp + i - a) as usize];
                    }
                }
                redo.push(bp);
            }
        }
        for bp in redo {
            self.t.write(bp, &BRK);
        }
        true
    }

    /// Runs a Linux system call in the process on a stopped thread (lldb's _M / _m): svc #0 on Darling's page at
    /// 0xFFFF0000, outside the range mldr's seccomp filter traps
    fn inject_syscall(&mut self, nr: u64, args: &[u64]) -> Option<u64> {
        let tid = if self.thr.get(&self.sel).is_some_and(|t| t.stopped) { self.sel } else { *self.thr.iter().find(|(_, t)| t.stopped)?.0 };
        let saved = gpr(tid)?;
        let sys = syscallno(tid);
        set_syscallno(tid, -1);
        let mut g = saved;
        g.pc = 0xFFFF_0000;
        g.x[8] = nr;
        for (i, &v) in args.iter().enumerate() {
            g.x[i] = v;
        }
        if !set_regset(tid, NT_PRSTATUS, &g) {
            return None;
        }
        pt(libc::PTRACE_SINGLESTEP, tid, 0, 0);
        let mut st = 0;
        let mut ret = None;
        for _ in 0..1000 {
            let w = unsafe { libc::waitpid(tid, &mut st, libc::__WALL) };
            if w != tid || !libc::WIFSTOPPED(st) {
                break;
            }
            if libc::WSTOPSIG(st) == libc::SIGTRAP && st >> 16 == 0 {
                ret = gpr(tid).map(|g| g.x[0]);
                break;
            }
            // another signal meanwhile: kept for later
            if st >> 16 == 0 {
                self.thr.get_mut(&tid)?.pending = libc::WSTOPSIG(st);
            }
            pt(libc::PTRACE_SINGLESTEP, tid, 0, 0);
        }
        set_regset(tid, NT_PRSTATUS, &saved);
        set_syscallno(tid, sys);
        ret
    }

    // ---- packets ----------------------------------------------------------------------------------------------------

    fn handle(&mut self, io: &mut Io, p: &[u8]) -> Result<Option<After>> {
        let s = String::from_utf8_lossy(p).into_owned();
        let starts = |x: &str| s.starts_with(x);
        let reply = |io: &mut Io, r: &str| -> Result<Option<After>> {
            io.send(r.as_bytes())?;
            Ok(None)
        };
        if s == "?" {
            let r = self.report_stop(SIGSTOP_DARWIN);
            return reply(io, &r);
        }
        if starts("qSupported") {
            return reply(io, "PacketSize=20000;QStartNoAckMode+;QThreadSuffixSupported+;QListThreadsInStopReply+;vContSupported+;qXfer:features:read-");
        }
        if s == "QStartNoAckMode" {
            reply(io, "OK")?;
            io.noack = true;
            return Ok(None);
        }
        if s == "QThreadSuffixSupported" || s == "QListThreadsInStopReply" || starts("QEnableErrorStrings") || starts("QSetDetachOnError") || s == "qSymbol::" || starts("QSetSTDIO") || starts("QLaunchArch") {
            return reply(io, "OK");
        }
        if s == "qHostInfo" {
            let r = self.host_info();
            return reply(io, &r);
        }
        if s == "qProcessInfo" {
            let r = self.process_info();
            return reply(io, &r);
        }
        if s == "qC" {
            let r = format!("QC{:x}", self.thr.get(&self.sel).map_or(0, |t| t.ns));
            return reply(io, &r);
        }
        if s == "qShlibInfoAddr" {
            // Darling's dyld's list, as the host dyld's on a Mac: the main executable first (Darling's dyld2.cpp
            // useSimulatorDyld), the struct's own address set
            let r = self.dyld.as_ref().map_or("E01".into(), |d| format!("{:x}", d.all_image_infos));
            return reply(io, &r);
        }
        if let Some(n) = s.strip_prefix("qRegisterInfo") {
            return reply(io, &reg_info(hexnum(n) as usize));
        }
        if s == "qfThreadInfo" {
            let all = self.sorted();
            let r = if all.is_empty() { "l".to_string() } else { format!("m{}", all.iter().map(|(_, t)| format!("{:x}", t.ns)).collect::<Vec<_>>().join(",")) };
            return reply(io, &r);
        }
        if s == "qsThreadInfo" {
            return reply(io, "l");
        }
        if let Some(n) = s.strip_prefix("qThreadStopInfo") {
            let r = self.by_ns(hexnum(n) as i32).map_or("E10".into(), |t| self.stop_packet(t));
            return reply(io, &r);
        }
        if let Some(n) = s.strip_prefix("qThreadExtraInfo,") {
            let r = self.by_ns(hexnum(n) as i32).map_or(String::new(), |t| hex(thread_name(self.pid, t).as_bytes()));
            return reply(io, &r);
        }
        if let Some(n) = s.strip_prefix("qMemoryRegionInfo:") {
            let r = self.region_info(hexnum(n));
            return reply(io, &r);
        }
        if s == "qMemoryRegionInfo" {
            return reply(io, "OK");
        }
        if starts("qWatchpointSupportInfo") {
            return reply(io, "num:0;");
        }
        if starts("H") {
            if s.as_bytes().get(1) == Some(&b'g') && s.len() > 2 && !s[2..].starts_with('-') {
                if let Some(t) = self.by_ns(hexnum(&s[2..]) as i32) {
                    self.sel = t;
                }
            }
            return reply(io, "OK");
        }
        if starts("p") || starts("P") || starts("g") || starts("G") || starts("QSaveRegisterState") || starts("QRestoreRegisterState") {
            let (body, tid) = match s.find(";thread:") {
                Some(k) => (&s[..k], self.by_ns(hexnum(&s[k + 8..]) as i32)),
                None => (&s[..], Some(self.sel)),
            };
            let Some(tid) = tid.filter(|t| self.thr.get(t).is_some_and(|x| x.stopped || x.park.is_some())) else { return reply(io, "E10") };
            // a thread in Darling's handler: shown as it was, not changed
            let parked = self.thr[&tid].park.is_some();
            let Some(mut regs) = self.regs(tid) else { return reply(io, "E10") };
            let r = if body.starts_with('g') {
                hex(&regs)
            } else if let Some(n) = body.strip_prefix('p') {
                let n = hexnum(n) as usize;
                if n < NREGS {
                    hex(&regs[reg_off(n)..reg_off(n) + reg_size(n)])
                } else {
                    "E45".into()
                }
            } else if parked && !body.starts_with("QSaveRegisterState") {
                "E11".into()
            } else if let Some(v) = body.strip_prefix('G') {
                match unhex(v) {
                    Some(v) if v.len() >= REG_BYTES => {
                        regs.copy_from_slice(&v[..REG_BYTES]);
                        (if set_block(tid, &regs, true) { "OK" } else { "E11" }).to_string()
                    }
                    _ => "E11".into(),
                }
            } else if let Some(rest) = body.strip_prefix('P') {
                let (n, v) = rest.split_once('=').unwrap_or((rest, ""));
                let n = hexnum(n) as usize;
                match unhex(v) {
                    Some(v) if n < NREGS && v.len() == reg_size(n) => {
                        regs[reg_off(n)..reg_off(n) + v.len()].copy_from_slice(&v);
                        (if set_block(tid, &regs, n >= 34) { "OK" } else { "E11" }).to_string()
                    }
                    _ => "E11".into(),
                }
            } else if body.starts_with("QSaveRegisterState") {
                self.save_id += 1;
                self.saved.insert(self.save_id, (regs, syscallno(tid)));
                format!("{:x}", self.save_id)
            } else {
                match self.saved.remove(&hexnum(&body[22..])) {
                    Some((b, sys)) => {
                        let ok = set_block(tid, &b, true);
                        set_syscallno(tid, sys);
                        (if ok { "OK" } else { "E11" }).to_string()
                    }
                    None => "E12".into(),
                }
            };
            return reply(io, &r);
        }
        if p[0] == b'm' || p[0] == b'x' {
            let (a, n) = s[1..].split_once(',').map_or((0, 0), |(a, n)| (hexnum(a), hexnum(n)));
            if n == 0 {
                return reply(io, if p[0] == b'x' { "OK" } else { "" });
            }
            let b = self.read_mem(a, n.min(0x10000) as usize);
            if b.is_empty() {
                return reply(io, "E08");
            }
            if p[0] == b'm' {
                return reply(io, &hex(&b));
            }
            let mut r = Vec::with_capacity(b.len() + 16);
            for c in b {
                if matches!(c, b'#' | b'$' | b'}' | b'*') {
                    r.push(b'}');
                    r.push(c ^ 0x20);
                } else {
                    r.push(c);
                }
            }
            io.send(&r)?;
            return Ok(None);
        }
        if p[0] == b'M' || p[0] == b'X' {
            let Some(colon) = p.iter().position(|&c| c == b':') else { return reply(io, "E11") };
            let head = String::from_utf8_lossy(&p[1..colon]).into_owned();
            let (a, n) = head.split_once(',').map_or((0, 0), |(a, n)| (hexnum(a), hexnum(n) as usize));
            let data = if p[0] == b'M' { unhex(&String::from_utf8_lossy(&p[colon + 1..])) } else { Some(p[colon + 1..].to_vec()) };
            let r = match data {
                Some(d) if d.len() >= n => {
                    if n == 0 || self.write_mem(a, &d[..n]) {
                        "OK"
                    } else {
                        "E09"
                    }
                }
                _ => "E11",
            };
            return reply(io, r);
        }
        if let Some(rest) = s.strip_prefix("Z0,") {
            let a = hexnum(rest.split(',').next().unwrap_or(""));
            if self.bps.contains_key(&a) {
                return reply(io, "OK");
            }
            let orig = match self.internal.get(&a) {
                Some((_, o)) => *o,
                None => {
                    let mut o = [0u8; 4];
                    if self.t.read(a, &mut o) != 4 {
                        return reply(io, "E09");
                    }
                    o
                }
            };
            if !self.t.write(a, &BRK) {
                return reply(io, "E09");
            }
            self.bps.insert(a, orig);
            return reply(io, "OK");
        }
        if let Some(rest) = s.strip_prefix("z0,") {
            let a = hexnum(rest.split(',').next().unwrap_or(""));
            if let Some(o) = self.bps.remove(&a) {
                if !self.internal.contains_key(&a) {
                    self.t.write(a, &o);
                }
            }
            return reply(io, "OK");
        }
        if let Some(rest) = s.strip_prefix("_M") {
            let (n, perms) = rest.split_once(',').unwrap_or((rest, "rw"));
            let prot = perms.chars().fold(0u64, |p, c| p | match c {
                'r' => 1,
                'w' => 2,
                'x' => 4,
                _ => 0,
            });
            let r = match self.inject_syscall(222, &[0, hexnum(n), if prot == 0 { 3 } else { prot }, 0x22, u64::MAX, 0]) {
                Some(a) if (a as i64) > 0 => {
                    self.allocs.insert(a, hexnum(n));
                    format!("{a:x}")
                }
                _ => "E07".into(),
            };
            return reply(io, &r);
        }
        if let Some(rest) = s.strip_prefix("_m") {
            let a = hexnum(rest);
            let r = match self.allocs.remove(&a) {
                Some(n) => {
                    self.inject_syscall(215, &[a, n]);
                    "OK"
                }
                None => "E07",
            };
            return reply(io, r);
        }
        if s == "vCont?" {
            return reply(io, "vCont;c;C;s;S");
        }
        if starts("vCont;") || matches!(p[0], b'c' | b'C' | b's' | b'S') {
            let mut acts = HashMap::new();
            let mut dflt = Act::Hold;
            if let Some(list) = s.strip_prefix("vCont;") {
                for a in list.split(';').filter(|a| !a.is_empty()) {
                    let act = if a.starts_with('s') || a.starts_with('S') { Act::Step } else { Act::Cont };
                    match a.split_once(':') {
                        Some((_, t)) => {
                            acts.insert(hexnum(t) as i32, act);
                        }
                        None => dflt = act,
                    }
                }
            } else if p[0] == b'c' || p[0] == b'C' {
                dflt = Act::Cont;
            } else if let Some(t) = self.thr.get(&self.sel) {
                acts.insert(t.ns, Act::Step);
            }
            self.resume(&acts, dflt);
            return Ok(Some(After::Resume));
        }
        if p[0] == b'D' {
            reply(io, "OK")?;
            return Ok(Some(After::Detach));
        }
        if p[0] == b'k' {
            return Ok(Some(After::Kill));
        }
        reply(io, "")
    }

    fn session(&mut self, s: UnixStream) -> Result<()> {
        let mut io = Io { s, buf: vec![], noack: false };
        if !self.attached {
            self.attach_all()?;
        }
        self.stop_all();
        info!("debug: debugger attached to {} ({} threads)", self.nspid, self.thr.len());
        loop {
            // while lldb has the process stopped: its events, and Darling's signals for its threads
            while io.buf.is_empty() {
                if poll2(io.s.as_raw_fd(), self.sigfd.as_raw_fd(), 100).0 {
                    break;
                }
                self.events(0);
                self.darling_pending();
            }
            let Some(p) = io.packet()? else { break };
            let p = match p {
                Pkt::Interrupt => {
                    let r = self.report_stop(SIGSTOP_DARWIN);
                    io.send(r.as_bytes())?;
                    continue;
                }
                Pkt::Data(p) if p.is_empty() => continue,
                Pkt::Data(p) => p,
            };
            match self.handle(&mut io, &p)? {
                None => {}
                Some(After::Detach) => break,
                Some(After::Kill) => {
                    unsafe { libc::kill(self.pid, libc::SIGKILL) };
                    let _ = io.send(b"X09");
                    let end = Instant::now() + Duration::from_secs(5);
                    while self.exited.is_none() && Instant::now() < end {
                        self.events(100);
                    }
                    return Ok(());
                }
                Some(After::Resume) => match self.run(&mut io) {
                    Ran::Stopped(sig) => {
                        let r = self.report_stop(sig);
                        io.send(r.as_bytes())?;
                    }
                    Ran::Exited => {
                        let r = self.exited.clone().unwrap_or_else(|| "W00".into());
                        let _ = io.send(r.as_bytes());
                        return Ok(());
                    }
                    Ran::Closed => break,
                },
            }
        }
        self.detach_all();
        info!("debug: debugger detached from {}", self.nspid);
        Ok(())
    }

    /// --launch: the process waits in mldr for a tracer (X86SIM_A64_DEBUG=wait); runs it to dyld_sim's entry
    fn launch_hold(&mut self) -> Result<()> {
        self.attach_all()?;
        self.stop_all();
        let Some(n) = self.dyld.as_ref().and_then(|d| d.notifier) else { bail!("no dyld notifier in process {}", self.nspid) };
        self.add_internal(n, Internal::DyldNotifier);
        self.resume(&HashMap::new(), Act::Cont);
        let end = Instant::now() + Duration::from_secs(60);
        while !self.thr.values().any(|t| t.reason == Reason::Signal(SIGSTOP_DARWIN)) {
            if self.exited.is_some() || Instant::now() > end {
                bail!("process {} did not reach dyld_sim", self.nspid);
            }
            self.events(100);
        }
        self.stop_all();
        // the hold is what lldb is told on its first "?" (signal SIGSTOP), as with libarm64jit
        Ok(())
    }
}

enum After {
    Resume,
    Detach,
    Kill,
}

enum Pkt {
    Data(Vec<u8>),
    Interrupt,
}

struct Io {
    s: UnixStream,
    buf: Vec<u8>,
    noack: bool,
}

impl Io {
    fn fill(&mut self) -> std::io::Result<bool> {
        let mut b = [0u8; 65536];
        let n = self.s.read(&mut b)?;
        self.buf.extend_from_slice(&b[..n]);
        Ok(n > 0)
    }

    /// The next packet (None: the connection closed)
    fn packet(&mut self) -> Result<Option<Pkt>> {
        loop {
            while let Some(&c) = self.buf.first() {
                match c {
                    b'+' | b'-' => {
                        self.buf.remove(0);
                    }
                    0x03 => {
                        self.buf.remove(0);
                        return Ok(Some(Pkt::Interrupt));
                    }
                    b'$' => break,
                    _ => {
                        self.buf.remove(0);
                    }
                }
            }
            if let Some(end) = self.buf.iter().position(|&c| c == b'#') {
                if self.buf.len() >= end + 3 {
                    let raw: Vec<u8> = self.buf[1..end].to_vec();
                    self.buf.drain(..end + 3);
                    if !self.noack {
                        self.s.write_all(b"+")?;
                    }
                    let mut p = Vec::with_capacity(raw.len());
                    let mut i = 0;
                    while i < raw.len() {
                        if raw[i] == b'}' && i + 1 < raw.len() {
                            p.push(raw[i + 1] ^ 0x20);
                            i += 2;
                        } else {
                            p.push(raw[i]);
                            i += 1;
                        }
                    }
                    return Ok(Some(Pkt::Data(p)));
                }
            }
            if !self.fill()? {
                return Ok(None);
            }
        }
    }

    /// While running: Some(true) for an interrupt, Some(false) for anything else, None when the connection closed
    fn interrupt(&mut self) -> Option<bool> {
        match self.fill() {
            Ok(true) => {}
            _ => return None,
        }
        if let Some(k) = self.buf.iter().position(|&c| c == 0x03) {
            self.buf.drain(..=k);
            return Some(true);
        }
        self.buf.retain(|&c| c != b'+');
        Some(false)
    }

    fn send(&mut self, p: &[u8]) -> std::io::Result<()> {
        let sum = p.iter().fold(0u8, |a, &c| a.wrapping_add(c));
        let mut out = Vec::with_capacity(p.len() + 4);
        out.push(b'$');
        out.extend_from_slice(p);
        out.extend_from_slice(format!("#{sum:02x}").as_bytes());
        self.s.write_all(&out)
    }
}

fn hex(b: &[u8]) -> String {
    b.iter().map(|c| format!("{c:02x}")).collect()
}

fn unhex(s: &str) -> Option<Vec<u8>> {
    let s = s.trim();
    if !s.len().is_multiple_of(2) {
        return None;
    }
    (0..s.len()).step_by(2).map(|i| u8::from_str_radix(&s[i..i + 2], 16).ok()).collect()
}

fn hexnum(s: &str) -> u64 {
    let end = s.find(|c: char| !c.is_ascii_hexdigit()).unwrap_or(s.len());
    u64::from_str_radix(&s[..end], 16).unwrap_or(0)
}

/// `x86sim ctl gdbstub PID SOCKET [--launch]`: serves the process until it ends (debug.rs starts it)
pub fn serve(pid: i32, sock: &Path, launch: bool) -> Result<()> {
    let mut st = Stub::new(pid)?;
    if launch {
        st.launch_hold()?;
    }
    let tmp = sock.with_extension(format!("tmp{}", std::process::id()));
    let _ = std::fs::remove_file(&tmp);
    let l = UnixListener::bind(&tmp).with_context(|| format!("bind {}", tmp.display()))?;
    use std::os::unix::fs::PermissionsExt;
    std::fs::set_permissions(&tmp, std::fs::Permissions::from_mode(0o600))?;
    std::fs::rename(&tmp, sock)?;
    let pidfd = crate::boot::proc::pidfd(pid as u32)?;
    info!("debug: stub for {} (Linux pid {pid}) on {}", st.nspid, sock.display());
    let r = (|| -> Result<()> {
        loop {
            if st.exited.is_some() {
                return Ok(());
            }
            let (conn, gone) = poll2(l.as_raw_fd(), pidfd.as_raw_fd(), if st.attached { 200 } else { -1 });
            if st.attached {
                // held (--launch) until lldb comes: the process's events still come in, and Darling's signals
                st.events(0);
                st.darling_pending();
            }
            if gone && !st.attached {
                return Ok(());
            }
            if conn {
                let (s, _) = l.accept()?;
                st.session(s)?;
            }
        }
    })();
    st.detach_all();
    let _ = std::fs::remove_file(sock);
    r
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn registers_as_debugserver_names_them() {
        assert_eq!(reg_off(32), 256);
        assert_eq!(reg_off(33), 264);
        assert_eq!(reg_off(34), 268);
        assert_eq!(reg_off(67), 784);
        assert_eq!(REG_BYTES, 788);
        assert_eq!(reg_info(29), "name:fp;alt-name:x29;bitsize:64;offset:232;encoding:uint;format:hex;set:General Purpose Registers;ehframe:29;dwarf:29;generic:fp;");
        assert_eq!(reg_info(0), "name:x0;alt-name:arg1;bitsize:64;offset:0;encoding:uint;format:hex;set:General Purpose Registers;ehframe:0;dwarf:0;generic:arg1;");
        assert_eq!(reg_info(34), "name:v0;bitsize:128;offset:268;encoding:vector;format:vector-uint8;set:Floating Point Registers;ehframe:64;dwarf:64;");
        assert_eq!(reg_info(68), "E45");
    }

    #[test]
    fn signals_get_darwin_numbers() {
        assert_eq!(darwin_sig(libc::SIGBUS), 10);
        assert_eq!(darwin_sig(libc::SIGSTOP), 17);
        assert_eq!(darwin_sig(libc::SIGSEGV), 11);
        assert_eq!(darwin_sig(libc::SIGSYS), 12);
    }

    #[test]
    fn hex_round_trip() {
        assert_eq!(hex(b"ok"), "6f6b");
        assert_eq!(unhex("6f6b"), Some(b"ok".to_vec()));
        assert_eq!(hexnum("1f;thread:2"), 0x1f);
    }
}
