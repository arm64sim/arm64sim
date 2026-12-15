//! arm64sim: x86sim ctl gdbstub / sampler, the debug stub and profiler of a natively run simulator process (core
//! native/). Started by debug.rs and profile.rs on an arm64 host, not by hand.
use anyhow::Result;
use x86sim_core::exit::fail;

/// x86sim ctl gdbstub PID SOCKET [--launch]
pub fn gdbstub(a: Vec<String>) -> Result<i32> {
    let (Some(pid), Some(sock)) = (a.first().and_then(|p| p.parse::<i32>().ok()), a.get(1)) else { return Err(fail(2, "usage: x86sim ctl gdbstub PID SOCKET [--launch]")) };
    let launch = a.iter().any(|x| x == "--launch");
    #[cfg(target_arch = "aarch64")]
    return x86sim_core::native::gdbstub::serve(pid, std::path::Path::new(sock), launch).map(|_| 0);
    #[cfg(not(target_arch = "aarch64"))]
    {
        let _ = (pid, sock, launch);
        Err(fail(1, "x86sim ctl gdbstub: for arm64 hosts (libarm64jit has its own)"))
    }
}

/// x86sim ctl sampler PID RAW PERIOD_US MAX_S [UDID]
pub fn sampler(a: Vec<String>) -> Result<i32> {
    let num = |i: usize| a.get(i).and_then(|v| v.parse::<u32>().ok());
    let (Some(pid), Some(raw), Some(period), Some(max)) = (a.first().and_then(|p| p.parse::<i32>().ok()), a.get(1), num(2), num(3)) else {
        return Err(fail(2, "usage: x86sim ctl sampler PID RAW PERIOD_US MAX_S [UDID]"));
    };
    let udid = a.get(4).cloned().unwrap_or_default();
    #[cfg(target_arch = "aarch64")]
    return x86sim_core::native::sampler::run(pid, std::path::Path::new(raw), period, max, &udid).map(|_| 0);
    #[cfg(not(target_arch = "aarch64"))]
    {
        let _ = (pid, raw, period, max, udid);
        Err(fail(1, "x86sim ctl sampler: for arm64 hosts (libarm64jit has its own)"))
    }
}
