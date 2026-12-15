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
| No translator: the boot's AOT upkeep, the hub's automatic pre-translate, the install-time app tier and the AOT lines of `x86sim check` are off | core `aot::TRANSLATED` (`cfg!(target_arch = "x86_64")`) | Native code has nothing to translate |
| Darwin TSD reads (`mrs TPIDRRO_EL0`, which reads 0 on Linux) are rewritten when they fault | darling-xnu `sigexc.c` (`rewrite_arm64_tsd_fault`); mldr `tsd_rewrite.h` for the main image and dyld | Code dyld_sim maps is rewritten lazily, at its first fault |
| `executable_boothash` in apple[] | mldr `stack.c` | iOS 27's libmalloc traps launchd_sim without it |
| A simulator program's Linux task is named after it | mldr `mldr.c` (`LC_BUILD_VERSION` platform) | The launch check and jetsam find launchd_sim, SpringBoard, ... by name |
| Host pages (16 KB) instead of 4 KB | darling-xnu mincore, madvise, vm_protect, OOL frees, `hw.pagesize`; darlingserver `memory.c`; mtlvk `conn.rs` `page()`; metalhostd and simshim code patches | Asahi's kernel uses 16 KB pages. `getpagesize()` said 4096 while `vm_page_size` said 16384, and an mprotect from a 4 KB boundary fails: on tvOS metalhostd's Metal patch failed and no frame was drawn |
| Mappings darlingserver makes in a task go below Darwin's arm64 limit | darling-xnu `__darling_mmap_place_low` | Linux places them near 2^48; vm_region refused them and CoreAnimation dropped commits (no icons or app content) |
| No thread-group asserts in the bank code | darlingserver `bank.c` | XNU has thread groups on ARM; darlingserver has none |
| Guest shims make Linux syscalls with arm64 numbers (`svc #0xffe9`) | `host/{simfb,simshim,openurl,fseventsd}` for iOS, tvOS, watchOS and visionOS; libarm64jit maps them on x86-64 | An arm64 kernel runs the instruction as it is |
| File watches (`EVFILT_VNODE`) work | darling-xnu `base.c` `__linux_syscall` (variadic, as declared); libkqueue `vnode.c` (each architecture's inotify numbers) | Darwin's arm64 ABI passes variadic arguments on the stack, and libkqueue used x86-64's numbers. Every watch failed with EINVAL, so no process got a memory warning (`x86sim memwarn`, jetsam) |
| A Darwin `svc #0x80` from the shared cache (IOKit's `iokit_user_client_trap`) is answered as XNU would | mldr `trap_darwin_svc` (a seccomp filter on the cache's range); darling-xnu `sigexc.c` `emulate_darwin_svc` | An arm64 kernel would run it as Linux syscall x8. libarm64jit does the same on x86-64 |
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
  (darling-xnu `kevent_qos.c`, `workq_kernreturn.c`; libkqueue `kevent.c`)
- System sounds (`AudioServicesPlaySystemSound`: the UI's sounds, the lock sound, apps' short sounds) were silent on
  iOS, watchOS and visionOS: their server, `systemsoundserver-simd`, was only in tvOS's job list. It is in all four
  now. (core `boot/jobs.rs`)

## Known gaps

None known.

## Names

Arm64Sim keeps x86Sim's names on purpose, so that it stays easy to update from x86Sim and works as a drop-in
replacement for x86Sim on arm64 hosts. Only what tells the two apart carries Arm64Sim's name:

| Arm64Sim's | Where |
|---|---|
| The command `arm64sim`: the same program as `x86sim` (a link to it), which stays | `cli/arm64sim`; the AppImage's payload (`build/release/appimage.sh`) and AppRun (`arm64sim <command>`) |
| The AppImage `arm64sim-<version>-aarch64.AppImage`, and the updater's releases | `build/release/appimage.sh` (`NAME`, `UPDATE_INFO`); core `update.rs` (`REPO`, `ASSET_PREFIX`) |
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

metal2vulkan and dynarmic are x86Sim's own (unchanged). `.gitmodules` (here and Darling's) point at the forks; push
the innermost first (darling-xnu, darlingserver, darling-libkqueue, then darling, then arm64sim) so every pinned commit
is on GitHub before the one that pins it.

- **CI** (`ci.yml`) builds every component for x86_64 (`ubuntu-24.04`) and aarch64 (`ubuntu-24.04-arm`, GitHub's
  arm64 runner) and runs, on both, the core crate's tests (`core-tests`) and the hub's browser tests (`hub-tests`:
  `tests/hub-web` run.mjs, a11y.mjs, frames.mjs; Playwright's Chromium on arm64, which Chrome does not build for),
  neither of which x86Sim's CI runs. Only aarch64 packs an AppImage. The `web` job checks the hub's committed dist on
  arm64: the fork builds it there (`build/web.sh`), and cargo hashes rustc's host triple into the page's symbol names,
  so an x86-64 build of the same source differs. Rebuild it after taking x86Sim's changes (its dist is built on x86-64
  and carries x86Sim's name). `build/release/deps-ubuntu.sh` leaves the arm64
  runner's apt mirrors alone (arm64 is on ports.ubuntu.com). `build/release/ci.sh` picks each machine's components (no arm64jit or arm64host on aarch64) and
  keys their caches by machine; `build.yml` takes the machine as `arch`.
- **Releases** (`release.yml`, on a `v*` tag) are the aarch64 AppImage only. x86-64 is x86Sim's own: on x86-64, use
  x86Sim's releases. The x86_64 build stays in CI so that the fork's shared changes keep working there and can go back
  to x86Sim.
- **The GitHub Action** (`ci/x86sim-ci.sh`) installs Arm64Sim's release on an arm64 runner and x86Sim's on an x86-64
  one.
- `build/release/appimage.sh` packs for the machine it runs on, with pinned aarch64 builds of ipsw, 7-Zip and
  rcodesign.

## Keeping up with x86Sim

The fork keeps x86Sim's layout, names, commands and settings (`x86sim`, `X86SIM_*`; see Names) so that x86Sim's
changes merge with few conflicts. Branches follow x86Sim's own fork convention (docs/REPOS.md): `main` mirrors `upstream/main`,
the fork's work is on `arm64sim`. Each changed submodule (Darling and its darling-xnu, darlingserver and libkqueue so far)
has an `arm64sim` branch on top of x86Sim's `x86sim` branch.

To take an update:

1. `git fetch upstream && git checkout main && git merge --ff-only upstream/main`, then `git checkout arm64sim &&
   git merge main`.
2. Submodules: in each changed one, merge x86Sim's `x86sim` branch into `arm64sim`, then commit the new pointers.
3. Guest binaries: if x86Sim changed a shim's source, rebuild it with `build/mac-build-arm64-shims.sh <name>` (never
   take either side's binary by hand), for each platform it has binaries for (`X86SIM_PLATFORM=tvos|watchos|xros`; their
   SDKs come from `build/sdk/sim-sdk.py --runtime runtimes/<dir>`); `host/simhost/simhost` with
   `build/mac-build-simhost.sh`.
4. Check on the arm64 host: boot a phone, open an app, `mtlvk selftest`.

Keep each fork change small, gated on the architecture, and in the layer that owns the job. Most of the changes above
work on both architectures and can be offered to x86Sim, Darling or darlingserver; each one taken upstream is one
less to carry.
