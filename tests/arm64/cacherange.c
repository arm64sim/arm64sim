// tests/arm64/cacherange.c (arm64sim): the simulator's dyld shared cache range is kept for the cache. dyld_sim maps
// the runtime's cache with MAP_FIXED at the address it was built for: 0x1C0000000 for iOS 27's, 0x180000000 for iOS
// 26's, tvOS's, watchOS's and visionOS's. On a Mac that is the shared region, where nothing else is placed; on Linux
// it is ordinary address space, so mldr reserves it before anything loads (libarm64jit's host does on x86-64:
// 0x180000000 up since x86Sim 7e220274). The native reservation started at 0x1C0000000, so the caches built for
// 0x180000000 were mapped over whatever the kernel had put below it, and memory asked for there was given there.
// Checks: the cache (_dyld_get_shared_cache_range) lies in [0x180000000, 0x2C0000000); memory asked for with a hint
// in that range (mmap without MAP_FIXED) is placed outside it; shared_region_check_np answers the cache's base.
// Prints one line per check; "BAD" lines are differences. Exit status: the number of BAD lines.
// Built on Linux like the other probes (build/mac-build-arm64-tests.sh); run: x86sim --phone NAME spawn
// tests/arm64/cacherange.sim (tests/arm64/native.sh runs every probe).
#include <stdint.h>
#include <stdio.h>
#include <sys/mman.h>

const void *_dyld_get_shared_cache_range(size_t *length);  // mach-o/dyld_priv.h
int __shared_region_check_np(uint64_t *start);             // libsystem_kernel's syscall stub (no header)

#define LO 0x180000000ull
#define HI 0x2C0000000ull

static int bad;
#define CHECK(c, ...)                         \
    do {                                      \
        if (c) printf("ok  ");                \
        else { printf("BAD "); bad++; }       \
        printf(__VA_ARGS__);                  \
        printf("\n");                         \
    } while (0)

int main(void) {
    setvbuf(stdout, NULL, _IOLBF, 0);
    size_t len = 0;
    const uint64_t base = (uint64_t)_dyld_get_shared_cache_range(&len);
    CHECK(base >= LO && base + len <= HI && len > 0, "cache %#llx-%#llx", (unsigned long long)base,
          (unsigned long long)(base + len));

    uint64_t start = 0;
    const int r = __shared_region_check_np(&start);
    CHECK(r == 0 && start == base, "shared_region_check_np: %d, %#llx", r, (unsigned long long)start);

    const uint64_t hints[] = {LO, LO + 0x20000000ull, 0x1C0000000ull, HI - 0x10000000ull};
    for (unsigned i = 0; i < sizeof(hints) / sizeof(hints[0]); i++) {
        void *p = mmap((void *)hints[i], 0x10000, PROT_READ | PROT_WRITE, MAP_PRIVATE | MAP_ANON, -1, 0);
        const uint64_t a = (uint64_t)p;
        CHECK(p != MAP_FAILED && (a + 0x10000 <= LO || a >= HI), "mmap hinted at %#llx: placed at %#llx",
              (unsigned long long)hints[i], (unsigned long long)a);
        if (p != MAP_FAILED) munmap(p, 0x10000);
    }
    printf("cacherange: %s\n", bad ? "BAD" : "ok");
    return bad;
}
