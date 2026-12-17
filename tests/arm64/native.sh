#!/bin/sh
# tests/arm64/native.sh (arm64sim): every probe in tests/arm64 on an iOS phone of an arm64 host, where the simulator's
# code runs natively, each against what it should give there.
# Usage: tests/arm64/native.sh PHONE [PROBE...]   (default: every tests/arm64/*.sim)
# A probe passes with exit status 0, or with the one listed below: a result that is the hardware's or the platform's,
# the same on a device or a Mac (docs/ARM64.md, "arm64jit parity"). Its output goes to the log dir printed first
# ($NATIVE_LOGS, default a new dir under $X86SIM_SCRATCH). Prints one line per probe; the exit status is the number
# of probes that gave something else. Every fix to the native path comes with a probe here (docs/ARM64.md, "Probes").
set -u
X=$(cd "$(dirname "$0")/../.." && pwd)
PHONE=${1:?usage: tests/arm64/native.sh PHONE [PROBE...]}
shift
CLI=$X/cli/x86sim
SCRATCH=${X86SIM_SCRATCH:-$HOME/.cache/x86sim}
mkdir -p "$SCRATCH"
LOGS=${NATIVE_LOGS:-$(mktemp -d "$SCRATCH/native-probes.XXXXXX")}
mkdir -p "$LOGS"
PAGE=$(getconf PAGESIZE)
echo "logs: $LOGS"

# expected exit status of a probe whose native result isn't 0
expect() {
	case $1 in
	hello) echo 7 ;;              # exits 7 on purpose
	icstress) echo 132 ;;         # SIGILL: EL0 may not run "ic iallu" (a device does the same)
	stackovf) echo 138 ;;         # SIGBUS at the guard page
	threadstack) echo 1 ;;        # sizes 12 KB above the ask: Apple's PTHREAD_T_OFFSET, as on a device
	memshare) [ "$PAGE" -gt 4096 ] && echo 2 || echo 0 ;;  # a 4 KB MAP_FIXED fails on 16 KB pages, as on a Mac
	*) echo 0 ;;
	esac
}

if [ $# -eq 0 ]; then
	set --
	for f in "$X"/tests/arm64/*.sim; do set -- "$@" "$(basename "$f" .sim)"; done
fi
fail=0
for p in "$@"; do
	case $p in
	*-tvos | *-watchos | *-xros) echo "skip $p (its platform's phone)"; continue ;;
	# libarm64jit's own guest heap (gheap.cpp) zeroes freed blocks; a native process runs Apple's libmalloc, which
	# promises no such thing: on a Mac (iOS 27.2 24B8117, 16 KB pages) the probe fails 35 checks, here 0 to 3
	gheapzero) echo "skip $p (libarm64jit's guest heap; native processes run Apple's libmalloc)"; continue ;;
	# icreach checks that an invalidation drops libarm64jit's cached blocks (x86sim/dynarmic#7): a native process has
	# none ("the block was not loaded from the cache, nothing tested", exit 2)
	icreach) echo "skip $p (libarm64jit's JIT cache; native code is not translated)"; continue ;;
	esac
	# shimrebind takes libsimshim's guest path (the repo is under /Volumes/SystemRoot in the phone)
	extra=
	[ "$p" = shimrebind ] && extra="/Volumes/SystemRoot$X/host/simshim/arm64/compat/libsimshim.dylib"
	timeout 300 "$CLI" --phone "$PHONE" spawn "$X/tests/arm64/$p.sim" ${extra:+"$extra"} > "$LOGS/$p.log" 2>&1
	rc=$?
	want=$(expect "$p")
	if [ "$rc" = "$want" ]; then
		echo "ok   $p (exit $rc)"
	else
		echo "BAD  $p: exit $rc, want $want ($LOGS/$p.log)"
		grep -m3 '^BAD' "$LOGS/$p.log" | sed 's/^/       /'
		fail=$((fail + 1))
	fi
done
echo "native probes: $fail not as expected"
exit $fail
