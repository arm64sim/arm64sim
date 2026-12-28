# Arm64Sim: x86Sim on arm64 Linux hosts

Arm64Sim is x86Sim for arm64 Linux hosts (Apple silicon under Asahi Linux first). It follows x86Sim closely. This file
holds what is specific to the fork: how it runs, what differs from an x86-64 host, what is known missing, and how to
take x86Sim's updates.

## How it runs

The simulator runtimes are arm64 code. An x86-64 host translates them (libarm64jit, its AOT image and JIT cache). An
arm64 host runs them natively under Darling's aarch64 build:

- Darling's dyld starts each simulator program. dyld_sim maps the runtime's shared cache at 0x1C0000000 and binds the
  host's libsystem_kernel, libsystem_platform and libsystem_pthread (Darling's arm64 builds).
- Everything else stays as on x86-64: launchd_sim and its jobs, x86Sim's guest services (`host/`), the hub, the CLI,
  MCP, pools, jetsam, Metal through mtlvk and metal2vulkan.

## What differs from an x86-64 host

| What | Where | Why |
|---|---|---|
| No translator: the boot's AOT upkeep, the hub's automatic pre-translate, the install-time app tier and the AOT lines of `x86sim check` are off. A pre-translate run is refused ("nothing to pre-translate"), and the hub offers none: no Pre-translate in the sidebar (the page, opened directly, says it isn't needed), no Setup step for it (the later ones move up), no Pre-translate buttons on Versions or a device's page | core `aot::TRANSLATED` (`cfg!(target_arch = "x86_64")`), `aot::build`, `share/hub/aot.rs`; the hub state's `aot.native` for the page | Native code has nothing to translate. Its builders can't run either: a run failed with "only 0 of N chunks finished" |
| Darwin TSD reads (`mrs TPIDRRO_EL0`, which reads 0 on Linux) are rewritten when they fault | darling-xnu `sigexc.c` (`rewrite_arm64_tsd_fault`); mldr `tsd_rewrite.h` for the main image and dyld | Code dyld_sim maps is rewritten lazily, at its first fault |
| `executable_boothash` in apple[] | mldr `stack.c` | iOS 27's libmalloc traps launchd_sim without it |
| A simulator program's Linux task is named after it | mldr `mldr.c` (`LC_BUILD_VERSION` platform) | The launch check and jetsam find launchd_sim, SpringBoard, ... by name |
| Host pages (16 KB) instead of 4 KB | darling-xnu mincore, madvise, vm_protect, OOL frees, `hw.pagesize`; darlingserver `memory.c`; mtlvk `conn.rs` `page()`; metalhostd and simshim code patches | Asahi's kernel uses 16 KB pages. `getpagesize()` said 4096 while `vm_page_size` said 16384, and an mprotect from a 4 KB boundary fails: on tvOS metalhostd's Metal patch failed and no frame was drawn |
| Mappings darlingserver makes in a task go below Darwin's arm64 limit | darling-xnu `__darling_mmap_place_low` | Linux places them near 2^48; vm_region refused them and CoreAnimation dropped commits (no icons or app content) |
| No thread-group asserts in the bank code | darlingserver `bank.c` | XNU has thread groups on ARM; darlingserver has none |
| Guest shims make Linux syscalls with arm64 numbers (`svc #0xffe9`) | `host/{simfb,simshim,openurl,fseventsd}` for iOS, tvOS, watchOS and visionOS; libarm64jit maps them on x86-64. Natively they are in the trapped range (next rows), and `emulate_darwin_svc` makes the call for them (any `svc` but `#0x80` is a Linux call) | An arm64 kernel runs the instruction as it is. They are rare (simfb: one futex wake a frame), so the trap costs nothing measurable |
| File watches (`EVFILT_VNODE`) work | darling-xnu `base.c` `__linux_syscall` (variadic, as declared); libkqueue `vnode.c` (each architecture's inotify numbers) | Darwin's arm64 ABI passes variadic arguments on the stack, and libkqueue used x86-64's numbers. Every watch failed with EINVAL, so no process got a memory warning (`x86sim memwarn`, jetsam) |
| A Darwin `svc #0x80` anywhere in a simulator program (the shared cache's IOKit `iokit_user_client_trap`, an app's own, x86sim#264) is answered as XNU would: BSD calls with the carry flag, `pipe`'s two descriptors, Mach traps, the fast time traps (-3, -4), `sigprocmask` / `__pthread_sigmask` on the caller's mask | mldr `trap_darwin_svc` (a seccomp filter on [0x100000000, 0x1000000000): the executable, the cache, Darling's Mach-O libraries) and `map_svc_trampoline`; darling-xnu `sigexc.c` `emulate_darwin_svc` | An arm64 kernel would run it as Linux syscall x8. libarm64jit does the same on x86-64 (`h_xnu_syscall`). A filter outlives `execve`, so Darling's own Linux calls (`linux-syscall.S`, the signal restorer, the cancelable window) run from a page mldr maps at a fixed address, 0xFFFF0000 (`svc_trampoline.h`), outside the range |
| `DYLD_SHARED_CACHE_DIR` in the device's environment | core `mksimdevice.rs` | CoreSimulator sets it; libarm64jit adds it on x86-64. logd_helper needs it to harvest the cache's strings (`log show`) and mldr to reserve the cache's range |
| An app's own `DYLD_*` (`X86SIM_A64_GENV_<NAME>`) reaches it as `NAME` | mldr `apply_guest_env` | libarm64jit does it on x86-64. launchd_sim forces the device's `DYLD_INSERT_LIBRARIES` on every job; without this, `x86sim launch --env`, simctl launch's environment and `x86sim test`'s injection never arrived |
| `mach_vm_map`'s alignment mask is honoured on the MIG path | darlingserver `memory.c` (`x86sim_vm_map_external`) | libarm64jit aligns the mapping first on x86-64. JavaScriptCore's structure heap (512 MB, 512 MB-aligned) asserted: Safari and every WKWebView died with SIGTRAP at their first web view |
| A crash of a simulator program is recorded with its registers and backtrace | darling-xnu `sigexc.c` (`sigexc_crashlog`, just before a signal's default action); core `appstate.rs` labels the reason "crash", not "translator" | libarm64jit writes the record on x86-64; the same file (`$X86SIM_A64_LOG/<program>.<pid>.log`) and lines, so `x86sim logs`, `app-state` and `capture` read it as they are |
| `host/simhost/simhost` is universal (x86_64 + arm64) | `build/mac-build-simhost.sh` | It runs on the host under Darling |
| Honeykrisp's `hk_enable_vertex_pipeline_stores_atomics` | mtlvk `gpus.rs` | metal2vulkan's floor needs vertexPipelineStoresAndAtomics |
| The Processor check accepts arm64 with the features the runtimes use | core `setup.rs` | |

## Tested

MacBook Pro M1 Pro, Fedora Asahi (kernel 7.3, 16 KB pages), Mesa 26.2.8 (Honeykrisp), 27.2 runtimes:

- iOS (iPhone 17 Pro): boots to its home screen; the home screen, Settings and Photos draw on the GPU through Metal.
  A first boot stopped at 10 s or at 40 s boots normally the next time.
- tvOS (Apple TV 4K), watchOS (Apple Watch SE 3) and visionOS (Apple Vision Pro): each boots to its home screen, watch
  face or room.
- `mtlvk selftest` and `selftest-compute` pass on the GPU, and every GPU buffer is shared by udmabuf (none copied).
- `x86sim log show` decodes the shared cache's messages; launchd's job run times are right.
- Safari opens a page (example.com). `x86sim memwarn` reaches SpringBoard and the daemons that watch for it.
- Darling's modes: rootless (a dev build, `DARLING_ROOTLESS=1`) and userns (the AppImage's default: uid 0 in a user
  namespace, every capability in it). `tests/arm64/native.sh` passes in both.

## Checked and not a gap

- Reads of the hardware counter. All 35 in iOS 27.2's shared cache are accounted for. WTF's ApproximateTime (JavaScriptCore,
  25) calibrates the counter against mach time and scales it by `CNTFRQ_EL0`, so it agrees with `mach_absolute_time` on
  any counter frequency. VFX's 10 read the counter only when the commpage's `USER_TIMEBASE` asks for it, and Darling
  leaves that 0, so VFX calls the mach clock instead. After a host suspend, a process's ApproximateTime runs ahead of
  mach time by the time suspended, as it does on a device that slept.
- runningboardd's `memorystatus_control error: MEMORYSTATUS_CMD_CONVERT_MEMLIMIT_MB(...) returned -1 22`. Apple's
  Simulator logs it too: the simulator runs on the Mac's kernel, and XNU compiles that command (and the other jetsam
  ones) only with `CONFIG_JETSAM`, which iOS's kernel config has and macOS's (`MASTER.arm64.MacOSX`, `MASTER.x86_64`)
  doesn't (xnu-12377). Darling's `memorystatus.c` fails it on purpose; an answer of 0 read as a 0 MB limit.

## Fixed on both architectures

These changes also fix x86-64 hosts and are candidates for upstream:

- Rusage times are in mach units on mach time's clock, and an exited job has its exit time. launchd logged "ran for
  12297698399586ms". (darling-xnu `proc_info.c`)
- The hub no longer shows a stopped phone as starting: the boot it started is reaped, and a zombie is not counted as a
  phone's process. (core `instance.rs`)
- libdispatch's `kevent delete: "No such file or directory"`, ~75 per boot (geod, cloudd, every Network.framework
  connection): a source's deferred `EV_DELETE` arrives after its cancel handler closed the descriptor, and libkqueue
  had already deleted the knote at close. It now keeps knotes added with `EV_VANISHED` until their `EV_DELETE`, as
  XNU's `knote_fdclose` does (libkqueue `knote_fdclose`).
- iosurfaced's "BUG in libdispatch client: mach_recv, monitored resource vanished before the source cancel handler
  was invoked", once a boot: freeing a surface destroyed its Mach port while the port's no-senders source was still
  being cancelled. The receive right now goes in the source's cancel handler. (`host/iosurfaced`)
- libdispatch's `kevent delete: "No such file or directory"` for timers and Mach port replies, about one every two
  boots (runningboardd, assistantd, axassetsd, siriinferenced), and the SIGSEGVs that came with them in
  `_dispatch_kevent_mach_msg_recv` and `_dispatch_mach_reply_unregister`, about one boot in three (assistant_cdmd,
  siriinferenced, assistantd). Darling's workqueue emulation takes events out of libkqueue before a thread gets them,
  so libkqueue had already forgotten knotes XNU still has: a one-shot timer whose event waits for a thread or on a
  busy workloop, and a Mach reply whose delete is deferred until its last event. A delete now gets XNU's answer for
  them (it succeeds and drops the event, or EINPROGRESS until the thread handled it). That last event's message, in
  the receive buffer of a knote libkqueue freed, is copied for the thread and freed as it returns its batch.
  (darling-xnu `kevent_qos.c`, `workq_kernreturn.c`; libkqueue `kevent.c`) x86Sim has since fixed that buffer its
  own way (x86sim#375, libkqueue `machport.c`: the buffer outlives its knote in a ring of 64); both are in the fork.
- System sounds (`AudioServicesPlaySystemSound`: the UI's sounds, the lock sound, apps' short sounds) were silent on
  iOS, watchOS and visionOS: their server, `systemsoundserver-simd`, was only in tvOS's job list. It is in all four
  now. (core `boot/jobs.rs`) x86Sim has since made the iOS part of this fix itself (e96bd9dce); watchOS and visionOS
  are the fork's.
- Xcode.xip's signature check failed on Fedora and RHEL ("Apple's signature over the .xip doesn't match: pkeyutl:
  Can't set parameter "digest:sha1""): their crypto policy refuses SHA-1 signature digests, and Xcode releases are
  signed with one. The check now recovers what the signature signs (`pkeyutl -verifyrecover`, which takes no digest)
  and compares it whole with the expected DigestInfo, RFC 8017's own way to verify it; a wrong digest or a damaged
  signature still fails. (core `account.rs` `verify_xip`)
- The build scripts' Swift (`build/linux-swiftc.sh`'s `sdks/swift-<V>`, the shims script's `llvm-nm` fallback) follows
  `tools/dev/swift-version`, the Swift `x86sim dev setup swift` installs (6.4.3), instead of a 6.4.2 of their own.
- The Linux build finds `dsymutil` where Debian and Ubuntu's `llvm-<N>` packages put it, as `dsymutil-<N>`
  (`build/linux-bin/dsymutil`: clang's version, else the newest). `tests/lldb/build-app.sh` stopped at "dsymutil:
  not found" without their `llvm` package.

## arm64jit parity

libarm64jit is more than a translator: it answers some of what the guest sees (system calls, Mach traps, dyld and
the shared region, signals) and adds features (crash records, a debugger, a profiler). Each of those needs the same on
the native path, in the layer that owns it. Reviewed up to x86Sim **`<reviewed>` = 2a75af19** (the whole of
libarm64jit at the fork's base, 973c9fd36, then 7e220274 and 40304c82; then ad9e218c and a264b09e; then 736eebb5 and
1443b6b8; then 8ec3d964; then 953bf735; then 5508985e and cf2658a7; then 0b4214c0, 664721ce, 8eaa6de8, 2a606550, 42948ef7, 9326d561, f917261b and d188bbb3; none from there to bc63ea8c; then, up to 2a75af19, 7ef859be, e9aa53b4, 94760330 and its follow-ups, 0dec97eb, 3a2f5305, 66374382 and the audio and clock commits: rows below; the rest of that range is the translator's own speed and code); "Keeping up with x86Sim" step 3 moves it.

| libarm64jit | Native | Where |
|---|---|---|
| Translation, AOT image, JIT cache, `translator.conf`, its knobs; the translator's speed and the profile line's translation CPU time (x86Sim ad9e218c); how often a process saves its JIT cache (1443b6b8); the JIT cache's codegen version (953bf735: 0x4c for dynarmic's update); dyld_sim's `findImageMappedAt` answered from a segment index ("Perf 23", 8ec3d964: the guest's walk over every loader was ~7% of SpringBoard's CPU translated); `DYLD_SHARED_REGION=private` for an AOT-placed executable, whose slid `__PAGEZERO` libarm64jit leaves unmapped (736eebb5); its guest heap (`gheap.cpp`), which zeroes freed blocks (probe `gheapzero`); its FEAT_FP16 interpreter's conversions (0b4214c0), its guest heap's double-free check (664721ce), where its diagnostics go (f917261b), its vendored astcenc (d188bbb3), its build and install (9326d561, 42948ef7) | Not needed: the code runs natively (dyld_sim's own walk, as on a Mac), with Apple's libmalloc, which doesn't zero them (a Mac's simulator fails 35 of `gheapzero`'s checks; `native.sh` skips it) | core `aot::TRANSLATED` |
| dyld_sim's stat and open of a cached image's path answer ENOENT ("Perf 1", `X86SIM_A64_DYLD_HIDE_CACHED`), so dyld keeps the cache's copy of the frameworks `cachefw` extracts; not for a cache that records its images' inode and mtime (x86Sim a264b09e: iOS 26.0-26.3, built by dyld-1323's builder) | Not done: dyld_sim sees those files, as on a Mac where they exist. Whether it then counts them as overridden cached dylibs (libarm64jit: that turns off libswiftCore's precomputed conformance tables in every process) is not measured yet | (none); core `cachefw.rs` extracts the files |
| TSD reads (`mrs TPIDRRO_EL0`) | Rewritten at their first fault | darling-xnu `sigexc.c`, mldr `tsd_rewrite.h` |
| Guest `svc #0x80` (`h_xnu_syscall`, x86sim#264), with `h_sigmask` and the time traps | Same answers | mldr seccomp filter + trampoline page; darling-xnu `emulate_darwin_svc` (probe `rawsvc`) |
| Shims' `svc #0xffe9` Linux calls (`kLinuxA64Svc`) | Made by the SIGSYS handler, with the caller's signal mask (a blocking read can be interrupted) | darling-xnu `emulate_darwin_svc` (probe `linuxsvc`) |
| `geteuid()` 501 for libAccessibility's own calls and in fileproviderd (`h_geteuid`) | Same: libAccessibility's `__TEXT` from the cache's image list, the caller from the frame chain; `X86SIM_A64_AX_EUID` overrides the 501 (0: Darling's answer) | darling-xnu `geteuid.c` (probe `axprefs`: 12 reads in 0.03 s; 11.3 s with the phone booted with `X86SIM_A64_AX_EUID=0`) |
| An app gives up CAP_DAC_OVERRIDE, CAP_DAC_READ_SEARCH, CAP_FOWNER (`drop_dac_caps`, x86sim#297) | Same, before the app's first instruction; `X86SIM_A64_DAC_CAPS=1` keeps them | mldr `drop_dac_caps` (probe `daccaps`, userns mode) |
| `shared_region_check_np` answers the simulator cache's base (`h_shared_region_check`, x86Sim 40304c82) | Same: the lowest mapping of the cache file, checked for `dyld_v1` | darling-xnu `shared_region_check_np.c` (probes `rawsvc`, `cacherange`) |
| iOS 26 runtimes (x86Sim 7e220274): the cache's range from 0x180000000 kept free | Same (tvOS's, watchOS's and visionOS's caches are there too): mldr reserves 0x180000000 to 0x2C0000000. The rest is translator-only: its stub dylibs' `minos`, its `objc_msgSend` cache, its dyld_sim and `_collecting_in_critical` patches. An iOS 26 runtime itself isn't tried natively yet | mldr `SIM_SHARED_REGION_BASE` (probe `cacherange`) |
| `MADV_FREE` / `MADV_FREE_REUSABLE` drop the pages | Same: Linux `MADV_FREE`, then `MADV_DONTNEED` on the whole pages inside | darling-xnu `madvise.c` |
| The `open_dprotected_np` family and `guarded_open_np`: EFAULT for a path it can't read (`h_path_efault`); `openat_dprotected_np` exists (`h_openat_dprotected`) | Same | darling-xnu `openat.c`, `stub.c`, `guarded_open_np.c`, `open_dprotected_np.c` (probe `dprotfault`) |
| `thread_get_state` of a running thread; the unified `ARM_THREAD_STATE` flavour | Same: the thread is held, waited for and read, then released; the unified flavour has its header | darlingserver `thread.c`, `misc.c` (probes `getstaterun`, `gcsuspend`, `sigctxgc`) |
| A crash record, with dyld's and `abort_with_payload`'s reason | Same file and lines | darling-xnu `sigexc.c` (`sigexc_crashlog`, `sigexc_crashlog_abort`), `abort_with_payload.c` (probe `crashsig`) |
| A converted signal's `si_signo` (Darwin's number) | Same | darling-xnu `sigaction.c` |
| A guest SIGUSR1 left at `SIG_DFL` ends the process (x86Sim 5508985e, #672: libarm64jit's memlog handler took it); only the tools' SIGUSR1, queued with their value, is the translator's | Same: no translator handler natively, Darling's default action applies; `x86sim debug` / `profile` use ptrace and perf events, not SIGUSR1 | (none; probe `usr1dfl`) |
| Pointer authentication as an arm64 (not arm64e) process on Apple silicon (x86Sim cf2658a7, #676): address keys off, so `PAC*` / `AUT*` leave the pointer unchanged (a wrong modifier too) and `RETAA`, `BLRAA`, `LDRAA` act as their plain forms | **Differs** (Known gaps): Linux's per-process keys stay on, so signing changes the pointer and a wrong modifier faults; code that signs and authenticates its own pointers (`-mbranch-protection=standard`) runs the same. mldr turns the keys off only for arm64e or with Darling's `DisablePointerAuthentication` | mldr `maybe_disable_ptrauth` (probe `pauth`) |
| Apps' `DYLD_*` (`X86SIM_A64_GENV_`), `DYLD_SHARED_CACHE_DIR` | Same | mldr `apply_guest_env`; core `mksimdevice.rs` |
| `task_suspend` / `task_suspend2` of the own task through another name than `mach_task_self_` (a read port from `task_read_for_pid` of itself) are refused, KERN_FAILURE (x86Sim 8eaa6de8): Dyld.framework's scavenger, which CoreSymbolication's `CSSymbolicatorCreateWithPid(getpid())` and Kotlin/Native's stack traces reach, suspended its own process for good; `TASK_DYLD_INFO` for any name of the own task | Same: libsystem_kernel's `task_suspend` and `task_suspend2` refuse it before the MIG stubs; `TASK_DYLD_INFO` is darlingserver's answer per task, Darling's dyld's list | darling-xnu `libsyscall/mach/task.c` (probe `cssymself`: froze before, returns in 0.01 s) |
| The dyld atlas (compact image info) in `TASK_DYLD_INFO`'s struct, which the host dyld keeps on a Mac (x86Sim 2a606550, `atlas.cpp`; `X86SIM_A64_ATLAS`): CoreSymbolication finds owners in the shared cache (UIKitCore, libsystem_malloc) | **Differs** (Known gaps): no atlas. CoreSymbolication finds the program's own images through the image list, but no owner for an address in the shared cache | (none; probe `cssymself` prints the owners) |
| `x86sim debug`: the gdb stub lldb attaches to (`gdbstub.cpp`), `X86SIM_A64_DEBUG=wait` for `--launch` | Same packets and answers, from outside with ptrace; mldr waits for the tracer at `wait`. No hardware watchpoints (0 slots, as libarm64jit reports) | core `native/gdbstub.rs` (`x86sim ctl gdbstub`), mldr; "Debugging and profiling" |
| `x86sim profile`: the sampler (`prof.cpp`) | Same raw file, from perf events on each thread | core `native/sampler.rs` (`x86sim ctl sampler`); "Debugging and profiling" |
| `dyld_shared_cache_file_path()` is the cache's path, not NULL (x86Sim 7ef859be, x86sim#946: CloudKit's cloudd ended at every start on iOS 26.5) | Same: opening a `dyld_sim_shared_cache_*` file remembers its ID for `fsgetpath` | darling-xnu `openat.c` `remember_shared_cache` (probe `cachepath`) |
| CoreAudio's entries redirected to libsimaudio by the translator, from a table the shim hands over with `svc #0xffe8` (`audio.cpp`) | The fork's libsimaudio keeps `__interpose` tuples, made from the same `entries.h`; dyld does it. Natively that `svc` would be a Linux call, and there would be no sound | `host/simaudio/simaudio.c`, `build/mac-build-arm64-shims.sh` |
| `x86sim clock`: a slowed clock for the whole device (`X86SIM_A64_CLOCK`) | **Differs** (Known gaps): refused | core `clock.rs`, `mksimdevice.rs` |
| A signal's handler runs although its thread waits in a system call (x86Sim 94760330, 750b3ece, e594b221, ca5977ee) | Same without any work: Linux delivers it to the native thread. **Differs** for `sem_wait` and `__ulock_wait` under `SA_RESTART` (Known gaps) | (none; probes `sigblock`, `sigpause`, `sigjmp`) |
| `__ulock_wait2` waits until its deadline (x86Sim 0dec97eb); freeing out-of-line data takes no neighbour with it (3a2f5305); key destructors in XNU's order (66374382) | Same without any work: one clock, Darling's own frees and libpthread | (none; probes `clockprobe`, `oolfree`, `tsdorder`) |
| xpcproxy_sim runs without the injected libraries (x86Sim e9aa53b4; `X86SIM_A64_PROXY_INSERT`) | **Not done** (Known gaps) | (none; probe `proxyinsert`) |
| The process's image list starts with its main executable (libarm64jit's copy of `dyld_all_image_infos`) | Same, in Darling's dyld's own list: lldb finds the program, `task_info(TASK_DYLD_INFO)` readers too | Darling dyld `dyld2.cpp` `useSimulatorDyld` (probe `dyldinfo`) |
| An app held for lldb or stopped at a breakpoint can still be ended, suspended or reinstalled (libarm64jit's stub is inside the process: Darling's signal handlers still run) | Same: the stub lets a stopped thread run Darling's handler and stops it again where it comes back | core `native/gdbstub.rs` (`park`); check `tests/arm64/debughold.sh` |

### Probes

**Every fix to the native path comes with a probe**, as every libarm64jit fix does in x86Sim: a small simulator program
in `tests/arm64` that shows the issue and fails without the fix. A fix ported from x86Sim usually brings x86Sim's own
probe; one found here, or one x86Sim has no probe for, gets a new one. The convention is x86Sim's:

- `tests/arm64/<name>.c` (or `.m`, `.swift`), its header saying what it checks, the issue, and the run command. One line
  per check, `ok` or `BAD`; the exit status is the number of BAD lines.
- A line in `build/mac-build-arm64-tests.sh` (the fork's probes in a block of their own at its end); built on Linux and
  committed with the `.sim` it builds.
- Checked both ways before it is committed: it fails without the fix, passes with it (a switch that turns the fix
  off, like `X86SIM_A64_AX_EUID=0`, shows the first; otherwise the build before the fix). When the fix only matters in
  one Darling mode (uid 0: the userns mode), run it there; the probe says when it has nothing to check.
- Its row in the table above names it, and `tests/arm64/native.sh` runs it with the rest.

A fix in one of x86sim's own host-side pieces for the native path (the debug stub, the sampler) can't be shown by a
guest program. It gets a check script instead, `tests/arm64/<name>.sh PHONE`, with the same header, `ok`/`BAD` lines
and exit status, checked both ways in the same way (`debughold.sh`). native.sh runs only the `.sim` probes.

`tests/arm64/native.sh PHONE [PROBE...]` runs every probe on an iOS phone and compares each exit status with the native
result. Three are known gaps ("Known gaps": `procident`, `proxyinsert`, `sigblock`). Every other one passes, except for results that are the hardware's or another platform's (native.sh expects them): `hello` exits 7 on purpose; `icstress` gets
SIGILL for `ic iallu`, which EL0 may not run (a device does the same); its `-tvos`, `-watchos` and `-xros` builds need
that platform's phone; `memshare`'s 4 KB `MAP_FIXED` fails on 16 KB pages, as on a Mac; `stackovf` dies of SIGBUS at
the guard page; `threadstack`'s sizes are 12 KB above what it asks, Apple's `PTHREAD_T_OFFSET` (libpthread keeps the
`pthread_t` there), as on a device; `crashsig`'s `align` case returns because this CPU doesn't fault unaligned
accesses. `shimrebind` takes libsimshim's guest path (`/Volumes/SystemRoot/<repo>/host/simshim/arm64/compat/libsimshim.dylib`).

## Debugging and profiling

x86Sim builds its debugger stub and sampler into libarm64jit. Natively there is no translator, so `x86sim debug` and
`x86sim profile` run x86sim's own, from outside the process; everything above them (debug.rs, profile.rs, the MCP
tools, the hub's Profile button) is x86Sim's, unchanged.

- **Debugger:** `x86sim ctl gdbstub PID SOCKET` (core `native/gdbstub.rs`), started by debug.rs on the socket
  libarm64jit's stub uses. It speaks the same gdb-remote dialect with ptrace: every thread seized, breakpoints written
  as `brk #0` and removed on detach, single steps with `PTRACE_SINGLESTEP`, Darling's own signals (SIGSYS for a
  trapped `svc`, the trap and TSD rewrites) passed on without a stop, the program's faults reported as Mach
  exceptions. `--launch` starts the app with `X86SIM_A64_DEBUG=wait`, and mldr holds it before dyld until the stub is
  attached (30 s at most), as libarm64jit does.
- **Darling's signals for a stopped thread:** Darling suspends a thread, calls into it from its server and
  synchronizes restartable ranges with signals 34 to 36, and waits for the thread's handler. A stopped tracee doesn't
  run it, so the stub lets the thread run that handler, with a breakpoint where it comes back (its pc, and the `svc`
  before it when the system call it stopped in restarts), and lldb is shown the thread as it was meanwhile. Without
  this, ending, suspending or reinstalling an app held for lldb or stopped at a breakpoint waited forever.
- **Profiler:** `x86sim ctl sampler PID RAW PERIOD_US MAX_S` (core `native/sampler.rs`) opens a perf event on each
  thread (user-mode task clock, allowed at the default `perf_event_paranoid` 2) and takes the call chain the kernel
  walks along the frame pointers, plus the link register. It writes prof.cpp's raw format, so profile.rs reads it as
  is. Darling's own libraries (`/usr/lib/system/libsystem_kernel.dylib`, ...) are symbolicated from Darling's tree, and
  the Linux code below every thread (mldr, Darling's Linux side) is `[Darling: Linux side]`.
- **Which lldb:** the Swift toolchain's, as on x86-64 (`x86sim dev setup lldb`, or the first `x86sim debug`). Its
  private Python (python-build-standalone) is pinned for aarch64 too (`swiftlldb.rs` `PBS_AARCH64`, with a test that
  every x86-64 pin has one). Ubuntu's libxml2 and ICU, which only swift.org's Ubuntu 24.04 build lacks on newer
  distributions, are still x86-64 only (`[lldb_libs]`); there `X86SIM_LLDB=/path/to/lldb` or a distribution's
  `lldb` does.
- **Slower attach:** lldb on Linux can't open the shared cache file, so it reads every library's symbols from the
  process; x86sim raises lldb's memory cache line to 16 KB natively (Calendar: 74 s to 36 s), but a big app still
  takes half a minute.
- **A thread in a system call:** its pc is Darling's syscall page at 0xffff0000, inside the program's `__PAGEZERO`
  for lldb, so frame 0 shows no instruction there; the frames below it are complete.

## Known gaps

- A Darwin `svc #0x80` with a bad pointer, to a call Darling converts in user space (`stat`'s structure, signal
  sets, ...): XNU answers EFAULT, the program gets SIGSEGV (libarm64jit checks the pointers first, `xnu_bad_pointer`).
  Calls through libsystem_kernel's functions are not affected: there a bad pointer faults on a device too.
- Pointer authentication keys stay on in native arm64 processes (Linux's default), where Apple's simulator runs arm64
  code with the address keys off (probe `pauth`: `pacia` changes the pointer, a wrong modifier's `autia` / `blraa`
  ends in SIGSEGV; on Apple both leave the pointer as it was). Matched return-address signing is unaffected. The fix
  would be mldr's `maybe_disable_ptrauth` for every simulator process, not only arm64e.
- `_dyld_get_image_header(0)` is libsimshim, not the main executable (x86Sim's probe `procident` fails natively on it:
  its UUID check compares the process's UUID, which is right, with image 0's). On a Mac image 0 is always the program,
  and code that finds its own executable that way (crash reporters) gets the wrong image here.
- xpcproxy_sim, which launchd_sim starts every job as, loads the device's injected libraries (probe `proxyinsert`): the
  job is right, its start costs more CPU than on x86-64. The fix would be mldr hiding `DYLD_INSERT_LIBRARIES` from dyld
  there and putting it back before main.
- `sem_wait` and an untimed `__ulock_wait` go on waiting after a handler with `SA_RESTART`, where XNU answers EINTR
  (probe `sigblock`, 2 lines): Linux restarts the futex. Making them answer EINTR would also show programs the signals
  Darling suspends threads with, which XNU never does.
- `x86sim clock` can't slow a phone: native code reads the hardware's counter. The command says so.
- No retail devices (docs/RETAIL.md): the fork neither builds nor ships that part on arm64, and it isn't tried there.
- No dyld atlas (compact image info) in `TASK_DYLD_INFO`'s struct: on a Mac the host dyld keeps one for every
  simulator process, and x86Sim's translator writes it (2a606550). Without it CoreSymbolication finds no owner for an
  address in the shared cache (probe `cssymself`: `malloc` has none; the program's own images are found), so stack
  traces symbolicated in the process (Kotlin/Native's) name only the app's frames. The fix would be Darling's dyld
  writing it at each of dyld_sim's image list changes, as libarm64jit's `atlas.cpp` does.

## Names

Arm64Sim keeps x86Sim's names on purpose, so that it stays easy to update from x86Sim and works as a drop-in
replacement for x86Sim on arm64 hosts. Only what tells the two apart carries Arm64Sim's name:

| Arm64Sim's | Where |
|---|---|
| The command `arm64sim`: the same program as `x86sim` (a link to it), which stays | `cli/arm64sim`; the AppImage's payload (`build/release/appimage.sh`) and AppRun (`arm64sim <command>`) |
| The AppImage `arm64sim-<version>-aarch64.AppImage`, and the updater's releases. README installs it as `~/Applications/arm64sim.AppImage`: a version-less name, which an update keeps (x86Sim's rule for `x86sim.AppImage`) | `build/release/appimage.sh` (`NAME`, `UPDATE_INFO`); core `update.rs` (`REPO`, `ASSET_PREFIX`, `versioned`) |
| The name shown: hub titles and header, the app menu entry, `--version`, help's first line, release titles | web `main.rs` `NAME`; `build/release/x86sim.desktop`; core `bin/x86sim.rs`, `bin/x86sim_parts/{aot,update}.rs`, `help.txt`; `release.yml` |
| Its own icon (TRADEMARKS.md: no x86Sim logo) | `build/release/x86sim.png` and `tools/launcher/web/assets/icon.png` (same file names as x86Sim's), source `build/release/arm64sim-icon.svg` |

Everything else stays x86Sim's: the binary's file name, `x86sim` subcommands and their output, settings (`X86SIM_*`),
data and cache folders (`~/.local/share/x86sim`, `~/.cache/x86sim`), `/opt/x86sim`, the desktop entry's file name,
MCP tool names, the source tree and x86Sim's docs.

## Repositories, CI and releases

| Repository | Fork of | Branch |
|---|---|---|
| [arm64sim/arm64sim](https://github.com/arm64sim/arm64sim) | x86sim/x86sim | `arm64sim` (default); `main` follows x86Sim's |
| [arm64sim/darling](https://github.com/arm64sim/darling) | x86sim/darling | `arm64sim`, on x86Sim's `x86sim` |
| [arm64sim/darling-xnu](https://github.com/arm64sim/darling-xnu) | x86sim/darling-xnu | `arm64sim`, on x86Sim's `x86sim` |
| [arm64sim/darlingserver](https://github.com/arm64sim/darlingserver) | x86sim/darlingserver | `arm64sim`, on x86Sim's `x86sim` |
| [arm64sim/darling-libkqueue](https://github.com/arm64sim/darling-libkqueue) | x86sim/darling-libkqueue | `arm64sim`, on x86Sim's `x86sim` |
| [arm64sim/darling-dyld](https://github.com/arm64sim/darling-dyld) | x86sim/darling-dyld | `arm64sim`, on x86Sim's `x86sim` |

metal2vulkan and dynarmic are x86Sim's own (unchanged). `.gitmodules` (here and Darling's) point at the forks; push
the innermost first (darling-xnu, darlingserver, darling-libkqueue, darling-dyld, then darling, then arm64sim) so every pinned commit
is on GitHub before the one that pins it.

- **CI** (`ci.yml`) builds every component for x86_64 (`ubuntu-24.04`) and aarch64 (`ubuntu-24.04-arm`, GitHub's
  arm64 runner) and runs, on both, the core crate's tests (`core-tests`) and the hub's browser tests (`hub-tests`:
  `tests/hub-web` run.mjs, a11y.mjs, frames.mjs; Playwright's Chromium on arm64, which Chrome does not build for),
  neither of which x86Sim's CI runs. Only aarch64 packs an AppImage. The `web` job checks the hub's committed dist on
  arm64: the fork builds it there (`build/web.sh`), and cargo hashes rustc's host triple into the page's symbol names,
  so an x86-64 build of the same source differs. Rebuild it after taking x86Sim's changes (its dist is built on x86-64
  and carries x86Sim's name). `build/release/deps-ubuntu.sh` leaves the arm64
  runner's apt mirrors alone (arm64 is on ports.ubuntu.com). `build/release/ci.sh` picks each machine's components (no arm64jit, arm64host or retail on aarch64; vrooom and
  lavapipe are on both) and
  keys their caches by machine; `build.yml` takes the machine as `arch`.
- **Releases** (`release.yml`, on a `v*` tag) are the aarch64 AppImage only. x86-64 is x86Sim's own: on x86-64, use
  x86Sim's releases. The x86_64 build stays in CI so that the fork's shared changes keep working there and can go back
  to x86Sim. Versions follow x86Sim's (`v0.16.0`: x86Sim's 0.16.0 with the fork's changes); a fork release between
  two of x86Sim's adds a revision, `v0.16.0.1`, which the updater (core `update.rs` `version_key`) puts after 0.16.0
  and before 0.16.1's pre-releases. 0.16.0 and older skip four-part tags, so they don't offer 0.16.0.1: install it
  by hand once.
- **The GitHub Action** (`ci/x86sim-ci.sh`) installs Arm64Sim's release on an arm64 runner and x86Sim's on an x86-64
  one.
- `build/release/appimage.sh` packs for the machine it runs on, with pinned aarch64 builds of ipsw, 7-Zip and
  rcodesign.
- **Pull requests to x86Sim** come from a topic branch on `upstream/main` (merged into `arm64sim` too). x86Sim takes a
  change to the hub's page only with the `dist` its own, unmodified `build/web.sh` builds, and its CI's `web` job checks
  that on x86-64. A build on aarch64 never matches, whichever Tailwind it uses: cargo's crate hash of anything that
  uses a proc macro (wasm-bindgen, js-sys) includes the host triple, and wasm-bindgen's JS names carry it (x86Sim's own
  `main` built here differs from its `dist` the same way). So after the branch's last change to the page's source, run
  `upstream-dist.yml` (`gh workflow run upstream-dist.yml -f branch=<branch>`). On `ubuntu-24.04` it builds what
  x86Sim's checks build, the branch merged with x86Sim's current `main`, with x86Sim's `build/web.sh` (`own_websh` for
  a pull request that changes it), checks it, and commits on the branch the `dist` alone when `main` changed nothing the
  page is built from, else the merge of `main` with it (a conflict outside `dist` stops it). It pushes that to
  `upstream-dist/<branch>`, not to the branch: x86Sim holds the checks of a push by the workflow's bot for a
  maintainer's approval, so you push it on yourself (`git fetch origin upstream-dist/<branch> && git push origin
  FETCH_HEAD:refs/heads/<branch>`, then delete `upstream-dist/<branch>`). Run it again after any later change to the
  page or when x86Sim's `main` changes it. Merging the branch into
  `arm64sim` then conflicts in `dist`: rebuild it there with the fork's `build/web.sh` (arm64; CI's `web` job checks
  that one).

## Keeping up with x86Sim

The fork keeps x86Sim's layout, names, commands and settings (`x86sim`, `X86SIM_*`; see Names) so that x86Sim's
changes merge with few conflicts. Branches follow x86Sim's own fork convention (docs/REPOS.md): `main` mirrors `upstream/main`,
the fork's work is on `arm64sim`. Each changed submodule (Darling and its darling-xnu, darlingserver, libkqueue and dyld so far)
has an `arm64sim` branch on top of x86Sim's `x86sim` branch.

To take an update:

1. `git fetch upstream && git checkout main && git merge --ff-only upstream/main`, then `git checkout arm64sim &&
   git merge main`.
2. Submodules: in each changed one, merge into `arm64sim` the commit x86Sim's tree pins (its `external/darling`, and
   Darling's own pointers), then commit the new pointers. Not the tip of x86Sim's `x86sim` branch: it may have
   commits x86Sim hasn't taken yet.
3. **arm64jit parity (every sync):** go through x86Sim's new commits to libarm64jit since the last review
   (`git log --format='%h %s' <reviewed>..upstream/main -- linux/arm64jit`, `<reviewed>` from "arm64jit parity"
   below) and read each diff. libarm64jit does more than translate: a fix to what the guest sees (a syscall or Mach
   trap answer, dyld or the shared region, signals, TSD, a function it replaces) or a feature (crash records,
   debugger, profiler) needs the same on the native path, in the layer that owns it (darling-xnu, mldr,
   darlingserver, core). Port it, or record why native doesn't need it; then move `<reviewed>` and add the commits to
   the table there.
4. The hub's page: `build/web.sh`, commit `tools/launcher/core/src/share/dist` (the fork's name and machine; CI's
   `web` job checks it on arm64).
5. Guest binaries: if x86Sim changed a shim's source, rebuild it with `build/mac-build-arm64-shims.sh <name>` (never
   take either side's binary by hand), for each platform it has binaries for (`X86SIM_PLATFORM=tvos|watchos|xros`; their
   SDKs come from `build/sdk/sim-sdk.py --runtime runtimes/<dir>`); `host/simhost/simhost` with
   `build/mac-build-simhost.sh`.
6. Check on the arm64 host: boot a phone, `tests/arm64/native.sh PHONE` (x86Sim's new probes run with the rest), open
   an app, `mtlvk selftest`. A native fix made in step 3 comes with its probe ("Probes").
7. Swift compiler: if x86Sim moved `tools/dev/pins.toml`'s `[swift_frontend]` (a new `version` or `commit`), merge
   x86Sim's `x86sim` branch of github.com/x86sim/swift into the fork's `arm64sim` branch (github.com/arm64sim/swift),
   run its "x86Sim swift-frontend" workflow with `arch: aarch64` and the next `build`, and pin the release's
   `sha256.aarch64` (and `arch_names.build.aarch64` when it changed). Until then `x86sim dev setup swift-frontend`
   reports "none for aarch64" and keeps the toolchain's own compiler.

Keep each fork change small, gated on the architecture, and in the layer that owns the job. Most of the changes above
work on both architectures and can be offered to x86Sim, Darling or darlingserver; each one taken upstream is one
less to carry.
