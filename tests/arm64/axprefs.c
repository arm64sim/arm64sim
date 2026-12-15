// tests/arm64/axprefs.c (arm64sim; libarm64jit's h_geteuid on x86-64): libAccessibility's preference reads answer at
// once. iOS 27's libAccessibility reads its preferences itself unless geteuid() is 0; as root it asks backboardd's AX
// server over IPC with a 1 s timeout. A simulator process runs as the Mac's user (501), but Darling answers 0 for
// every process, and backboardd, "root" too, blocked on its own server: every read waited out the timeout (Settings
// asks for a dozen at launch and showed its list seconds late). geteuid() is 501 for libAccessibility's own calls
// (and in fileproviderd); the rest keep Darling's answer (launchd_sim's domain needs root). X86SIM_A64_AX_EUID
// overrides the 501 (0: as before) on both architectures.
// Checks: a dozen of libAccessibility's preference reads take under a second together, and the program's own
// geteuid() is unchanged. Run with --env X86SIM_A64_AX_EUID=0 to see the old behaviour (BAD: each read ~1 s).
// Prints one line per check; "BAD" lines are differences. Exit status: the number of BAD lines.
// Built on Linux like the other probes (build/mac-build-arm64-tests.sh); run: x86sim --phone NAME spawn
// tests/arm64/axprefs.sim (tests/arm64/native.sh runs every probe).
#include <dlfcn.h>
#include <stdio.h>
#include <time.h>
#include <unistd.h>

static int bad;
#define CHECK(c, ...)                         \
    do {                                      \
        if (c) printf("ok  ");                \
        else { printf("BAD "); bad++; }       \
        printf(__VA_ARGS__);                  \
        printf("\n");                         \
    } while (0)

static double now(void) {
    struct timespec ts;
    clock_gettime(CLOCK_MONOTONIC, &ts);
    return ts.tv_sec + ts.tv_nsec / 1e9;
}

int main(void) {
    setvbuf(stdout, NULL, _IOLBF, 0);
    static const char *const reads[] = {
        "_AXSReduceMotionEnabled", "_AXSButtonShapesEnabled", "_AXSEnhanceTextLegibilityEnabled",
        "_AXSInvertColorsEnabled", "_AXSClassicInvertColorsEnabled", "_AXSGrayscaleEnabled",
        "_AXSReduceWhitePointEnabled", "_AXSIncreaseButtonLegibility", "_AXDarkenSystemColors",
        "_AXSVoiceOverTouchEnabled", "_AXSAssistiveTouchEnabled", "_AXSZoomTouchEnabled",
    };
    void *ax = dlopen("/usr/lib/libAccessibility.dylib", RTLD_NOW);
    CHECK(ax != NULL, "dlopen libAccessibility: %s", ax ? "ok" : dlerror());
    if (!ax) return bad;

    const unsigned euid = geteuid();
    int found = 0;
    double slowest = 0, total = 0;
    const char *slow_name = "";
    for (unsigned i = 0; i < sizeof(reads) / sizeof(reads[0]); i++) {
        int (*f)(void) = (int (*)(void))dlsym(ax, reads[i]);
        if (!f) continue;
        found++;
        const double t0 = now();
        (void)f();
        const double dt = now() - t0;
        total += dt;
        if (dt > slowest) { slowest = dt; slow_name = reads[i]; }
    }
    CHECK(found >= 6, "%d of %d preference reads found", found, (int)(sizeof(reads) / sizeof(reads[0])));
    CHECK(total < 1.0, "%d reads in %.3f s (slowest %s: %.3f s)", found, total, slow_name, slowest);
    CHECK(geteuid() == euid, "the program's own geteuid(): %u", euid);
    printf("axprefs: %s\n", bad ? "BAD" : "ok");
    return bad;
}
