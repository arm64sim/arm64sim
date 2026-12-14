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
| Host pages (16 KB) instead of 4 KB | darling-xnu mincore, madvise, vm_protect, OOL frees; mtlvk `conn.rs` `page()` | Asahi's kernel uses 16 KB pages |
| Mappings darlingserver makes in a task go below Darwin's arm64 limit | darling-xnu `__darling_mmap_place_low` | Linux places them near 2^48; vm_region refused them and CoreAnimation dropped commits (no icons or app content) |
| No thread-group asserts in the bank code | darlingserver `bank.c` | XNU has thread groups on ARM; darlingserver has none |
| Guest shims make Linux syscalls with arm64 numbers (`svc #0xffe9`) | `host/{simfb,simshim,openurl,fseventsd}`; libarm64jit maps them on x86-64 | An arm64 kernel runs the instruction as it is |
| `host/simhost/simhost` is universal (x86_64 + arm64) | `build/mac-build-simhost.sh` | It runs on the host under Darling |
| Honeykrisp's `hk_enable_vertex_pipeline_stores_atomics` | mtlvk `gpus.rs` | metal2vulkan's floor needs vertexPipelineStoresAndAtomics |
| The Processor check accepts arm64 with the features the runtimes use | core `setup.rs` | |

## Tested

MacBook Pro M1 Pro, Fedora Asahi (kernel 7.3, 16 KB pages), Mesa 26.2.8 (Honeykrisp), iOS 27.2 runtime: an iPhone 17
Pro boots to its home screen; the home screen, Settings and Photos draw on the GPU through Metal. `mtlvk selftest` and
`selftest-compute` pass on the GPU, and every GPU buffer is shared by udmabuf (none copied).

## Known gaps

- The tvOS, watchOS and visionOS guest shims are not rebuilt yet (their simulator SDKs were not on the build machine).
  They still make syscalls with x86_64 numbers, which are wrong on an arm64 host.
- IOKit's `iokit_user_client_trap` is a `svc #0x80` with x16 = -100, which Linux takes as its own syscall.
- JavaScriptCore (WTF's ApproximateTime) and VFX read the hardware counter directly. It counts the time the host spent
  suspended, which Darling's `mach_absolute_time` (CLOCK_MONOTONIC) does not. WTF calibrates against mach time; VFX
  sees a clock ahead by the host's total suspended time.
- launchd_sim logs impossible run times for exited jobs ("ran for 12286872229139ms").
- `x86sim log show` prints `<compose failure [shared UUID]>` for messages from the shared cache (no `uuidtext/dsc`).
- An interrupted first boot can leave a device that boots to a black screen; `x86sim erase` fixes it.

## Keeping up with x86Sim

The fork keeps x86Sim's layout, names, commands and settings (`x86sim`, `X86SIM_*`) so that x86Sim's changes merge
with few conflicts. Branches follow x86Sim's own fork convention (docs/REPOS.md): `main` mirrors `upstream/main`,
the fork's work is on `arm64sim`. Each changed submodule (only Darling and its darling-xnu and darlingserver so far)
has an `arm64sim` branch on top of x86Sim's `x86sim` branch.

To take an update:

1. `git fetch upstream && git checkout main && git merge --ff-only upstream/main`, then `git checkout arm64sim &&
   git merge main`.
2. Submodules: in each changed one, merge x86Sim's `x86sim` branch into `arm64sim`, then commit the new pointers.
3. Guest binaries: if x86Sim changed a shim's source, rebuild it with `build/mac-build-arm64-shims.sh <name>` (never
   take either side's binary by hand); `host/simhost/simhost` with `build/mac-build-simhost.sh`.
4. Check on the arm64 host: boot a phone, open an app, `mtlvk selftest`.

Keep each fork change small, gated on the architecture, and in the layer that owns the job. Most of the changes above
work on both architectures and can be offered to x86Sim, Darling or darlingserver; each one taken upstream is one
less to carry.
