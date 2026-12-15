#!/bin/bash
# An app x86sim's native debug stub keeps stopped still ends when the phone ends it (arm64 hosts).
#   tests/arm64/debughold.sh PHONE
# Darling's thread_suspend, its server's calls into a thread and task_restartable_ranges_synchronize signal the thread
# (signals 34, 35, 36) and wait for its handler. Under ptrace the stub gets those signals first: before it let them
# through (core native/gdbstub.rs, park), ending, suspending or reinstalling an app held for lldb (--launch) or stopped
# at a breakpoint waited forever (`x86sim terminate` timed out; an install's "CoreSimulatorBridge did not answer").
# libarm64jit's stub, inside the process, never stood in their way. Checks, a line "ok" or "BAD" each; the exit status
# is the number of BAD lines:
#   held        dbgapp launched held for a debugger that never comes (an lldb that exits at once): installing it again
#               ends it and installs. The hang it guards against came after the app had been held for minutes; a quick
#               run passes without the fix too
#   breakpoint  lldb has dbgapp stopped at a breakpoint: terminate ends it. Without the fix it waits until lldb lets go
# Needs dbgapp (tests/lldb/build-app.sh) and the Swift lldb (x86sim dev setup lldb, or X86SIM_LLDB).
X86SIM_ROOT=${X86SIM_ROOT:-$(cd "$(dirname "$0")/../.." && pwd)}; . "$X86SIM_ROOT/cli/lib/config.sh"
PHONE=${1:?usage: $0 PHONE}
X=$X86SIM_ROOT/cli/x86sim
P() { "$X" --phone "$PHONE" "$@"; }
ID=com.x86sim.test.dbgapp
APP=$X86SIM_SCRATCH/apps/dbgapp.app
OUT=$X86SIM_SCRATCH/debughold; mkdir -p "$OUT"
[ -d "$APP" ] || { echo "no $APP: build it with tests/lldb/build-app.sh" >&2; exit 2; }
P install "$APP" > "$OUT/install.txt" 2>&1 || { cat "$OUT/install.txt" >&2; exit 2; }
bad=0
check() { if [ "$2" = 0 ]; then echo "ok   $1"; else echo "BAD  $1"; bad=$((bad + 1)); fi; }
held() { for p in $(pgrep -x dbgapp); do grep -q "tracing stop" "/proc/$p/status" 2>/dev/null && return 0; done; return 1; }
# a hang is the failure (each takes a few seconds at most)
term() {
	local t0=$SECONDS r
	timeout 30 "$X" --phone "$PHONE" terminate "$ID" > "$OUT/terminate-$1.txt" 2>&1; r=$?
	check "$1: terminate ended it (exit $r, $((SECONDS - t0)) s)" "$r"
}

P terminate "$ID" > /dev/null 2>&1
X86SIM_LLDB=/bin/false timeout 120 "$X" --phone "$PHONE" debug "$ID" --launch --batch -o detach > "$OUT/held.txt" 2>&1
if held; then
	t0=$SECONDS
	timeout 60 "$X" --phone "$PHONE" install "$APP" > "$OUT/reinstall.txt" 2>&1; r=$?
	check "held: installing it again ended it and installed (exit $r, $((SECONDS - t0)) s)" "$r"
	# still held (a stub without the fix): a debugger's detach lets it go, so the next check isn't kept waiting
	held && timeout 120 "$X" --phone "$PHONE" debug "$ID" --batch -o detach > "$OUT/release.txt" 2>&1
else
	echo "BAD  held: dbgapp was not held for the debugger ($OUT/held.txt)"; bad=$((bad + 1))
fi

timeout 300 "$X" --phone "$PHONE" debug "$ID" --launch --symbols "$APP.dSYM" --batch -o "breakpoint set -n dbg_work" \
	-o "process continue" -o "script import time; time.sleep(40)" -o detach > "$OUT/breakpoint.txt" 2>&1 &
dbg=$!
for _ in $(seq 120); do grep -q "stop reason = breakpoint" "$OUT/breakpoint.txt" && break; sleep 1; done
if grep -q "stop reason = breakpoint" "$OUT/breakpoint.txt"; then term breakpoint; else
	echo "BAD  breakpoint: lldb did not stop at dbg_work ($OUT/breakpoint.txt)"; bad=$((bad + 1))
fi
wait "$dbg"
P terminate "$ID" > /dev/null 2>&1
exit $bad
