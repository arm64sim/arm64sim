// tests/arm64/cssymself.c (arm64sim): a process symbolicates itself through CoreSymbolication and goes on, as on a Mac.
// Kotlin/Native's Throwable.stackTraceToString() (and crash reporters) call CSSymbolicatorCreateWithPid(getpid()). It
// takes task_read_for_pid of its own task, a port other than mach_task_self_, and when Dyld.framework finds no compact
// image info ("atlas") it task_suspend()s that port to scavenge the image list. Darling suspended every thread of the
// task, the caller too, so the process froze for good (x86Sim 8eaa6de8 refuses that suspend in libarm64jit).
// Checks: CSSymbolicatorCreateWithPid(getpid()) and CSSymbolicatorCreateWithTask(mach_task_self()) return (a frozen
// process never exits: native.sh's timeout ends it, exit 124); then, as information only, which owner each finds for
// main and for malloc (none without an atlas; x86Sim 2a606550 writes one for translated processes).
// Prints one line per check; "BAD" lines are differences. Exit status: the number of BAD lines.
// Built on Linux like the other probes (build/mac-build-arm64-tests.sh); run: x86sim --phone NAME spawn
// tests/arm64/cssymself.sim (tests/arm64/native.sh runs every probe).
#include <dlfcn.h>
#include <mach/mach.h>
#include <stdint.h>
#include <stdio.h>
#include <stdlib.h>
#include <time.h>
#include <unistd.h>

typedef struct { void *data; void *obj; } CSTypeRef;  // CoreSymbolication's opaque reference
#define kCSNow 0x8000000000000000ull

static CSTypeRef (*withPid)(pid_t);
static CSTypeRef (*withTask)(task_t);
static CSTypeRef (*ownerAt)(CSTypeRef, uint64_t, uint64_t);
static const char *(*ownerName)(CSTypeRef);
static void (*release)(CSTypeRef);

int main(void);
static int bad;
#define CHECK(c, ...)                         \
    do {                                      \
        if (c) printf("ok  ");                \
        else { printf("BAD "); bad++; }       \
        printf(__VA_ARGS__);                  \
        printf("\n");                         \
        fflush(stdout);                       \
    } while (0)

static double now(void) {
    struct timespec t;
    clock_gettime(CLOCK_MONOTONIC, &t);
    return t.tv_sec + t.tv_nsec / 1e9;
}

static void owners(const char *how, CSTypeRef s) {
    const struct { const char *what; uint64_t addr; } at[] = {
        {"main", (uint64_t)(uintptr_t)&main}, {"malloc", (uint64_t)(uintptr_t)&malloc}};
    for (unsigned i = 0; i < sizeof(at) / sizeof(at[0]); i++) {
        CSTypeRef o = ownerAt(s, at[i].addr, kCSNow);
        const char *n = o.obj ? ownerName(o) : NULL;
        printf("    %s: owner of %s: %s\n", how, at[i].what, n ? n : "(none)");
    }
}

int main(void) {
    void *cs = dlopen("/System/Library/PrivateFrameworks/CoreSymbolication.framework/CoreSymbolication", RTLD_NOW);
    CHECK(cs != NULL, "CoreSymbolication loads%s%s", cs ? "" : ": ", cs ? "" : dlerror());
    if (!cs) return bad;
    withPid = dlsym(cs, "CSSymbolicatorCreateWithPid");
    withTask = dlsym(cs, "CSSymbolicatorCreateWithTask");
    ownerAt = dlsym(cs, "CSSymbolicatorGetSymbolOwnerWithAddressAtTime");
    ownerName = dlsym(cs, "CSSymbolOwnerGetName");
    release = dlsym(cs, "CSRelease");
    CHECK(withPid && withTask && ownerAt && ownerName && release, "its functions are found");
    if (!(withPid && withTask && ownerAt && ownerName && release)) return bad;

    double t = now();
    CSTypeRef s = withPid(getpid());
    CHECK(1, "CSSymbolicatorCreateWithPid(getpid()) returned in %.2f s (%s)", now() - t, s.obj ? "a symbolicator" : "null");
    if (s.obj) { owners("pid", s); release(s); }

    t = now();
    s = withTask(mach_task_self());
    CHECK(1, "CSSymbolicatorCreateWithTask(mach_task_self()) returned in %.2f s (%s)", now() - t,
          s.obj ? "a symbolicator" : "null");
    if (s.obj) { owners("task", s); release(s); }
    return bad;
}
